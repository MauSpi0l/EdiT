"""R20 positive evidence scoring: bounded feature arithmetic, no new model dependency.
Train only on explicitly annotated development photos. No automatic probability claim.
"""
import math,time,hashlib
import numpy as np
import cv2 as cv
from small_regions import iou
from semantic_masks_r19 import semantic_evidence,verify_masked,gather,raw_choice
from semantic_sandwich import check
from mask_cooperation_r18 import strict,relaxed,encode

FEATURES=('nano_conf','nano_support','containment','occupancy','center_error','box_iou','width_log_error','height_log_error','mask_height','mask_area','mask_aspect','boundary_contrast','components','sam_score','stability','union_support','high_support','high_conf')
PROFILES={'geometry':tuple(range(15)),'union':tuple(range(16)),'scale':tuple(range(15))+(16,17),'all':tuple(range(18))}
def features(rgb,q,low,high,union,target,lab=None):
    ev=semantic_evidence(q,low,target);hi=semantic_evidence(q,high,target)
    e=ev['extent'] or dict(containment=0.,occupancy=0.,center_error=1.,box_iou=0.,width_ratio=1.,height_ratio=1.)
    m=np.uint8(q['mask']);h,w=m.shape;b=q['bbox']
    k=np.ones((3,3),np.uint8);inner=(m>0)&(cv.erode(m,k)==0);outer=(m==0)&(cv.dilate(m,k)>0)
    if lab is None:lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32)/255.
    contrast=float(np.linalg.norm(lab[inner].mean(axis=0)-lab[outer].mean(axis=0))) if inner.any() and outer.any() else 0.
    count,_=cv.connectedComponents(m,connectivity=8)
    return np.array([ev['nano_confidence'],ev['semantic_score'],e['containment'],e['occupancy'],e['center_error'],e['box_iou'],abs(math.log(max(1e-6,e['width_ratio']))),abs(math.log(max(1e-6,e['height_ratio']))),b[3],float(m.mean()),math.log(max(1e-6,b[2]*w/(b[3]*h))),contrast,min(8,count-1)/8,q['predicted_iou'],q['stability'],union['semantic_score'],hi['semantic_score'],hi['nano_confidence']],dtype=np.float64)

def fit(x,y,profile):
    """Fixed ridge-logistic Newton iterations; tiny linear classifier, not calibrated."""
    idx=list(PROFILES[profile]);x=np.asarray(x,np.float64)[:,idx];y=np.asarray(y,np.float64)
    if len(x)<12 or not (0<y.sum()<len(y)):raise ValueError('both labeled classes required')
    mean=x.mean(axis=0);std=np.maximum(x.std(axis=0),.05)
    z=np.column_stack([np.ones(len(x)),np.clip((x-mean)/std,-6,6)])
    weights=np.where(y>0,.5/max(1,y.sum()),.5/max(1,len(y)-y.sum()))*len(y)
    b=np.zeros(z.shape[1]);penalty=np.diag([.1]+[5.]*(len(b)-1))
    for _ in range(16):
        p=1/(1+np.exp(-np.clip(z@b,-30,30)))
        grad=z.T@(weights*(p-y))+penalty@b
        h=(z.T*(weights*p*(1-p)))@z+penalty
        step=np.linalg.solve(h,grad);b-=step
        if np.max(abs(step))<1e-8:break
    return dict(profile=profile,features=[FEATURES[i] for i in idx],mean=mean.tolist(),std=std.tolist(),weights=b.tolist())
def evidence(model,x):
    idx=list(PROFILES[model['profile']]);a=np.asarray(x,np.float64)[idx];b=np.asarray(model['weights'])
    z=np.clip((a-np.asarray(model['mean']))/np.asarray(model['std']),-6,6)
    return float(b[0]+z@b[1:])

def extra_prompts(low,high,target,limit=4):
    # Preserve low selection order; add only same-class proposals not covered.
    out=[]
    for q in high:
        if q['class_id']!=target:continue
        if any(iou(q['bbox'],p['bbox'])>=.5 for p in low+out):continue
        out.append(dict(q,source='nano_high'))
        if len(out)>=limit:break
    return out

def collect(rgb,high_rgb,selection,low_dets,detector,model,target,high_mode=True,union_mode=True,audit_pool=None,alternatives=None):
    """All candidates use the same low SAM embedding; true higher-res Nano is optional."""
    t=time.perf_counter();high=[];high_ms=0.
    if high_mode:
        if high_rgb is None or max(high_rgb.shape[:2])>384 or high_rgb.dtype!=np.uint8:raise ValueError('high raster')
        start=time.perf_counter();d=detector.detect(high_rgb);check(d,hashlib.sha256(high_rgb.tobytes()).hexdigest(),[high_rgb.shape[1],high_rgb.shape[0]]);high=d['regions'];high_ms=(time.perf_counter()-start)*1000
    base=selection['regions'][:8];extra=extra_prompts(base,high,target) if high_mode else []
    sel=dict(selection,regions=base+extra)
    rows,stats=gather(rgb,sel,model,'lazy',max_prompts=12)
    if audit_pool is not None:audit_pool.extend(rows)
    qs=[]
    for row in rows:
        q=raw_choice(row)
        if q is not None:qs.append(dict(q,source='low' if row['prompt']<len(base) else 'high'))
    u=[dict(semantic_score=0.) for _ in qs];union_ms=0.
    if union_mode:u,union_ms=verify_masked(rgb,qs,detector,target)
    lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32)/255. if qs else None
    for q,e in zip(qs,u):q['positive_features']=features(rgb,q,low_dets,high,e,target,lab).tolist()
    if alternatives is not None:
        for row in rows:
            for p in row['raw']+row['retry']:
                v=dict(p,source='low' if row['prompt']<len(base) else 'high')
                v['positive_features']=features(rgb,v,low_dets,high,dict(semantic_score=0.),target,lab).tolist()
                alternatives.append(v)
    stats.update(high_ms=high_ms,union_ms=union_ms,extra_prompts=len(extra),low_prompts=len(base),prompt_boxes=[p['bbox'] for p in sel['regions']],total_ms=(time.perf_counter()-t)*1000)
    return qs,stats

def classify(qs,model=None,threshold=None):
    """No mask silently discarded: unconfirmed proposals remain in review."""
    accepted=[];review=[]
    if model is not None and (threshold is None or not math.isfinite(threshold)):raise ValueError('threshold')
    for q in qs:
        s=evidence(model,q['positive_features']) if model is not None else None
        v=dict(q,positive_score=s)
        (accepted if s is None or s>=threshold else review).append(v)
    return accepted,review
