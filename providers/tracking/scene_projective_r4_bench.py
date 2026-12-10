"""Fixed real Oxford affine pairs; reference homographies read after inference.
Full-image support is an explicit planar-region assumption, not segmentation.
"""
import argparse,json,time
from pathlib import Path
import cv2 as cv
import numpy as np
from scene_projective_r3 import prepare,pair,sha
def main():
 p=argparse.ArgumentParser();p.add_argument('--root',required=True);p.add_argument('--output',required=True);a=p.parse_args()
 cases=[]
 for scene in ('graf','wall'):
  root=Path(a.root)/scene;images=[];transforms=[];hashes=[]
  for i in (1,2,3):
   f=root/f'img{i}.ppm';g=cv.imread(str(f),cv.IMREAD_GRAYSCALE)
   if g is None:raise ValueError('Oxford image missing')
   h,w=g.shape;scale=192/max(h,w);nw,nh=round(w*scale),round(h*scale)
   images.append(cv.resize(g,(nw,nh),interpolation=cv.INTER_AREA));transforms.append(np.diag([nw/w,nh/h,1.]));hashes.append(sha(f.read_bytes()))
  h,w=images[0].shape;poly=np.float32([[.2*w,.2*h],[.8*w,.2*h],[.8*w,.8*h],[.2*w,.8*h]])
  start=time.perf_counter();anchor=prepare(images[0],np.full_like(images[0],255));out=[]
  for g in images[1:]:
   mask=np.full_like(g,255);t=time.perf_counter();q=pair(anchor,prepare(g,mask),poly,mask);out.append((q,(time.perf_counter()-t)*1000))
  anchor_ms=(time.perf_counter()-start)*1000-sum(v[1] for v in out)
  for j,(q,ms) in enumerate(out,2):
   path=root/f'H1to{j}p';H=np.loadtxt(path);H=transforms[j-1]@H@np.linalg.inv(transforms[0])
   truth=cv.perspectiveTransform(poly[:,None,:],H)[:,0];hh,ww=images[j-1].shape
   eligible=bool(np.isfinite(truth).all() and (truth>=0).all() and (truth[:,0]<ww).all() and (truth[:,1]<hh).all())
   err=None
   if eligible and q['state']=='projective_review_candidate':
    e=np.linalg.norm(np.asarray(q['polygon_px'])-truth,axis=1);err=dict(rmse_px=float(np.sqrt(np.mean(e**2))),max_px=float(e.max()))
   cases.append(dict(scene=scene,pair=f'1-{j}',source_hashes=[hashes[0],hashes[j-1]],reference_sha256=sha(path.read_bytes()),eligible=eligible,output=q,reference_error=err,wall_ms=ms,anchor_ms=anchor_ms))
 e=[x for x in cases if x['eligible']];accepted=[x for x in e if x['reference_error'] is not None]
 qualified=bool(e) and len(accepted)>=.5*len(e) and all(x['reference_error']['rmse_px']<=2.5 and x['reference_error']['max_px']<=5. for x in accepted) and all(any(x['scene']==s for x in accepted) for s in ('graf','wall'))
 result=dict(cases=cases,eligible=len(e),accepted=len(accepted),coverage=len(accepted)/max(1,len(e)),qualified=qualified,scope='four fixed Oxford image pairs, 192px raster; full planar support assumed; no metric pose')
 Path(a.output).write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result),flush=True)
 if not qualified:raise SystemExit('independent projective gate failed')
if __name__=='__main__':main()
