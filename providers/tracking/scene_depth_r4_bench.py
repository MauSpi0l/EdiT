"""R4 independent relative-depth evaluation on Middlebury structured-light disparity.
No annotation enters inference. Fixed 4x4 image regions are spatial probes, not
semantic object masks. Pairs and scale policies are fixed before evaluation.
"""
import argparse,hashlib,json,subprocess,sys,tempfile,time
from pathlib import Path
import numpy as np
import cv2 as cv
def sha(b):return hashlib.sha256(b).hexdigest()
def main():
 p=argparse.ArgumentParser()
 for k in ('exe','root','repo','revision','weights','sha','output'):p.add_argument('--'+k,required=True)
 a=p.parse_args();exe=Path(a.exe).resolve();root=Path(a.root);repo=Path(a.repo).resolve()
 if subprocess.check_output(['git','-C',str(repo),'rev-parse','HEAD'],text=True).strip()!=a.revision:raise ValueError('model revision')
 if sha(Path(a.weights).read_bytes())!=a.sha:raise ValueError('checkpoint integrity')
 sys.path.insert(0,str(repo));import torch
 from depth_anything_v2.dpt import DepthAnythingV2
 torch.set_num_threads(2);model=DepthAnythingV2(encoder='vits',features=64,out_channels=[48,96,192,384])
 model.load_state_dict(torch.load(a.weights,map_location='cpu',weights_only=True),strict=True);model.eval()
 cases=[]
 with tempfile.TemporaryDirectory() as td,torch.inference_mode():
  tmp=Path(td)
  for name in ('teddy','cones'):
   src=root/name/'im2.png';im=cv.imread(str(src),cv.IMREAD_COLOR)
   if im is None:raise ValueError('image missing')
   h0,w0=im.shape[:2];scale=192/max(h0,w0);w,h=round(w0*scale),round(h0*scale)
   image=cv.resize(im,(w,h),interpolation=cv.INTER_AREA);raster=sha(np.ascontiguousarray(image[:,:,::-1]).tobytes())
   items=[];obs=[];regions=[]
   for y in range(4):
    for x in range(4):
     x0,x1=x*w//4,(x+1)*w//4;y0,y1=y*h//4,(y+1)*h//4;idx=4*y+x;rs=[[j*w+x0,x1-x0] for j in range(y0,y1)]
     items.append(dict(id=idx+1,state='semantic_anchor',uncertainty=0.,measured_index=idx,mask_runs=rs))
     obs.append(dict(id=idx+1,detection_index=idx));regions.append((x0,y0,x1,y1))
   base=dict(source_sha256=sha(src.read_bytes()),association='partition_parallel',width=w,height=h,raster_sha256=[raster],frames=[dict(frame=0,items=items)],measured=[dict(frame=0,observations=obs)],applied=False)
   predictions={}
   # Two runs each, opposite ordering; report wall time for model only.
   for order in ((350,252,518),(518,252,350)):
    for size in order:
     t=time.perf_counter();z=model.infer_image(image,size);ms=(time.perf_counter()-t)*1000
     if z.shape!=(h,w) or not np.isfinite(z).all() or (z<0).any():raise ValueError('invalid relative depth')
     if size in predictions:
      old,times=predictions[size];assert np.allclose(z,old,rtol=1e-6,atol=1e-6);times.append(ms)
     else:predictions[size]=(z,[ms])
   # Independent disparity loaded only after all inference.
   gt0=cv.imread(str(root/name/'disp2.png'),cv.IMREAD_UNCHANGED)
   if gt0 is None or gt0.ndim!=2 or gt0.shape!=(h0,w0):raise ValueError('invalid disparity')
   gt=cv.resize(gt0,(w,h),interpolation=cv.INTER_NEAREST).astype(float);valid=gt>0
   # Fixed random pairs of valid pixels; nontrivial reference gap.
   rng=np.random.default_rng(314);indices=np.flatnonzero(valid);pairs=rng.choice(indices,(20000,2),replace=True)
   diff=gt.ravel()[pairs[:,0]]-gt.ravel()[pairs[:,1]];ok=np.abs(diff)>=4.;pairs=pairs[ok];diff=diff[ok]
   if len(diff)<1000:raise ValueError('insufficient reference pairs')
   lo,hi=np.percentile(gt[valid],[5,95]);truth={}
   for j,(x0,y0,x1,y1) in enumerate(regions):
    v=gt[y0:y1,x0:x1];g=v[v>0]
    if g.size>=.8*v.size:truth[j+1]=np.percentile(g,[10,90])
   reference={}
   for i in truth:
    for j in truth:
     if i>=j:continue
     ab=truth[i][0]-truth[j][1];ba=truth[j][0]-truth[i][1]
     if max(ab,ba)>=.05*(hi-lo):reference[(i,j)]=i if ab>ba else j
   scores={}
   for size,(z,times) in predictions.items():
    data=np.ascontiguousarray(z,dtype='<f4').tobytes();q=dict(mask_report=base,maps=[dict(frame=0,raster_sha256=raster,map_sha256=sha(data))],provider='depth-anything-v2-small:'+a.revision+':'+str(size),model_sha256=a.sha)
    (tmp/'q.json').write_text(json.dumps(q));(tmp/'z.bin').write_bytes(data);o=tmp/f'{name}-{size}.json'
    subprocess.run([str(exe),'tracking','scene-depth',str(tmp/'q.json'),str(tmp/'z.bin'),str(o)],check=True,timeout=120)
    r=json.loads(o.read_text());assert not r['applied']
    pred=z.ravel()[pairs[:,0]]-z.ravel()[pairs[:,1]];correct=int(np.sum(pred*diff>0));ties=int(np.sum(pred==0))
    decisions={ (x['a'],x['b']):x['nearer'] for x in r['frames'][0]['relations'] if x['nearer'] is not None}
    matched={k:v for k,v in decisions.items() if k in reference}
    right=sum(v==reference[k] for k,v in matched.items())
    scores[str(size)]=dict(pixel_pairs=len(diff),ordinal_accuracy=correct/len(diff),ties=ties,reference_separated_region_pairs=len(reference),decided_reference_pairs=len(matched),correct_region_pairs=right,region_precision=right/max(1,len(matched)),region_coverage=len(matched)/max(1,len(reference)),region_recall=right/max(1,len(reference)),inference_ms=times,median_ms=float(np.median(times)),native_ms=r['audit']['elapsed_ms'])
   cases.append(dict(scene=name,image_sha256=sha(src.read_bytes()),disparity_sha256=sha((root/name/'disp2.png').read_bytes()),grid=[w,h],scores=scores))
 # Predeclared gate: no speed-driven regression >1pp against 350; both
 # scenes absolute pixel ordinal accuracy >=85%, region precision >=90%
 # and at least half of reference separated pairs decided correctly.
 eligible=[]
 for size in ('252','350','518'):
  if all(c['scores'][size]['ordinal_accuracy']>=.85 and c['scores'][size]['ordinal_accuracy']>=c['scores']['350']['ordinal_accuracy']-.01 and c['scores'][size]['region_precision']>=.90 and c['scores'][size]['region_recall']>=.50 and c['scores'][size]['region_recall']>=c['scores']['350']['region_recall']-.01 for c in cases):eligible.append(size)
 selected=min(eligible,key=lambda s:sum(c['scores'][s]['median_ms'] for c in cases)) if eligible else None
 result=dict(cases=cases,eligible=eligible,selected_input_size=selected,qualified=selected is not None,scope='two fixed Middlebury scenes; ordinal disparity and spatial probes, not semantic or metric-depth certification')
 Path(a.output).write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result),flush=True)
 if selected is None:raise SystemExit('independent ordinal gate failed')
if __name__=='__main__':main()
