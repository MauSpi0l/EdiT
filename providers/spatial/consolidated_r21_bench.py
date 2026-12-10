"""R20 positive-evidence ablation. First split fits, second calibrates;
subsequent splits are fixed evaluation only; fifth group is newly held out.
No annotation read until inference and feature collection complete."""
import json,sys,time,collections
from pathlib import Path
import numpy as np
import cv2 as cv
from PIL import Image
from yolox_provider import Detector,sha
from learned_provider import sam_model
from intent_resolution import resolve
from positive_evidence_r20 import collect,fit,evidence,PROFILES,FEATURES
from semantic_masks_r19 import verify_masked
from mask_errors_r18 import assign,prompt_oracle
from mask_cooperation_r18 import mask_iou
from small_regions import iou
from consolidated_r21 import partition,qualification,recover_raw

def measure(truth,qs,threshold=.5):
    a=assign(truth,[q['mask'] for q in qs],mask_iou,threshold)
    return len(a),len(qs)-len(a),len(truth)-len(a)
def metrics(tp,fp,fn):
    return dict(tp=int(tp),fp=int(fp),fn=int(fn),precision=tp/max(1,tp+fp),recall=tp/max(1,tp+fn),f1=2*tp/max(1,2*tp+fp+fn))
def aggregate(rows,fn,threshold=.5):
    return metrics(*np.sum([measure(r['truth'],fn(r),threshold) for r in rows],axis=0).tolist())
def split_paths(root):
    paths=sorted((root/'PNGImages').glob('*.png'));splits={}
    for name in ('fit','calibration','historical_additional','r19_holdout','new_holdout','final_holdout'):
        if len(paths)<12:raise ValueError('dataset')
        group=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)]
        splits[name]=group;paths=[p for p in paths if p not in group]
    return splits

def run(root,det,model):
    groups={}
    for name,paths in split_paths(root).items():
        rows=[]
        for path in paths:
            rgb=cv.cvtColor(cv.imread(str(path)),cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
            rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
            low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA)
            high=cv.resize(rgb,(min(w,rw*2),min(h,rh*2)),interpolation=cv.INTER_AREA)
            d=det.detect(low);q=resolve([],[],d['regions'],intent={'class_id':0})
            raw=[];alts=[];candidates,stats=collect(low,high,q,d['regions'],det,model,0,audit_pool=raw,alternatives=alts)
            base=[p for p in candidates if p['source']=='low']
            union,union_ms=verify_masked(low,base,det,0)
            for p,e in zip(base,union):
                p['baseline_union_score']=e['semantic_score'];p['low_features']=list(p['positive_features']);p['low_features'][15]=e['semantic_score'];p['low_features'][16:18]=[0.,0.]
            label=np.asarray(Image.open(root/'PedMasks'/(path.stem+'_mask.png')))
            if label.shape!=(h,w):raise ValueError('annotation')
            truth=[];boxes=[]
            for v in np.unique(label):
                if v==0:continue
                m=np.uint8(label==v);x,y,bw,bh=cv.boundingRect(m)
                boxes.append([x/w,y/h,bw/w,bh/h]);truth.append(cv.resize(m,(rw,rh),interpolation=cv.INTER_NEAREST)>0)
            rows.append(dict(image=path.name,pixel_sha256=d['pixel_sha256'],annotation_sha256=sha(root/'PedMasks'/(path.stem+'_mask.png')),truth=truth,box_tp=len(assign(boxes,[p['bbox'] for p in q['regions']],iou)),high_box_tp=len(assign(boxes,stats['prompt_boxes'],iou)),low_raw_oracle=prompt_oracle(truth,raw[:stats['low_prompts']],True),high_raw_oracle=prompt_oracle(truth,raw,True),candidates=candidates,alternatives=alts,stats=stats,baseline_union_ms=union_ms,detector_ms=d['ms']))
        groups[name]=rows
    # Model fit uses only the first 12 images. Candidate labels are max mask
    # IoU >=.5; final evaluation uses one-to-one assignment, not these labels.
    models={};cal=groups['calibration']
    results={}
    def base(r):return [p for p in r['candidates'] if p['source']=='low']
    def r19(r):return [p for p in base(r) if p['baseline_union_score']>=.55]
    def adaptive(r):
        qs=[dict(p,semantic_score=p['low_features'][1]) for p in base(r)]
        ev=[dict(semantic_score=p['baseline_union_score']) for p in qs] if any(.20<=p['semantic_score']<.70 for p in qs) else None
        return partition(qs,'adaptive',ev)[0]
    def pool(r,route):return base(r) if route=='low' else r['candidates']
    def vector(p,route):return p['low_features'] if route=='low' else p['positive_features']
    for route,profile in [('low','geometry'),('low','union')]+[('high',p) for p in PROFILES]:
        train=[(vector(p,route),int(any(mask_iou(p['mask'],t)>=.5 for t in r['truth']))) for r in groups['fit'] for p in pool(r,route)]
        X,y=zip(*train);m=fit(X,y,profile);m['route']=route;models[route+'_'+profile]=m
        # Frozen development target: retain >=95% of unfiltered low-route
        # true positives, and maximize precision then recall; never use later splits.
        minimum=int(np.ceil(.95*aggregate(cal,base)['tp']))
        thresholds=sorted(set(evidence(m,vector(p,route)) for r in cal for p in pool(r,route)))
        thresholds=[-100.]+thresholds
        trials=[]
        for t in thresholds:
            z=aggregate(cal,lambda r:[p for p in pool(r,route) if evidence(m,vector(p,route))>=t])
            if z['tp']>=minimum:trials.append((z['precision'],z['recall'],t,z))
        if trials:
            _,_,t,z=max(trials,key=lambda q:(q[0],q[1],q[2]));m.update(threshold=t,target_class=0,calibration=z,minimum_calibration_tp=minimum)
        else:m.update(threshold=-100.,target_class=0,calibration=aggregate(cal,lambda r:pool(r,route)),minimum_calibration_tp=minimum)
    chosen=max(models,key=lambda p:(models[p]['calibration']['precision'],models[p]['calibration']['recall'],p.startswith('low'),-len(PROFILES[models[p]['profile']])))
    winner=models[chosen];can_recover=winner['profile'] in ('geometry','scale')
    def recovered(r):
        alts=[p for p in r['alternatives'] if winner['route']=='high' or p['source']=='low']
        return recover_raw(pool(r,winner['route']),alts,winner)[0]
    promotion_variant=chosen
    if can_recover:
        z=aggregate(cal,recovered);base_cal=winner['calibration']
        if z['tp']>=base_cal['tp'] and z['f1']>base_cal['f1']:promotion_variant='positive_recovery'
    for name,rr in groups.items():
        v={'r19_lazy':aggregate(rr,base),'r19_masked':aggregate(rr,r19),'adaptive':aggregate(rr,adaptive),'high_unfiltered':aggregate(rr,lambda r:r['candidates'])}
        for p,m in models.items():
            v[p]=aggregate(rr,lambda r:[q for q in pool(r,m['route']) if evidence(m,vector(q,m['route']))>=m['threshold']])
        if can_recover:v['positive_recovery']=aggregate(rr,recovered)
        v['timing']={k:sum(r['stats'][k] for r in rr) for k in ('embedding_ms','multi_ms','retry_ms','high_ms','union_ms','extra_prompts','total_ms','retry_calls')}
        v['timing']['baseline_union_ms']=sum(r['baseline_union_ms'] for r in rr)
        v['timing']['adaptive_union_calls']=sum(any(.20<=p['low_features'][1]<.70 for p in base(r)) for r in rr)
        v['timing']['balanced_union_calls']=sum(bool(base(r)) for r in rr)
        v['timing']['adaptive_union_replay_ms']=sum(r['baseline_union_ms'] for r in rr if any(.20<=p['low_features'][1]<.70 for p in base(r)))
        for k in ('box_tp','high_box_tp','low_raw_oracle','high_raw_oracle'):v[k]=sum(r[k] for r in rr)
        v['iou75']={'r19_lazy':aggregate(rr,base,.75),'r19_masked':aggregate(rr,r19,.75),'high_unfiltered':aggregate(rr,lambda r:r['candidates'],.75)}
        for p,m in models.items():v['iou75'][p]=aggregate(rr,lambda r:[q for q in pool(r,m['route']) if evidence(m,vector(q,m['route']))>=m['threshold']],.75)
        if can_recover:v['iou75']['positive_recovery']=aggregate(rr,recovered,.75)
        results[name]=v
    # Candidate-level audit retained without distributing dataset images.
    audit=[]
    for name,rr in groups.items():
        for r in rr:
            m=models[chosen];qs=pool(r,m['route']);accepted=recovered(r) if promotion_variant=='positive_recovery' else [p for p in qs if evidence(m,vector(p,m['route']))>=m['threshold']]
            hit=set(assign(r['truth'],[p['mask'] for p in accepted],mask_iou).values())
            audit.append(dict(split=name,image=r['image'],pixel_sha256=r['pixel_sha256'],annotation_sha256=r['annotation_sha256'],objects=len(r['truth']),box_tp=r['box_tp'],high_box_tp=r['high_box_tp'],low_raw_oracle=r['low_raw_oracle'],high_raw_oracle=r['high_raw_oracle'],candidates=[dict(source=p['source'],prompt=p['prompt'],features=vector(p,m['route']),score=evidence(m,vector(p,m['route'])),max_iou=max((mask_iou(p['mask'],q) for q in r['truth']),default=0.)) for p in qs],metrics=metrics(*measure(r['truth'],accepted)),matched=len(hit),stats=r['stats']))
    result=dict(scope='72 disjoint photos from same dataset, fit/calibration 24, four fixed evaluation groups 48; no general-video or calibrated probability claim',chosen=chosen,promotion_variant=promotion_variant,models=models,results=results,features=list(FEATURES),rows=audit)
    result['qualification']=qualification(result)
    return result
if __name__=='__main__':
    root,nano,nh,checkpoint,ch,out=sys.argv[1:7]
    if sha(checkpoint)!=ch:raise ValueError('SAM hash')
    r=run(Path(root),Detector(nano,nh,'nano'),sam_model(checkpoint))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))))
    print(json.dumps({k:v for k,v in r.items() if k!='rows'}))
