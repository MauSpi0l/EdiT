"""Explicit class intent: compare R14 interleaving to R15 class-priority and prompt provenance."""
import json,sys,time,hashlib
from pathlib import Path
import numpy as np,cv2 as cv
from PIL import Image
from yolox_provider import Detector,sha
from intent_resolution import resolve,segment_targeted
from fusion_bench import match
from learned_provider import sam_model
def run(root,nano,tiny,checkpoint=None,expected=None):
    paths=sorted((root/'PNGImages').glob('*.png'))
    if len(paths)<24:raise ValueError('dataset unavailable')
    a=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)]
    other=[p for p in paths if p not in a];b=[other[i] for i in np.linspace(0,len(other)-1,12,dtype=int)]
    model=None
    if checkpoint:
        if sha(checkpoint)!=expected:raise ValueError('SAM identity')
        model=sam_model(checkpoint)
    rows=[]
    for split,paths in [('regression',a),('holdout',b)]:
        for path in paths:
            rgb=cv.cvtColor(cv.imread(str(path)),cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
            rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
            low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA);digest=hashlib.sha256(low.tobytes()).hexdigest()
            label=np.asarray(Image.open(root/'PedMasks'/(path.stem+'_mask.png')))
            if label.shape!=(h,w):raise ValueError('annotation grid')
            truth=[];masks=[]
            for v in np.unique(label):
                if v==0:continue
                m=np.uint8(label==v);x,y,bw,bh=cv.boundingRect(m);truth.append([x/w,y/h,bw/w,bh/h]);masks.append(cv.resize(m,(rw,rh),interpolation=cv.INTER_NEAREST)>0)
            out={};chosen=None
            for det in (nano,tiny):
                d=det.detect(low,digest)
                q=resolve([],[],d['regions'],intent={'class_id':0})
                metrics={}
                for k in (1,4,8):
                    boxes=[p['bbox'] for p in q['regions'][:k]];tp=match(truth,boxes);metrics[str(k)]=[tp,len(boxes)-tp,len(truth)-tp]
                out[det.variant]=dict(metrics=metrics,ms=d['ms'],state=q['state'])
                if det.variant=='nano':chosen=q
            if model:
                t=time.perf_counter();s=segment_targeted(low,chosen,model);ms=(time.perf_counter()-t)*1000
                decoded=[cv.imdecode(np.frombuffer(bytes.fromhex(p['mask_png_hex']),np.uint8),0)>0 for p in s['masks']]
                vals=[max((np.count_nonzero(a&b)/max(1,np.count_nonzero(a|b)) for b in decoded),default=0.) for a in masks]
                # One-to-one mask matching at .5, not just the oracle.
                owners={}
                def add(i,seen):
                    for j,p in enumerate(decoded):
                        if j in seen or np.count_nonzero(masks[i]&p)/max(1,np.count_nonzero(masks[i]|p))<.5:continue
                        seen.add(j)
                        if j not in owners or add(owners[j],seen):owners[j]=i;return True
                    return False
                tp=sum(add(i,set()) for i in range(len(masks)))
                out['mask']=dict(tp=tp,fp=len(decoded)-tp,fn=len(masks)-tp,oracle_iou=vals,ms=ms,prompts=len(chosen['regions']),accepted=len(decoded))
            rows.append(dict(split=split,image=path.name,pixel_sha256=digest,truth=len(truth),result=out))
    totals={}
    for split in ('regression','holdout'):
        rr=[r for r in rows if r['split']==split];totals[split]={}
        for v in ('nano','tiny'):
            totals[split][v]={}
            for k in ('1','4','8'):
                tp,fp,fn=np.sum([r['result'][v]['metrics'][k] for r in rr],axis=0).tolist()
                totals[split][v][k]=dict(tp=tp,fp=fp,fn=fn,precision=tp/max(1,tp+fp),recall=tp/max(1,tp+fn))
        if model:
            v=[r['result']['mask'] for r in rr];totals[split]['mask']={k:sum(q[k] for q in v) for k in ('tp','fp','fn','accepted','prompts')};totals[split]['mask']['oracle_hit']=sum(x>=.5 for q in v for x in q['oracle_iou'])
    return dict(scope='explicit person class on disjoint photos; box and one-to-one mask IoU .5; no annotation used for inference',totals=totals,rows=rows)
if __name__=='__main__':
    root,nano,nh,tiny,th,out=sys.argv[1:7]
    r=run(Path(root),Detector(nano,nh,'nano'),Detector(tiny,th,'tiny'),*(sys.argv[7:9] if len(sys.argv)>7 else []));Path(out).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r['totals']))
