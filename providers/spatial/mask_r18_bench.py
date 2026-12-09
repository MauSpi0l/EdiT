"""Paired R15/R18 ablations on identical raw SAM predictions.
Previous two splits are historical regression sets. Third is disjoint
additional photo set, not a claim of independent video or generalization.
"""
import collections,hashlib,json,sys,time
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
from yolox_provider import Detector,sha
from learned_provider import sam_model
from intent_resolution import resolve,segment_targeted
from mask_cooperation_r18 import gather,choose,encode,mask_iou
from mask_errors_r18 import assign,diagnose,oracle,prompt_oracle
from small_regions import iou

def run(root,det,model):
    paths=sorted((root/'PNGImages').glob('*.png'))
    if len(paths)<36:raise ValueError('dataset')
    splits=[]
    for name in ('regression','historical_holdout','additional'):
        chosen=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)]
        splits.append((name,chosen));paths=[p for p in paths if p not in chosen]
    rows=[]
    for split,paths in splits:
        for index,path in enumerate(paths):
            rgb=cv.cvtColor(cv.imread(str(path)),cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
            rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
            low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA)
            digest=hashlib.sha256(low.tobytes()).hexdigest()
            d=det.detect(low,digest);selection=resolve([],[],d['regions'],intent={'class_id':0})
            # All inference precedes opening the annotation.
            gathered,stats=gather(low,selection,model)
            outputs={};selection_ms={}
            for p in ('r15','strict_dedup','retry_only','strict_retry','relaxed_retry','guided_retry'):
                t=time.perf_counter();outputs[p],_=choose(gathered,low,p);selection_ms[p]=(time.perf_counter()-t)*1000
            if index==0:
                ref=segment_targeted(low,selection,model)
                ours=[encode(q) for q in outputs['r15']]
                keys=('prompt','bbox','mask_sha256','area','predicted_iou','stability','box_iou')
                # Same raw path rerun, tolerances for floating score only.
                assert len(ref['masks'])==len(ours)
                for a,b in zip(ref['masks'],ours):
                    for k in keys:
                        if k in ('predicted_iou','stability','box_iou'):assert abs(a[k]-b[k])<1e-6
                        else:assert a[k]==b[k],k
            label=np.asarray(Image.open(root/'PedMasks'/(path.stem+'_mask.png')))
            if label.ndim!=2 or label.shape!=(h,w):raise ValueError('annotation')
            boxes=[];truth=[]
            for v in np.unique(label):
                if v==0:continue
                m=np.uint8(label==v);x,y,bw,bh=cv.boundingRect(m)
                boxes.append([x/w,y/h,bw/w,bh/h]);truth.append(cv.resize(m,(rw,rh),interpolation=cv.INTER_NEAREST)>0)
            results={}
            for p,qs in outputs.items():
                z=diagnose(boxes,truth,gathered,qs)
                z['accept_reasons']=dict(collections.Counter(q['accept_reason'] for q in qs))
                z['refined']=sum(bool(q.get('refined')) for q in qs)
                z['selection_ms']=selection_ms[p]
                results[p]=z
            # Distinguish generation ceiling, strict-gate ceiling and actual matching.
            raw_count=oracle(truth,gathered);all_count=oracle(truth,gathered,True);strict_count=oracle(truth,gathered,True,True)
            box_tp=len(assign(boxes,[p['bbox'] for p in selection['regions']],iou))
            rows.append(dict(split=split,image=path.name,pixel_sha256=digest,annotation_sha256=sha(root/'PedMasks'/(path.stem+'_mask.png')),objects=len(truth),box_tp=box_tp,prompts=stats['prompts'],raw_oracle=raw_count,retry_oracle=all_count,strict_oracle=strict_count,prompt_raw_oracle=prompt_oracle(truth,gathered),prompt_retry_oracle=prompt_oracle(truth,gathered,True),prompt_strict_oracle=prompt_oracle(truth,gathered,True,True),stats=stats,results=results,prompt_audit=[dict(prompt=r['prompt'],bbox=r['bbox'],candidates=[{k:v for k,v in q.items() if k!='mask'} for q in r['raw']+r['retry']]) for r in gathered]))
    totals={}
    for split,_ in splits:
        rr=[r for r in rows if r['split']==split];s={k:sum(r[k] for r in rr) for k in ('objects','box_tp','prompts','raw_oracle','retry_oracle','strict_oracle','prompt_raw_oracle','prompt_retry_oracle','prompt_strict_oracle')}
        s['retry_calls']=sum(r['stats']['retry_calls'] for r in rr)
        s['baseline_ms']=sum(r['stats']['embedding_ms']+r['stats']['multi_ms'] for r in rr)
        s['retry_ms']=sum(r['stats']['retry_ms'] for r in rr)
        s['profiles']={}
        for p in rr[0]['results']:
            q=[r['results'][p] for r in rr];tp,fp,fn=(sum(v[k] for v in q) for k in ('tp','fp','fn'))
            z=dict(tp=tp,fp=fp,fn=fn,precision=tp/max(1,tp+fp),recall=tp/max(1,tp+fn),f1=2*tp/max(1,2*tp+fp+fn),selection_ms=sum(v['selection_ms'] for v in q),refined=sum(v['refined'] for v in q))
            for k in ('fn_reasons','fp_reasons','accept_reasons'):
                c=collections.Counter()
                for v in q:c.update(v[k])
                z[k]=dict(c)
            s['profiles'][p]=z
        totals[split]=s
    return dict(scope='36 disjoint photos; explicit person; one-to-one mask IoU .5; fixed profiles; three baseline rerun checks; shared inference ablation, no video claim',totals=totals,rows=rows)
if __name__=='__main__':
    root,nano,nh,checkpoint,ch,out=sys.argv[1:7]
    if sha(checkpoint)!=ch:raise ValueError('SAM hash')
    r=run(Path(root),Detector(nano,nh,'nano'),sam_model(checkpoint))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))))
    print(json.dumps(r['totals']))
