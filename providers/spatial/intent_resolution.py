"""R15: rank-space evidence arbitration, bounded recovery and explicit preference.
Ranking is not a calibrated probability. Personal likelihood requires observed
feedback, never inferred from protected characteristics or image labels.
"""
import math
import numpy as np
import cv2 as cv
from small_regions import iou
from fusion import valid_box

def inside(b,p):
    return b[0]<=p[0]<b[0]+b[2] and b[1]<=p[1]<b[1]+b[3]

def recovery(rgb):
    """Generic signed local anomaly + spatial group, independent of class."""
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(w,h) or max(w,h)>192:raise ValueError('raster')
    lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32)/255.
    smooth=cv.GaussianBlur(lab,(3,3),.6)
    pool=[]
    for sigma in (4.,12.,24.):
        bg=cv.GaussianBlur(smooth,(0,0),sigma)
        residual=smooth-bg
        # Signed luminance and chroma allow dark and bright objects separately.
        for m in (residual[:,:,0],-residual[:,:,0],np.linalg.norm(residual[:,:,1:],axis=2)):
            med=float(np.median(m));mad=float(np.median(abs(m-med)))
            t=max(.025,med+3.5*max(mad,.004))
            mask=np.uint8(m>=t)
            mask=cv.morphologyEx(mask,cv.MORPH_CLOSE,np.ones((3,3),np.uint8))
            _,labels,stats,_=cv.connectedComponentsWithStats(mask)
            groups=[]
            for k,(x,y,bw,bh,a) in enumerate(stats[1:],1):
                if a<6 or min(bw,bh)<3 or bw*bh>.5*w*h or x==0 or y==0 or x+bw==w or y+bh==h:continue
                strength=float(m[labels==k].mean())
                score=strength*math.sqrt(a/(bw*bh))
                box=[x/w,y/h,bw/w,bh/h]
                groups.append((score,box))
            for score,box in sorted(groups,reverse=True)[:6]:
                pool.append(dict(bbox=box,score=score,source='signed_local'))
    out=[]
    for q in sorted(pool,key=lambda q:-q['score']):
        if all(iou(q['bbox'],p['bbox'])<.65 for p in out):out.append(q)
        if len(out)==8:break
    return out

def resolve(native,classic,semantic=(),extra=(),intent=None,limit=8):
    if not 1<=limit<=24:raise ValueError('output budget')
    groups=[list(native),list(classic),list(semantic),list(extra)]
    for g in groups:
        if len(g)>32 or any(not valid_box(p['bbox']) for p in g):raise ValueError('proposal geometry')
    if any(type(p.get('class_id'))!=int or not 0<=p['class_id']<80 or not math.isfinite(p.get('confidence',-1)) or not 0<=p['confidence']<=1 for p in groups[2]):raise ValueError('semantic evidence')
    intent={} if intent is None else intent
    if not isinstance(intent,dict) or set(intent)-{'class_id','positive','negative'}:raise ValueError('intent keys')
    target=intent.get('class_id')
    if target is not None and (type(target)!=int or not 0<=target<80):raise ValueError('class')
    def seeds(key):
        v=intent.get(key,[])
        if len(v)>16 or any(len(p)!=2 or any(not math.isfinite(x) or not 0<=x<1 for x in p) for p in v):raise ValueError('seed geometry')
        return v
    positive,negative=seeds('positive'),seeds('negative')
    if any(p==n for p in positive for n in negative):raise ValueError('conflicting seeds')
    # Explicit class intent keeps the class-specific shelf in priority order.
    # This avoids the measured R14 dilution of person Top8 by background boxes.
    if target is not None:
        groups[2]=[p for p in groups[2] if p['class_id']==target]
        pool=[p for p in groups[2] if all(inside(p['bbox'],s) for s in positive) and not any(inside(p['bbox'],s) for s in negative)]
        if not pool:return dict(state='unresolved_class',primary=None,regions=[],probability=None,margin=0.,needs_recovery=True)
        out=[dict(p,evidence_score=p['confidence']) for p in pool[:limit]]
        return dict(state='explicit_class',primary=out[0],regions=out,probability=None,margin=out[0]['confidence']-(out[1]['confidence'] if len(out)>1 else 0.),needs_recovery=False)
    candidates=[]
    for g in groups:
        for p in g:
            if not any(iou(p['bbox'],q['bbox'])>=.95 for q in candidates):candidates.append(p)
    out=[]
    for p in candidates:
        b=p['bbox']
        if not all(inside(b,s) for s in positive) or any(inside(b,s) for s in negative):continue
        support=[max((iou(b,q['bbox'])/(i+1) for i,q in enumerate(g)),default=0.) for g in groups]
        # Rank evidence is bounded per family; no raw score comparability assumption.
        score=sum(support[:3])+.25*support[3]
        out.append(dict(p,evidence_score=score,rank_support=support))
    out.sort(key=lambda q:-q['evidence_score'])
    # Suppress highly overlapping alternatives after scoring, not before consensus.
    kept=[]
    for p in out:
        if all(iou(p['bbox'],q['bbox'])<.85 for q in kept):kept.append(p)
        if len(kept)==limit:break
    if not kept:return dict(state='unresolved',primary=None,regions=[],probability=None,margin=0.,needs_recovery=True)
    margin=kept[0]['evidence_score']-(kept[1]['evidence_score'] if len(kept)>1 else 0.)
    # A disagreement is escalated rather than silently treated as a probability.
    return dict(state='guided_geometry' if positive or negative else 'rank_consensus',primary=kept[0],regions=kept,probability=None,margin=margin,needs_recovery=margin<.35 or sum(s>=.5 for s in kept[0]['rank_support'][:3])<2)

def preference_likelihood(accepted,rejected,prior=(1.,1.)):
    """Beta-Bernoulli posterior for one user-confirmed context; not pixel confidence.
    Independent sessions/decisions only; repeated frames must not increment counts."""
    if type(accepted)!=int or type(rejected)!=int or min(accepted,rejected)<0 or accepted+rejected>1000000:raise ValueError('feedback counts')
    a,b=prior
    if not all(math.isfinite(x) and x>0 for x in (a,b)):raise ValueError('prior')
    a+=accepted;b+=rejected
    return dict(posterior_mean=a/(a+b),posterior_variance=a*b/((a+b)**2*(a+b+1)),observations=accepted+rejected,scope='explicit preference feedback; not object accuracy')

def cascade(rgb,native,classic,nano=None,tiny=None,intent=None,allow_recovery=True):
    """Adaptive inference: cheap consensus, one chosen semantic provider, then
    targeted class-agnostic recovery. All providers consume the same RGB raster.
    Separate profiles permit fair ablation of each layer."""
    import hashlib
    from semantic_sandwich import check
    digest=hashlib.sha256(rgb.tobytes()).hexdigest();h,w=rgb.shape[:2]
    q=resolve(native,classic,intent=intent);calls=[];semantic=[]
    # A user-specified class cannot be inferred from geometry alone.
    if q['needs_recovery'] and nano is not None:
        d=nano.detect(rgb,digest);check(d,digest,[w,h]);semantic=d['regions'];calls.append(d['provider'])
        q=resolve(native,classic,semantic,intent=intent)
    if q['needs_recovery'] and tiny is not None:
        d=tiny.detect(rgb,digest);check(d,digest,[w,h]);calls.append(d['provider'])
        # Same detector family is not independent evidence; use Tiny as an
        # alternative, not a second vote. Preserve Nano explicit-class hits.
        if not semantic or (intent or {}).get('class_id') is None:
            semantic=d['regions']
        elif not any(p['class_id']==intent['class_id'] for p in semantic):
            semantic=d['regions']
        q=resolve(native,classic,semantic,intent=intent)
    if q['needs_recovery'] and allow_recovery and (intent or {}).get('class_id') is None:
        q=resolve(native,classic,semantic,recovery(rgb),intent=intent)
        calls.append('signed_local')
    return dict(**q,calls=calls,pixel_sha256=digest,grid=[w,h])

def feedback(events,context):
    """Local caller-supplied decisions only, deduplicated by decision id.
    An event may represent one independently confirmed preference, not a frame."""
    if not isinstance(context,str) or not context or len(context)>128 or len(events)>10000:raise ValueError('feedback budget')
    seen={};yes=no=0
    for e in events:
        if set(e)!={'decision_id','context','accepted'} or type(e['accepted'])!=bool or not isinstance(e['decision_id'],str) or not 1<=len(e['decision_id'])<=128 or not isinstance(e['context'],str) or not 1<=len(e['context'])<=128:raise ValueError('feedback event')
        key=e['decision_id'];value=(e['context'],e['accepted'])
        if key in seen:
            if seen[key]!=value:raise ValueError('conflicting decision')
            continue
        seen[key]=value
        if value[0]==context:
            yes+=int(value[1]);no+=int(not value[1])
    p=preference_likelihood(yes,no)
    p.update(accepted=yes,rejected=no,context=context,calibrated=False)
    return p

def confidence_bin(margin):
    if not math.isfinite(margin) or margin<0:raise ValueError('margin')
    return 0 if margin<.15 else 1 if margin<.35 else 2 if margin<.7 else 3

def grouped_calibration(rows):
    """Leave-one-source-out estimates of region hit probability. Fixed bins;
    no row or its source contributes to its own calibration. Not user preference."""
    if not rows or len(rows)>100000:raise ValueError('calibration size')
    groups={r['group'] for r in rows}
    if len(groups)<2:raise ValueError('independent source groups required')
    from collections import defaultdict
    totals=defaultdict(lambda:[0,0]);local=defaultdict(lambda:[0,0]);global_y=0;group_totals=defaultdict(lambda:[0,0])
    for r in rows:
        if type(r['hit'])!=bool:raise ValueError('label')
        k=confidence_bin(r['margin']);g=r['group'];y=int(r['hit'])
        for t in (totals[k],local[g,k],group_totals[g]):
            t[0]+=y;t[1]+=1
        global_y+=y
    estimates=[];baseline=[]
    for r in rows:
        k=confidence_bin(r['margin']);g=r['group'];y,n=totals[k];ly,ln=local[g,k];gy,gn=group_totals[g]
        p=(y-ly+1)/(n-ln+2);base=(global_y-gy+1)/(len(rows)-gn+2)
        estimates.append(dict(group=g,probability=p,calibration_examples=n-ln,hit=r['hit']))
        baseline.append((base-r['hit'])**2)
    brier=sum((r['probability']-r['hit'])**2 for r in estimates)/len(estimates)
    constant=sum(baseline)/len(baseline)
    return dict(scope='source-held-out region hit calibration; dependent variants, not personalized preference',brier=brier,heldout_constant_brier=constant,promotion_allowed=brier<constant,rows=estimates)

def segment_targeted(rgb,selection,model):
    """One SAM embedding and one retained mask per specific prompt.
    Mask provenance is not reconstructed via a later maximum-IoU guess."""
    import hashlib
    from learned_provider import torch_cpu
    from sam2.sam2_image_predictor import SAM2ImagePredictor
    torch=torch_cpu()
    h,w=rgb.shape[:2]
    if not 16<=min(w,h) or max(w,h)>192:raise ValueError('mask raster')
    prompts=selection['regions'][:8];result=[]
    if not prompts:return dict(masks=[],image_embeddings=0)
    pred=SAM2ImagePredictor(model)
    with torch.inference_mode():
        pred.set_image(np.array(rgb,copy=True,order='C'))
        for j,q in enumerate(prompts):
            b=q['bbox']
            if not valid_box(b):raise ValueError('prompt bounds')
            x,y,bw,bh=b
            box=np.array([x*w,y*h,min(w-1,(x+bw)*w),min(h-1,(y+bh)*h)],np.float32)
            masks,scores,logits=pred.predict(box=box,multimask_output=True)
            choices=[]
            for m,p,l in zip(masks,scores,logits):
                m=np.asarray(m,dtype=bool);p=float(p)
                if m.shape!=(h,w) or not 0<m.sum()<m.size or not math.isfinite(p) or not .0<=p<=1.:continue
                a,bw0,c,d=cv.boundingRect(np.uint8(m));bb=[a/w,bw0/h,c/w,d/h]
                overlap=iou(bb,b)
                stability=float(np.count_nonzero(l>1.)/max(1,np.count_nonzero(l>-1.)))
                if p<.80 or stability<.90 or overlap<.5:continue
                choices.append((p*stability*overlap,m,bb,p,stability,overlap))
            if not choices:continue
            _,m,bb,p,stability,overlap=max(choices,key=lambda v:v[0])
            ok,png=cv.imencode('.png',np.uint8(m)*255)
            if not ok:raise ValueError('mask encoding')
            result.append(dict(prompt=j,prompt_bbox=b,bbox=bb,mask_png_hex=png.tobytes().hex(),mask_sha256=hashlib.sha256(png.tobytes()).hexdigest(),area=int(m.sum()),predicted_iou=p,stability=stability,box_iou=overlap))
    return dict(masks=result,image_embeddings=1,scope='one selected mask per prompt; no identity or calibrated quality claim')
