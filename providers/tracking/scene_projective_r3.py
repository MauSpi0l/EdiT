"""PR016 R3 projective-only placement, no metric pose or depth claim.
Reuses features.fit_projective with reciprocal masked SIFT and separate held-out
correspondences. Direct anchor, never recursive, explicit cut barriers.
"""
import argparse,hashlib,json,sys,time
from pathlib import Path
import numpy as np
import cv2 as cv
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'spatial'))
from features import fit_projective
def sha(b):return hashlib.sha256(b).hexdigest()
def mask(item,w,h):
    if item is None or item['mask_runs'] is None:return None
    if item['uncertainty']>.38 or item['state'] not in ('semantic_anchor','measured_supported_mask_estimate','partial_visible_estimate') or item.get('measured_index') is None:return None
    a=np.zeros(w*h,np.uint8);end=0
    for s,l in item['mask_runs']:
        if l<=0 or s<end or s+l>w*h:raise ValueError('mask interval')
        a[s:s+l]=255;end=s+l
    return a.reshape(h,w)
def inside(p,m):
    if not np.isfinite(p).all():return False
    h,w=m.shape
    return all(0<=x<w and 0<=y<h and m[int(y),int(x)]!=0 for x,y in p)
def supported(poly,m):
    if not inside(poly,m):return False
    a=np.zeros_like(m);cv.fillConvexPoly(a,np.round(poly).astype(np.int32),1)
    return a.sum()>0 and np.count_nonzero((a!=0)&(m!=0))>=.92*a.sum()
def prepare(gray,m):
    sift=cv.SIFT_create(nfeatures=512,contrastThreshold=.015)
    return sift.detectAndCompute(gray,m)
def pair(a,b,poly,m):
    ka,da=a;kb,db=b
    def fail(reason,**k):return dict(state='unresolved',reason=reason,**k)
    if da is None or db is None or min(len(da),len(db))<12:return fail('insufficient_features')
    bf=cv.BFMatcher(cv.NORM_L2)
    def ratio(x,y):return {m.queryIdx:m.trainIdx for v in bf.knnMatch(x,y,k=2) if len(v)==2 for m,n in [v] if m.distance<.76*n.distance}
    ab=ratio(da,db);ba=ratio(db,da);pairs=sorted((i,j) for i,j in ab.items() if ba.get(j)==i)
    # The fit's spatial support polygon is the anchor graphics region;
    # retain only correspondences within it, BEFORE splitting.
    pairs=[(i,j) for i,j in pairs if cv.pointPolygonTest(poly,ka[i].pt,False)>=0]
    if len(pairs)<16:return fail('insufficient_mutual_matches',matches=len(pairs))
    x=np.float32([ka[i].pt for i,j in pairs]);y=np.float32([kb[j].pt for i,j in pairs])
    hold=np.arange(len(x))%4==0
    q=fit_projective(x[~hold],y[~hold],poly,m.shape)
    if q['state']!='planar_candidate':return q
    H=np.asarray(q['matrix'],dtype=np.float64)
    try:inv=np.linalg.inv(H)
    except np.linalg.LinAlgError:return fail('singular_model')
    pred=cv.perspectiveTransform(x[hold,None,:],H)[:,0];rev=cv.perspectiveTransform(y[hold,None,:],inv)[:,0]
    err=np.maximum(np.linalg.norm(pred-y[hold],axis=1),np.linalg.norm(rev-x[hold],axis=1))
    if not np.isfinite(err).all():return fail('nonfinite_validation')
    rmse=float(np.sqrt(np.mean(err**2)));p90=float(np.quantile(err,.9))
    corners=np.asarray(q['polygon_px'],np.float32)
    if rmse>2. or p90>2.5 or not supported(corners,m):return fail('heldout_or_mask_veto',validation_rmse_px=rmse,validation_p90_px=p90,validation_samples=int(hold.sum()))
    return dict(q,state='projective_review_candidate',validation_rmse_px=rmse,validation_p90_px=p90,validation_samples=int(hold.sum()),scope='2D homography, not metric pose')
def run(bundle,report,track,anchor,corners,cuts):
    b=Path(bundle);m=json.loads((b/'manifest.json').read_text());mask_bytes=Path(report).read_bytes();r=json.loads(mask_bytes);w,h=m['width'],m['height'];n=len(m['raster_sha256'])
    if not 16<=min(w,h) or max(w,h)>192 or not 1<=n<=120 or track<=0 or not 0<=anchor<n or r['applied'] or len(r['frames'])!=n or len(r['measured'])!=n or any(m[k]!=r[k] for k in ('source_sha256','width','height','raster_sha256')):raise ValueError('source contract')
    raw=(b/'frames.rgb').read_bytes()
    if len(raw)!=n*w*h*3:raise ValueError('raster size')
    frames=np.frombuffer(raw,np.uint8).reshape(n,h,w,3);poly=np.asarray(corners,dtype=np.float32)
    if poly.shape!=(4,2) or not np.isfinite(poly).all() or not cv.isContourConvex(poly) or abs(cv.contourArea(poly))<64:raise ValueError('anchor polygon')
    prepared=None;anchor_mask=None;anchor_hash=None;out=[];calls=0;hits=0;active=True
    for i,rgb in enumerate(frames):
        f=r['frames'][i];o=r['measured'][i];key=sha(rgb.tobytes())
        if key!=m['raster_sha256'][i] or f['frame']!=i or o['frame']!=i:raise ValueError('frame identity')
        if i<anchor:continue
        if i>anchor and i in cuts:active=False
        rows=[x for x in f['items'] if x['id']==track]
        if len(rows)>1:raise ValueError('duplicate identity')
        x=rows[0] if rows else None
        a=mask(x,w,h)
        if x is not None and not any(v['id']==track and v.get('detection_index')==x.get('measured_index') for v in o['observations']):a=None
        if i==anchor:
            if a is None or not supported(poly,a):raise ValueError('anchor surface')
            prepared=prepare(cv.cvtColor(rgb,cv.COLOR_RGB2GRAY),a);calls+=1;anchor_mask=sha(a.tobytes());anchor_hash=key
            q=dict(state='explicit_anchor',polygon_px=poly.tolist())
        elif not active or a is None:q=dict(state='unresolved',reason='cut_or_missing_measurement')
        elif key==anchor_hash and sha(a.tobytes())==anchor_mask:
            hits+=1;q=dict(state='exact_reuse',matrix=np.eye(3).tolist(),polygon_px=poly.tolist())
        else:
            calls+=1;q=pair(prepared,prepare(cv.cvtColor(rgb,cv.COLOR_RGB2GRAY),a),poly,a)
        out.append(dict(frame=i,raster_sha256=key,**q))
    return dict(source_sha256=m['source_sha256'],grid=[w,h],mask_report_sha256=sha(mask_bytes),association=r['association'],track=track,anchor_frame=anchor,feature_calls=calls,exact_reuse=hits,frames=out,applied=False,scope='direct-anchor projective candidates; explicit cuts; no metric pose or hidden surfaces')
def main():
    p=argparse.ArgumentParser()
    for k in ('bundle','mask-report','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--track',type=int,required=True);p.add_argument('--anchor',type=int,required=True);p.add_argument('--corners',type=float,nargs=8,required=True);p.add_argument('--cuts',type=int,nargs='*',default=[])
    a=p.parse_args();t=time.perf_counter();r=run(a.bundle,a.mask_report,a.track,a.anchor,np.asarray(a.corners).reshape(4,2),set(a.cuts));r['elapsed_ms']=(time.perf_counter()-t)*1000
    with open(a.output,'x') as f:json.dump(r,f,allow_nan=False)
if __name__=='__main__':main()
