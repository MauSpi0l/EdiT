"""R19 raw-first mask recovery and semantic/geometry verification.
No MSER, guided filter or cross-prompt dedup in this path.
Scores are evidence, not calibrated probabilities or individual identity.
"""
import math,time
import numpy as np
import cv2 as cv
from fusion import valid_box
from small_regions import iou
from mask_cooperation_r18 import describe,strict,relaxed,best,encode
from semantic_sandwich import check

def raw_choice(row,allow_retry=True):
    q=best(row['raw'],strict);reason='strict_multi'
    if q is None:q=best(row['raw'],relaxed);reason='relaxed_multi'
    if q is None and allow_retry:
        q=best(row['retry'],strict);reason='strict_single'
        if q is None:q=best(row['retry'],relaxed);reason='relaxed_single'
    return dict(q,accept_reason=reason) if q is not None else None

def gather(rgb,selection,model,policy='lazy',max_prompts=8):
    from learned_provider import torch_cpu
    from sam2.sam2_image_predictor import SAM2ImagePredictor
    if policy not in ('lazy','audit_all','raw_only'):raise ValueError('policy')
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(h,w) or max(h,w)>192:raise ValueError('raster')
    if type(max_prompts)!=int or not 1<=max_prompts<=12:raise ValueError('prompt budget')
    prompts=selection['regions'][:max_prompts];rows=[];stats=dict(image_embeddings=0,embedding_ms=0.,multi_ms=0.,retry_ms=0.,retry_calls=0,prompts=len(prompts))
    if not prompts:return rows,stats
    for q in prompts:
        if not valid_box(q['bbox']):raise ValueError('prompt')
    torch=torch_cpu();p=SAM2ImagePredictor(model)
    with torch.inference_mode():
        t=time.perf_counter();p.set_image(np.array(rgb,copy=True,order='C'));stats.update(image_embeddings=1,embedding_ms=(time.perf_counter()-t)*1000)
        for j,q in enumerate(prompts):
            b=q['bbox'];x,y,bw,bh=b
            box=np.array([x*w,y*h,min(w-1,(x+bw)*w),min(h-1,(y+bh)*h)],np.float32)
            def ask(multi):
                masks,scores,logits=p.predict(box=box,multimask_output=multi)
                return [v for k,(m,s,l) in enumerate(zip(masks,scores,logits)) if (v:=describe(m,s,l,b,j,('multi' if multi else 'single')+str(k),(h,w))) is not None]
            t=time.perf_counter();raw=ask(True);stats['multi_ms']+=(time.perf_counter()-t)*1000
            row=dict(prompt=j,bbox=b,raw=raw,retry=[],retry_ms=0.)
            need=(best(raw,strict) is None if policy=='audit_all' else raw_choice(row,False) is None)
            if policy!='raw_only' and need:
                t=time.perf_counter();row['retry']=ask(False);row['retry_ms']=(time.perf_counter()-t)*1000
                stats['retry_ms']+=row['retry_ms'];stats['retry_calls']+=1
            rows.append(row)
    return rows,stats

def extent(q,det):
    m=q['mask'];h,w=m.shape;x,y,bw,bh=det['bbox']
    x0=max(0,int(math.floor(x*w)));x1=min(w,int(math.ceil((x+bw)*w)))
    y0=max(0,int(math.floor(y*h)));y1=min(h,int(math.ceil((y+bh)*h)))
    patch=m[y0:y1,x0:x1];inside=int(patch.sum());area=int(m.sum());ba=max(1,patch.size)
    # Geometry on actual support, not just bounding rectangle.
    yy,xx=np.nonzero(m)
    dx=abs((float(xx.mean())+.5)/w-(x+bw/2))/max(bw,1/w)
    dy=abs((float(yy.mean())+.5)/h-(y+bh/2))/max(bh,1/h)
    return dict(containment=inside/max(1,area),occupancy=inside/ba,leakage=1-inside/max(1,area),
                center_error=math.hypot(dx,dy),width_ratio=q['bbox'][2]/bw,height_ratio=q['bbox'][3]/bh,box_iou=float(iou(q['bbox'],det['bbox'])))

def semantic_evidence(q,detections,target):
    # Match to the target class only; detector confidence is objectness*class
    # score, not proof of identity. Prompt and mask geometry both matter.
    candidates=[d for d in detections if d['class_id']==target and iou(d['bbox'],q['prompt_bbox'])>=.5]
    support=[]
    for d in candidates:
        g=extent(q,d);c=float(d['confidence'])
        # Conservative extent score: balanced containment + bbox agreement,
        # penalize off-center support. No fixed object-shape prior.
        v=c*math.sqrt(g['containment']*g['box_iou'])*max(0.,1-min(1.,g['center_error']))
        support.append((v,c,g))
    if not support:return dict(semantic_score=0.,nano_confidence=0.,extent=None)
    v,c,g=max(support,key=lambda a:a[0])
    return dict(semantic_score=v,nano_confidence=c,extent=g)

def verify_masked(rgb,qs,detector,target):
    """One additional Nano inference for union-masked image, not per object.
    Masked data can be out-of-distribution; use as optional corroboration."""
    if not qs:return [],0.
    union=np.zeros(rgb.shape[:2],bool)
    for q in qs:union|=q['mask']
    masked=np.where(union[:,:,None],rgb,np.uint8(114))
    t=time.perf_counter();d=detector.detect(masked)
    import hashlib
    check(d,hashlib.sha256(masked.tobytes()).hexdigest(),[rgb.shape[1],rgb.shape[0]])
    return [semantic_evidence(q,d['regions'],target) for q in qs],(time.perf_counter()-t)*1000

def choose(rows,detections,target,allow_retry=True,threshold=0.):
    if not 0<=threshold<=1:raise ValueError('threshold')
    out=[];audit=[]
    for row in rows:
        q=raw_choice(row,allow_retry)
        if q is None:audit.append(dict(prompt=row['prompt'],state='unresolved'));continue
        ev=semantic_evidence(q,detections,target);q=dict(q,**ev)
        if ev['semantic_score']<threshold:audit.append(dict(prompt=row['prompt'],state='semantic_rejected',**ev));continue
        out.append(q);audit.append(dict(prompt=row['prompt'],state=q['accept_reason'],**ev))
    return out,audit

def segment(rgb,selection,model,detections,target,threshold=0.,masked_detector=None,masked_threshold=0.):
    if type(target)!=int or not 0<=target<80 or not 0<=masked_threshold<=1:raise ValueError('explicit class required')
    rows,stats=gather(rgb,selection,model)
    qs,audit=choose(rows,detections,target,threshold=threshold)
    if masked_detector is not None:
        ev,ms=verify_masked(rgb,qs,masked_detector,target);stats['masked_ms']=ms
        for q,e in zip(qs,ev):q['masked_evidence']=e
        qs=[q for q in qs if q['masked_evidence']['semantic_score']>=masked_threshold]
    return dict(masks=[encode(q) for q in qs],audit=audit,telemetry=stats,applied=False,scope='explicit class and spatial corroboration; not individual identity or export alpha')
