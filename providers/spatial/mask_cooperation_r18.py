"""R18: prompt-proven mask evidence, conservative fallback and error attribution.
Original R15 selector is reproduced from the same raw predictions. No labels
enter the inference path. Every experimental profile is explicitly selectable.
"""
import hashlib,math,time
import cv2 as cv
import numpy as np
from fusion import valid_box
from small_regions import iou
from guided_local import guided

def mask_iou(a,b):
    return float(np.count_nonzero(a&b)/max(1,np.count_nonzero(a|b)))

def describe(mask,score,logits,box,prompt,variant,shape):
    h,w=shape;m=np.asarray(mask,dtype=bool);l=np.asarray(logits);p=float(score)
    if m.shape!=shape or not 0<m.sum()<m.size or not math.isfinite(p) or not 0<=p<=1 or l.ndim!=2 or not np.isfinite(l).all():return None
    x,y,bw,bh=cv.boundingRect(np.uint8(m));bb=[x/w,y/h,bw/w,bh/h]
    overlap=float(iou(bb,box));stability=float(np.count_nonzero(l>1.)/max(1,np.count_nonzero(l>-1.)))
    bx,by,ww,hh=box
    x0=max(0,int(math.floor(bx*w)));y0=max(0,int(math.floor(by*h)))
    x1=min(w,int(math.ceil((bx+ww)*w)));y1=min(h,int(math.ceil((by+hh)*h)))
    containment=float(np.count_nonzero(m[y0:y1,x0:x1])/m.sum())
    return dict(mask=m,bbox=bb,prompt_bbox=box,prompt=prompt,variant=variant,predicted_iou=p,stability=stability,box_iou=overlap,containment=containment,score=p*stability*overlap)

def strict(q):
    return q['predicted_iou']>=.80 and q['stability']>=.90 and q['box_iou']>=.5

def relaxed(q):
    # Experimental, fixed before evaluation. Only rejected prompts, stronger
    # box evidence and containment, never override a strict accepted mask.
    return q['predicted_iou']>=.75 and q['stability']>=.75 and q['box_iou']>=.60 and q['containment']>=.85

def best(qs,gate):
    return max((q for q in qs if gate(q)),key=lambda q:q['score'],default=None)

def gather(rgb,selection,model,retry=True):
    from learned_provider import torch_cpu
    from sam2.sam2_image_predictor import SAM2ImagePredictor
    torch=torch_cpu()
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(h,w) or max(h,w)>192:raise ValueError('raster')
    prompts=selection['regions'][:8]
    for q in prompts:
        if not valid_box(q['bbox']):raise ValueError('prompt box')
    rows=[];t=time.perf_counter();embedding_ms=multi_ms=retry_ms=0.;retry_calls=0
    if prompts:
        pred=SAM2ImagePredictor(model)
        with torch.inference_mode():
            pred.set_image(np.array(rgb,copy=True,order='C'));embedding_ms=(time.perf_counter()-t)*1000
            for j,q in enumerate(prompts):
                b=q['bbox'];x,y,bw,bh=b
                box=np.array([x*w,y*h,min(w-1,(x+bw)*w),min(h-1,(y+bh)*h)],np.float32)
                def ask(multi):
                    masks,scores,logits=pred.predict(box=box,multimask_output=multi)
                    return [v for k,(m,p,l) in enumerate(zip(masks,scores,logits)) if (v:=describe(m,p,l,b,j,('multi' if multi else 'single')+str(k),(h,w))) is not None]
                start=time.perf_counter();raw=ask(True);multi_ms+=(time.perf_counter()-start)*1000
                extra=[]
                if retry and best(raw,strict) is None:
                    start=time.perf_counter();extra=ask(False);retry_ms+=(time.perf_counter()-start)*1000;retry_calls+=1
                rows.append(dict(prompt=j,bbox=b,raw=raw,retry=extra))
    return rows,dict(image_embeddings=int(bool(prompts)),prompts=len(prompts),retry_calls=retry_calls,embedding_ms=embedding_ms,multi_ms=multi_ms,retry_ms=retry_ms)

def refine_boundary(rgb,q):
    # Refine only a narrow boundary band; preserve definite interior/exterior.
    m=q['mask'];seed=np.float32(m);gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY).astype(np.float32)/255.
    kernel=np.ones((5,5),np.uint8);u=np.uint8(m)
    inner=cv.erode(u,kernel)>0;outer=cv.dilate(u,kernel)>0;band=outer&~inner
    # Crop with 2r halo around the changed band, then use the existing tiled filter.
    if not band.any():return q
    x,y,w,h=cv.boundingRect(np.uint8(band));r=2;hh,ww=m.shape
    x0=max(0,x-2*r);y0=max(0,y-2*r);x1=min(ww,x+w+2*r);y1=min(hh,y+h+2*r)
    a,_=guided(gray[y0:y1,x0:x1],seed[y0:y1,x0:x1],r=r,eps=.001)
    new=m.copy();patch=new[y0:y1,x0:x1];bb=band[y0:y1,x0:x1];patch[bb]=a[bb]>=.5
    if not new.any() or mask_iou(m,new)<.90:return q
    xx,yy,bw,bh=cv.boundingRect(np.uint8(new));box=[xx/ww,yy/hh,bw/ww,bh/hh]
    if iou(box,q['prompt_bbox'])<q['box_iou']-.05:return q
    return dict(q,mask=new,bbox=box,box_iou=float(iou(box,q['prompt_bbox'])),refined=True)

def choose(rows,rgb,profile='strict_retry'):
    if profile not in ('r15','strict_dedup','retry_only','strict_retry','relaxed_retry','guided_retry'):raise ValueError('profile')
    selected=[];audit=[]
    for row in rows:
        q=best(row['raw'],strict);reason='strict_multi'
        if q is None and profile not in ('r15','strict_dedup'):
            q=best(row['retry'],strict);reason='strict_single'
        if q is None and profile in ('relaxed_retry','guided_retry'):
            q=best(row['raw']+row['retry'],relaxed);reason='relaxed_geometry'
        if q is None:
            audit.append(dict(prompt=row['prompt'],state='unresolved'));continue
        if profile=='guided_retry' and reason=='relaxed_geometry':q=refine_boundary(rgb,q)
        selected.append(dict(q,accept_reason=reason))
        audit.append(dict(prompt=row['prompt'],state=reason))
    if profile in ('r15','retry_only'):return selected,audit
    # Preserve strict original selections. For near-identical masks only,
    # suppress lower-priority additions; overlapping people are not bbox-NMSed.
    ordered=sorted(selected,key=lambda q:(q['accept_reason']!='strict_multi',-q['score'],q['prompt']))
    kept=[]
    for q in ordered:
        if any(mask_iou(q['mask'],p['mask'])>=.90 for p in kept):
            audit[q['prompt'] if len(audit)>q['prompt'] else 0]['duplicate_suppressed']=True
            continue
        kept.append(q)
    kept.sort(key=lambda q:q['prompt'])
    return kept,audit

def encode(q):
    ok,png=cv.imencode('.png',np.uint8(q['mask'])*255)
    if not ok:raise ValueError('mask encode')
    return dict({k:v for k,v in q.items() if k!='mask'},mask_png_hex=png.tobytes().hex(),mask_sha256=hashlib.sha256(png.tobytes()).hexdigest(),area=int(q['mask'].sum()))

def segment(rgb,selection,model,profile='strict_retry'):
    rows,stats=gather(rgb,selection,model,retry=profile not in ('r15','strict_dedup'))
    t=time.perf_counter();m,audit=choose(rows,rgb,profile)
    stats['select_ms']=(time.perf_counter()-t)*1000
    return dict(masks=[encode(q) for q in m],image_embeddings=stats['image_embeddings'],profile=profile,telemetry=stats,audit=audit,applied=False,scope='experimental prompt-proven masks, not export alpha or calibrated certainty')
