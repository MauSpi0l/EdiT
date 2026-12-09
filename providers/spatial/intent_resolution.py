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
