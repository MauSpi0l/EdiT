"""R14: bounded evidence layers; no cross-provider score arithmetic.
All frame providers must use the same verified RGB bytes. Class intent is optional
and must come from the caller, never annotations or file names.
"""
import hashlib,math
import cv2 as cv
import numpy as np
from small_regions import iou
from fusion import valid_box

def area(b):return b[2]*b[3]
def containment(a,b):
    x=max(0,min(a[0]+a[2],b[0]+b[2])-max(a[0],b[0]))
    y=max(0,min(a[1]+a[3],b[1]+b[3])-max(a[1],b[1]))
    return x*y/max(1e-9,area(a))
def check(report,digest,grid):
    if report['pixel_sha256']!=digest or report['grid']!=grid:raise ValueError('layer raster mismatch')
    if len(report['regions'])>32 or any(not valid_box(q['bbox']) for q in report['regions']):raise ValueError('layer geometry')
def choose(native,classic,semantic=None,target_class=None,recovery=None):
    """No target: only promote corroborated alternate geometry. Explicit class:
    semantically matched boxes lead; geometric corroboration breaks rank ties.
    A class score is not object relevance. Preserve the baseline as fallback."""
    if target_class is not None and (type(target_class)!=int or not 0<=target_class<80):raise ValueError('target class')
    n=list(native);c=list(classic);d=list(semantic or []);r=list(recovery or [])
    for group in (n,c,d,r):
        if len(group)>32 or any(not valid_box(q['bbox']) for q in group):raise ValueError('proposal budget')
    primary=n[0] if n else (c[0] if c else None)
    state='geometry_fallback'
    # Promotion only if a classical leading box has independent native support
    # and the native leader is NOT supported anywhere in the classical pool.
    if n and c and max((iou(n[0]['bbox'],q['bbox']) for q in c),default=0)<.5:
        if any(iou(c[0]['bbox'],q['bbox'])>=.5 for q in n[1:]):
            primary=c[0];state='geometry_consensus'
    # In free composition, semantic confidence alone cannot decide importance.
    # Permit a switch only on classical/semantic agreement and no support for the native leader.
    if target_class is None and n and c and d and state=='geometry_fallback':
        if all(iou(n[0]['bbox'],q['bbox'])<.5 for q in c+d):
            if any(q['confidence']>=.5 and iou(c[0]['bbox'],q['bbox'])>=.5 for q in d):
                primary=c[0];state='semantic_geometry_consensus'
    matched=[q for q in d if q['class_id']==target_class] if target_class is not None else []
    if matched:
        def support(q):return max((iou(q['bbox'],p['bbox']) for p in n+c),default=0)
        matched.sort(key=lambda q:(support(q)>=.5,q['confidence']),reverse=True)
        primary=matched[0];state='class_intent'
    ordered=[]
    if primary is not None:ordered.append(primary)
    # Separate ranked shelves; do not conflate their scores or remove contained parts.
    shelves=[n,c,matched if target_class is not None else d,r]
    for i in range(max(map(len,shelves),default=0)):
        for shelf in shelves:
            if i<len(shelf) and all(iou(shelf[i]['bbox'],q['bbox'])<.85 for q in ordered):
                ordered.append(shelf[i])
                if len(ordered)==24:return dict(primary=primary,state=state,regions=ordered)
    return dict(primary=primary,state=state,regions=ordered)
def segment(rgb,selection,checkpoint,model):
    """One embedding; best prompt mask must overlap its parent. No fake alpha."""
    from learned_provider import sam_masks
    from fusion import fuse_wide
    if selection['primary'] is None:return dict(masks=[],accepted=[],profile=None)
    prompts=[q['bbox'] for q in selection['regions'][:6]]
    masks,profile=sam_masks(rgb,checkpoint,'guided',boxes=prompts,model=model,max_masks=16)
    h,w=rgb.shape[:2];digest=hashlib.sha256(rgb.tobytes()).hexdigest()
    # Validate actual PNG pixels, area and geometry before using evidence.
    n=dict(provider='native_rank',grid=[w,h],input_a_sha256=digest,ranked_regions=[dict(bbox=b,score=0.) for b in prompts])
    s=dict(provider='sam2',grid=[w,h],input_a_sha256=digest,masks=masks)
    checked=fuse_wide(n,s);accepted=[]
    for q in checked['regions']:
        if q['sam_index'] is None:continue
        agreements=[iou(q['bbox'],b) for b in prompts]
        j=int(np.argmax(agreements))
        if agreements[j]>=.5:accepted.append(dict(prompt=j,mask_index=q['sam_index'],box_iou=agreements[j]))
    return dict(masks=masks,accepted=accepted,profile=profile)
class TemporalVerifier:
    """Conservative forward/backward optical-flow check. No identity transfer
    during occlusion; no predictions published as measurements."""
    def __init__(self):
        self.prev=None;self.box=None;self.frame=None;self.stream=None;self.streak=0
    def step(self,rgb,frame,stream,box):
        if type(frame)!=int or frame<0 or not isinstance(stream,str) or not stream:raise ValueError('frame identity')
        if rgb.dtype!=np.uint8 or rgb.ndim!=3 or rgb.shape[2]!=3 or max(rgb.shape[:2])>768:raise ValueError('raster')
        if box is not None and not valid_box(box):raise ValueError('box')
        gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY);h,w=gray.shape
        adjacent=self.frame is not None and frame==self.frame+1 and stream==self.stream and self.prev.shape==gray.shape
        state='unverified';support=0.;agreement=0.
        if adjacent and self.box is not None and box is not None:
            x,y,bw,bh=self.box;mask=np.zeros_like(gray)
            mask[int(y*h):min(h,math.ceil((y+bh)*h)),int(x*w):min(w,math.ceil((x+bw)*w))]=255
            points=cv.goodFeaturesToTrack(self.prev,48,.01,3,mask=mask)
            if points is not None and len(points)>=6:
                nxt,a,_=cv.calcOpticalFlowPyrLK(self.prev,gray,points,None)
                if nxt is not None:
                    back,b,_=cv.calcOpticalFlowPyrLK(gray,self.prev,nxt,None)
                    if back is not None:
                        good=(a.ravel()>0)&(b.ravel()>0)&(np.linalg.norm((back-points).reshape(-1,2),axis=1)<=1.5)
                        support=float(good.mean())
                        if good.sum()>=6 and support>=.6:
                            dx,dy=np.median((nxt-points).reshape(-1,2)[good],axis=0)/[w,h]
                            predicted=[x+float(dx),y+float(dy),bw,bh]
                            agreement=iou(predicted,box)
                            if agreement>=.5:state='temporally_supported'
        self.streak=self.streak+1 if state=='temporally_supported' else 0
        self.prev=gray;self.box=box;self.frame=frame;self.stream=stream
        return dict(state=state,support=support,box_iou=agreement,stable=self.streak>=2)
