"""R19 paired audit; threshold selected on regression only, frozen on later sets.
No annotations in inference. No claim of general calibrated probability."""
import collections,json,sys,time
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
from yolox_provider import Detector,sha
from learned_provider import sam_model
from intent_resolution import resolve
from mask_cooperation_r18 import choose as choose18
from semantic_masks_r19 import gather,choose,verify_masked,raw_choice,semantic_evidence
from mask_errors_r18 import assign,diagnose
from mask_cooperation_r18 import mask_iou
from small_regions import iou

def score(truth,qs):
    matched=assign(truth,[q['mask'] for q in qs],mask_iou)
    return [len(matched),len(qs)-len(matched),len(truth)-len(matched)]
def aggregate(rr,key):
    tp,fp,fn=np.sum([r['metrics'][key] for r in rr],axis=0).tolist()
    return dict(tp=tp,fp=fp,fn=fn,precision=tp/max(1,tp+fp),recall=tp/max(1,tp+fn),f1=2*tp/max(1,2*tp+fp+fn))
def run(root,det,model):
    paths=sorted((root/'PNGImages').glob('*.png'));splits=[]
    for name in ('regression','historical_holdout','additional','new_holdout'):
        if len(paths)<12:raise ValueError('dataset')
        selected=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)];splits.append((name,selected));paths=[p for p in paths if p not in selected]
    rows=[];thresholds=[0.,.10,.15,.20,.25,.30,.35,.40,.45,.50,.55,.60]
    for name,paths in splits:
        for path in paths:
            rgb=cv.cvtColor(cv.imread(str(path)),cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
            rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
            low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA);d=det.detect(low)
            q=resolve([],[],d['regions'],intent={'class_id':0})
            gathered,stats=gather(low,q,model,'audit_all')
            old,_=choose18(gathered,low,'relaxed_retry')
            raw,_=choose(gathered,d['regions'],0,False)
            lazy,_=choose(gathered,d['regions'],0,True)
            masked,masked_ms=verify_masked(low,lazy,det,0)
            for p,e in zip(lazy,masked):p['masked_evidence']=e
            # All predictions completed before annotation read.
            lab=np.asarray(Image.open(root/'PedMasks'/(path.stem+'_mask.png')))
            if lab.shape!=(h,w):raise ValueError('annotation')
            truth=[];boxes=[]
            for v in np.unique(lab):
                if v==0:continue
                m=np.uint8(lab==v);x,y,bw,bh=cv.boundingRect(m);boxes.append([x/w,y/h,bw/w,bh/h]);truth.append(cv.resize(m,(rw,rh),interpolation=cv.INTER_NEAREST)>0)
            metrics={k:score(truth,p) for k,p in [('r18',old),('raw',raw),('lazy',lazy)]}
            for t in thresholds:
                metrics[f'geo_{t:.2f}']=score(truth,[p for p in lazy if p['semantic_score']>=t])
                metrics[f'masked_{t:.2f}']=score(truth,[p for p in lazy if p['masked_evidence']['semantic_score']>=t])
            # Compare actual matched/false R18 masks using same-frame Nano geometry.
            matched=set(assign(truth,[p['mask'] for p in old],mask_iou).values())
            audit=[]
            for j,p in enumerate(old):
                best_iou=max((mask_iou(p['mask'],m) for m in truth),default=0.)
                audit.append(dict(tp=j in matched,best_mask_iou=best_iou,reason='matched' if j in matched else ('duplicate' if best_iou>=.5 else 'partial' if best_iou>=.1 else 'background_or_wrong_object'),**semantic_evidence(p,d['regions'],0)))
            lazy_retry=sum(r['retry_ms'] for r in gathered if raw_choice(r,False) is None)
            rows.append(dict(split=name,image=path.name,pixel_sha256=d['pixel_sha256'],objects=len(truth),box_tp=len(assign(boxes,[p['bbox'] for p in q['regions']],iou)),metrics=metrics,stats=stats,lazy_retry_ms=lazy_retry,lazy_retry_calls=sum(raw_choice(r,False) is None for r in gathered),masked_ms=masked_ms,old_mask_audit=audit))
    totals={}
    for name,_ in splits:
        rr=[r for r in rows if r['split']==name];totals[name]={k:aggregate(rr,k) for k in rr[0]['metrics']}
    train=totals['regression'];eligible=[k for k,v in train.items() if k.startswith(('geo_','masked_')) and v['recall']>=.95]
    chosen=max(eligible,key=lambda k:(train[k]['f1'],train[k]['precision'],k.startswith('geo_'))) if eligible else 'lazy'
    summary={name:{k:v[k] for k in dict.fromkeys(['r18','raw','lazy',chosen])} for name,v in totals.items()}
    errors={}
    for label in (True,False):
        aa=[p for r in rows[:36] for p in r['old_mask_audit'] if p['tp']==label and p['extent']]
        errors['tp' if label else 'fp']=dict(count=len(aa),reason=dict(collections.Counter(p['reason'] for p in aa)),median={k:float(np.median([p[k] for p in aa])) for k in ('semantic_score','nano_confidence')},extent_median={k:float(np.median([p['extent'][k] for p in aa])) for k in ('containment','occupancy','leakage','center_error','width_ratio','height_ratio','box_iou')}) if aa else {}
    return dict(scope='48 photos, 4 disjoint splits; same raw SAM predictions; threshold selected on regression only; masked Nano experimental, not individual identity',chosen=chosen,summary=summary,totals=totals,errors_historical=errors,timing=dict(baseline_ms=sum(r['stats']['embedding_ms']+r['stats']['multi_ms'] for r in rows),r18_retry_ms=sum(r['stats']['retry_ms'] for r in rows),lazy_retry_replay_ms=sum(r['lazy_retry_ms'] for r in rows),r18_retry_calls=sum(r['stats']['retry_calls'] for r in rows),lazy_retry_calls=sum(r['lazy_retry_calls'] for r in rows),masked_ms=sum(r['masked_ms'] for r in rows)),rows=rows)
if __name__=='__main__':
    root,nano,nh,checkpoint,ch,out=sys.argv[1:7]
    if sha(checkpoint)!=ch:raise ValueError('SAM hash')
    r=run(Path(root),Detector(nano,nh,'nano'),sam_model(checkpoint))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))))
    print(json.dumps({k:v for k,v in r.items() if k not in ('rows','totals')}))
