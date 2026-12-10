"""SANDWICH temporal: detector anchor -> verified sparse flow -> detector refresh.
No new identity on flow frames. Every non-detector box is labelled estimate."""
import hashlib,time,math
import cv2 as cv
import numpy as np
from track_video_t01 import bounds,appearance,camera
from semantic_sandwich import check
from small_regions import iou

def regional(rgb,b):
    h,w=rgb.shape[:2];x,y,x1,y1=bounds(b,w,h)
    if x1-x<4 or y1-y<4:return None
    bx,by,bw,bh=b
    q=[appearance(rgb,[bx+(k%2)*bw/2,by+(k//2)*bh/2,bw/2,bh/2]) for k in range(4)]
    return q if all(v is not None for v in q) else None

def hist_sim(a,b):
    return float(np.minimum(a,b).sum()) if a is not None and b is not None else 0.

def safe_flow(prev,gray,rgb,ds,anchors,shift):
    h,w=gray.shape
    if shift is None or not ds or len(ds)>16:return None,'background_or_population'
    if any(d['confidence']<.50 for d in ds):return None,'weak_detection'
    if any(iou(a['bbox'],b['bbox'])>.08 for i,a in enumerate(ds) for b in ds[i+1:]):return None,'overlap'
    # Background change detects entry/cuts; not a proof of no new object.
    M=np.float32([[1,0,shift[0]*w],[0,1,shift[1]*h]])
    warped=cv.warpAffine(prev,M,(w,h),borderMode=cv.BORDER_REPLICATE)
    mask=np.ones((h,w),bool)
    points=[];ranges=[]
    for d in ds:
        x,y,x1,y1=bounds(d['bbox'],w,h);mask[max(0,y-5):min(h,y1+5),max(0,x-5):min(w,x1+5)]=False
        m=np.zeros((h,w),np.uint8);m[y:y1,x:x1]=255
        p=cv.goodFeaturesToTrack(prev,24,.015,3,mask=m)
        if p is None or len(p)<6:return None,'few_points'
        ranges.append((len(points),len(points)+len(p)));points.extend(p)
    if mask.sum()<.25*mask.size:return None,'few_background_pixels'
    diff=np.abs(gray.astype(np.int16)-warped.astype(np.int16))[mask]
    if diff.mean()>12 or (diff>30).mean()>.12:return None,'background_change'
    p=np.asarray(points,np.float32).reshape(-1,1,2)
    nxt,s,_=cv.calcOpticalFlowPyrLK(prev,gray,p,None)
    if nxt is None:return None,'forward_failed'
    back,t,_=cv.calcOpticalFlowPyrLK(gray,prev,nxt,None)
    if back is None:return None,'backward_failed'
    src=p.reshape(-1,2);dst=nxt.reshape(-1,2)
    good=(s.ravel()>0)&(t.ravel()>0)&(np.linalg.norm(back.reshape(-1,2)-src,axis=1)<=1.0)
    out=[]
    for d,anchor,(lo,hi) in zip(ds,anchors,ranges):
        keep=good[lo:hi];a=src[lo:hi][keep];b=dst[lo:hi][keep]
        if len(a)<6 or keep.mean()<.75:return None,'cycle_support'
        delta=b-a;med=np.median(delta,axis=0);ok=np.linalg.norm(delta-med,axis=1)<=1.5
        if ok.sum()<6 or ok.mean()<.75:return None,'motion_dispersion'
        a=a[ok];b=b[ok];med=np.median(b-a,axis=0)
        x,y,bw,bh=d['bbox']
        if np.ptp(a[:,0])<max(2.,bw*w*.18) or np.ptp(a[:,1])<max(2.,bh*h*.18):return None,'spatial_support'
        dx,dy=med/[w,h];box=[float(x+dx),float(y+dy),bw,bh]
        if not (0<=box[0] and 0<=box[1] and box[0]+bw<=1 and box[1]+bh<=1):return None,'out_of_bounds'
        if math.hypot(dx-shift[0],dy-shift[1])>max(.035,.4*math.hypot(bw,bh)):return None,'motion_budget'
        hist=appearance(rgb,box)
        if hist_sim(anchor,hist)<.82:return None,'appearance_anchor'
        out.append(dict(d,bbox=box,appearance=hist,regions=None))
    if any(iou(a['bbox'],b['bbox'])>.08 for i,a in enumerate(out) for b in out[i+1:]):return None,'predicted_overlap'
    return out,'verified_flow'

def schedule(planes,det,target=None,max_skip=0,cuts=()):
    if type(max_skip)!=int or not 0<=max_skip<=4:raise ValueError('skip budget')
    rows=[];audit=[];prev=None;ds=[];anchors=[];skip=0;last=None;cache={};calls=hits=flow=0;det_ms=flow_ms=camera_ms=0.
    start=time.perf_counter()
    for r,rgb in planes:
        frame=r['frame'];digest=r['analysis_raster_sha256'];gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY);cut=frame in cuts
        if last is not None and frame!=last+1:cut=True
        ts=time.perf_counter();shift,e=camera(prev,gray,[d['bbox'] for d in ds]) if prev is not None and not cut else (None,dict(state='reset'))
        camera_ms+=(time.perf_counter()-ts)*1000
        key=(digest,tuple(rgb.shape));proposal=None;reason='refresh_budget';kind='detector'
        if cut:cache.clear()
        # Exact-byte verified cache is a detector observation, not flow.
        if key in cache:
            ds=cache[key];hits+=1;kind='exact_detector_reuse';reason='exact_pixels';skip=0;anchors=[d['appearance'] for d in ds]
        else:
            if max_skip and not cut and prev is not None and skip<max_skip:
                ts=time.perf_counter();proposal,reason=safe_flow(prev,gray,rgb,ds,anchors,shift);flow_ms+=(time.perf_counter()-ts)*1000
            if proposal is not None:
                ds=proposal;skip+=1;flow+=1;kind='flow'
            else:
                d=det.detect(rgb,digest,threshold=.10);check(d,digest,[rgb.shape[1],rgb.shape[0]])
                calls+=1;det_ms+=d['ms'];ds=[dict(p,appearance=appearance(rgb,p['bbox']),regions=regional(rgb,p['bbox'])) for p in d['regions'] if target is None or p['class_id']==target]
                anchors=[p['appearance'] for p in ds];skip=0
                if len(cache)>=4:cache.pop(next(iter(cache)))
                cache[key]=ds
        rows.append(dict(frame=frame,detections=ds,camera_shift=shift,cut=cut,flow_supported=kind=='flow'))
        audit.append(dict(frame=frame,pixel_sha256=digest,kind=kind,reason=reason,camera=e,skip=skip))
        prev=gray;last=frame
    return rows,dict(detector_calls=calls,exact_hits=hits,flow_frames=flow,detector_ms=det_ms,flow_ms=flow_ms,camera_ms=camera_ms,schedule_wall_ms=(time.perf_counter()-start)*1000,audit=audit)
