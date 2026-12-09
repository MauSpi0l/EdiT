"""T01 bridge: verified R17 low raster -> Nano detections -> native MOT.
CPU-only. No duplicate decode for each object; CFR30, not source PTS."""
import argparse,hashlib,json,math,subprocess,tempfile,time
from pathlib import Path
import numpy as np
import cv2 as cv
from spatial_bootstrap import spatial_path
spatial_path()
from shared_composition_r17 import load_shared
from yolox_provider import Detector
from semantic_sandwich import check

def bounds(b,w,h):
    x,y,bw,bh=b
    return max(0,int(x*w)),max(0,int(y*h)),min(w,math.ceil((x+bw)*w)),min(h,math.ceil((y+bh)*h))

def appearance(rgb,b):
    h,w=rgb.shape[:2];x0,y0,x1,y1=bounds(b,w,h)
    # Central crop reduces contamination from box background; 8x8 samples
    # and RGB64 histogram, same quantization principle as native single tracker.
    p=rgb[y0:y1,x0:x1];dy=p.shape[0]//8;dx=p.shape[1]//8
    p=p[dy:p.shape[0]-dy,dx:p.shape[1]-dx]
    if not p.size:return None
    s=cv.resize(p,(8,8),interpolation=cv.INTER_AREA).astype(np.int32)//64
    idx=s[:,:,0]*16+s[:,:,1]*4+s[:,:,2]
    return (np.bincount(idx.ravel(),minlength=64)/64.).tolist()

def camera(prev,current,boxes):
    """Conservative background translation only, not rotation/homography."""
    h,w=prev.shape
    if np.array_equal(prev,current):return [0.,0.],dict(state='exact',points=0)
    mask=np.full_like(prev,255)
    for b in boxes:
        x0,y0,x1,y1=bounds(b,w,h);mask[max(0,y0-3):min(h,y1+3),max(0,x0-3):min(w,x1+3)]=0
    pts=cv.goodFeaturesToTrack(prev,96,.01,5,mask=mask)
    if pts is None or len(pts)<12:return None,dict(state='insufficient_background',points=0)
    a,s,_=cv.calcOpticalFlowPyrLK(prev,current,pts,None)
    if a is None:return None,dict(state='flow_failed',points=0)
    b,t,_=cv.calcOpticalFlowPyrLK(current,prev,a,None)
    if b is None:return None,dict(state='flow_failed',points=0)
    ok=(s.ravel()>0)&(t.ravel()>0)&(np.linalg.norm((b-pts).reshape(-1,2),axis=1)<=1.5)
    v=(a-pts).reshape(-1,2)[ok]
    if len(v)<12:return None,dict(state='insufficient_cycles',points=len(v))
    med=np.median(v,axis=0);inliers=np.linalg.norm(v-med,axis=1)<=2.
    if inliers.sum()<12 or inliers.mean()<.7:return None,dict(state='inconsistent_background',points=int(inliers.sum()))
    d=(np.median(v[inliers],axis=0)/[w,h]).tolist()
    if max(abs(x) for x in d)>.25:return None,dict(state='shift_budget',points=int(inliers.sum()))
    return d,dict(state='supported_translation',points=int(inliers.sum()))

def run(exe,source,first,count,det,target=None,cuts=(),directional=False):
    if not 1<=count<=600 or first<0 or target is not None and not 0<=target<80:raise ValueError('frame/class budget')
    rows=[];telemetry=[];identity=None;prev=None;boxes=[];cache_hits=0;calls=0;input_ms=0.;model_ms=0.
    for offset in range(0,count,32):
        frames=list(range(first+offset,first+min(count,offset+32)))
        report,planes,ms=load_shared(exe,source,frames,True);input_ms+=ms
        if identity is None:identity=report['source_sha256']
        if identity!=report['source_sha256']:raise ValueError('source changed between batches')
        memo={}
        for r,rgb in planes:
            key=(r['shared_offset'],r['shared_length']);hit=key in memo
            if not hit:
                d=det.detect(rgb,r['analysis_raster_sha256'],threshold=.10)
                check(d,r['analysis_raster_sha256'],[rgb.shape[1],rgb.shape[0]])
                model_ms+=d['ms'];calls+=1
                memo[key]=[dict(p,appearance=appearance(rgb,p['bbox'])) for p in d['regions'] if target is None or p['class_id']==target]
            else:cache_hits+=1
            ds=memo[key];gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY)
            cut=r['frame'] in cuts
            shift,e=camera(prev,gray,boxes) if prev is not None and not cut else (None,dict(state='reset',points=0))
            rows.append(dict(frame=r['frame'],detections=ds,camera_shift=shift,cut=cut))
            telemetry.append(dict(frame=r['frame'],pixel_sha256=r['analysis_raster_sha256'],exact_detector_cache_hit=hit,camera=e))
            prev=gray;boxes=[p['bbox'] for p in ds]
    request=dict(source_sha256=identity,frames=rows,directional=directional)
    with tempfile.TemporaryDirectory() as td:
        q=Path(td)/'request.json';o=Path(td)/'out.json';q.write_text(json.dumps(request,allow_nan=False,separators=(',',':')))
        start=time.perf_counter();p=subprocess.run([str(exe),'multi-track',str(q),str(o)],check=True,capture_output=True,text=True,timeout=120)
        elapsed=(time.perf_counter()-start)*1000;out=json.loads(o.read_text())
    if out['source_sha256']!=identity or [v['frame'] for v in out['frames']]!=[v['frame'] for v in rows]:raise ValueError('native report identity')
    out.update(provider='T01',input_ms=input_ms,detector_ms=model_ms,detector_calls=calls,exact_detector_cache_hits=cache_hits,native_wall_ms=elapsed,native_telemetry=json.loads(p.stdout),frames_evidence=telemetry,clock='CFR30 analysis, not source PTS')
    return out
def main():
    p=argparse.ArgumentParser();p.add_argument('--exe',type=Path,required=True);p.add_argument('--source',type=Path,required=True);p.add_argument('--first',type=int,default=0);p.add_argument('--count',type=int,required=True);p.add_argument('--class-id',type=int);p.add_argument('--cuts',type=int,nargs='*',default=[])
    p.add_argument('--directional',action='store_true');p.add_argument('--nano',type=Path,required=True);p.add_argument('--nano-sha',required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    out=run(a.exe.resolve(),a.source,a.first,a.count,Detector(a.nano,a.nano_sha,'nano'),a.class_id,a.cuts,a.directional)
    with a.output.open('x') as f:json.dump(out,f,indent=2,allow_nan=False)
if __name__=='__main__':main()
