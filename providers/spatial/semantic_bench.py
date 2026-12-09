"""Same-pixel benchmark; semantic target never inferred from annotation.
Two distinct protocols: unconditioned editorial region and explicit pedestrian class.
"""
import json,sys,subprocess,tempfile,time,hashlib
from pathlib import Path
import cv2 as cv
import numpy as np
from yolox_provider import Detector,sha
from semantic_sandwich import choose,check,TemporalVerifier,segment
from regions import primary
from small_regions import iou
from fusion_bench import match
def run(exe,root,det,checkpoint=None,expected=None):
    paths=sorted((root/'PNGImages').glob('*.png'))
    if len(paths)<24:raise ValueError('dataset unavailable')
    a=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)]
    other=[p for p in paths if p not in a];b=[other[i] for i in np.linspace(0,len(other)-1,12,dtype=int)]
    model=None
    if checkpoint:
        from learned_provider import sam_model
        if sha(checkpoint)!=expected:raise ValueError('SAM model identity')
        model=sam_model(checkpoint)
    rows=[]
    with tempfile.TemporaryDirectory() as t:
        p=Path(t)/'source.ppm'
        for split,paths in [('regression',a),('holdout',b)]:
            for path in paths:
                rgb=cv.cvtColor(cv.imread(str(path)),cv.COLOR_BGR2RGB)
                from PIL import Image
                label=np.asarray(Image.open(root/'PedMasks'/(path.stem+'_mask.png')))
                h,w=rgb.shape[:2]
                if label.shape!=(h,w):raise ValueError('annotation dimensions')
                rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
                low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA)
                # Integer duplicated high raster keeps native and other providers on the same samples.
                high=np.repeat(np.repeat(low,2,axis=0),2,axis=1)
                raw=f'P6\n{rw*2} {rh*2}\n255\n'.encode()+high.tobytes();p.write_bytes(raw)
                n=json.loads(subprocess.run([exe,'region-rank-sandwich-ppm',str(p)],check=True,capture_output=True,text=True,timeout=60).stdout)
                if n['input_a_sha256']!=hashlib.sha256(raw).hexdigest():raise ValueError('native identity')
                c=primary(low)['proposals'];digest=hashlib.sha256(low.tobytes()).hexdigest()
                d=det.detect(low,digest);check(d,digest,[rw,rh])
                free=choose(n['sandwich'],c,d['regions']);intent=choose(n['sandwich'],c,d['regions'],0)
                truth=[];truth_masks=[]
                for v in np.unique(label):
                    if v==0:continue
                    m=np.uint8(label==v);x,y,bw,bh=cv.boundingRect(m);truth.append([x/w,y/h,bw/w,bh/h])
                    truth_masks.append(cv.resize(m,(rw,rh),interpolation=cv.INTER_NEAREST)>0)
                # Task-level person intent is explicit for the entire dataset, not chosen per image.
                preds={'native':n['sandwich'],'classic':c,'geometry':choose(n['sandwich'],c)['regions'],'detector_person':[q for q in d['regions'] if q['class_id']==0],'semantic_free':free['regions'],'semantic_person':intent['regions']}
                metrics={}
                for key,qs in preds.items():
                    for k in (1,8,24):
                        boxes=[q['bbox'] for q in qs[:k]];tp=match(truth,boxes)
                        metrics[f'{key}_{k}']=[tp,len(boxes)-tp,len(truth)-tp]
                mask_result=None
                if model is not None:
                    s=segment(low,intent,checkpoint,model)
                    masks=[cv.imdecode(np.frombuffer(bytes.fromhex(s['masks'][q['mask_index']]['mask_png_hex']),np.uint8),0)>0 for q in s['accepted']]
                    vals=[max((np.count_nonzero(a&b)/max(1,np.count_nonzero(a|b)) for b in masks),default=0.) for a in truth_masks]
                    mask_result=dict(accepted=len(masks),oracle_iou=vals,profile=s['profile'])
                rows.append(dict(split=split,image=path.name,pixel_sha256=digest,truth_count=len(truth),metrics=metrics,detector_ms=d['ms'],state=intent['state'],mask=mask_result))
    totals={}
    for split in ('regression','holdout'):
        rr=[r for r in rows if r['split']==split];totals[split]={}
        for key in rr[0]['metrics']:
            tp,fp,fn=np.sum([r['metrics'][key] for r in rr],axis=0).tolist()
            totals[split][key]=dict(tp=tp,fp=fp,fn=fn,precision=tp/max(1,tp+fp),recall=tp/max(1,tp+fn),image_hit=sum(r['metrics'][key][0]>0 for r in rr)/len(rr))
    return dict(scope='independent photos; explicit person class protocol distinct from free composition; no temporal video claim',model=det.variant,model_sha256=det.digest,totals=totals,median_detector_ms=float(np.median([r['detector_ms'] for r in rows])),rows=rows)
if __name__=='__main__':
    exe,root,model,digest,variant,out=sys.argv[1:7]
    r=run(str(Path(exe).resolve()),Path(root),Detector(model,digest,variant),*(sys.argv[7:9] if len(sys.argv)>7 else []))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False))
    print(json.dumps({k:v for k,v in r.items() if k!='rows'}))
