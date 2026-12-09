"""Independent, bounded dominant-region proposals, not object identity."""
import cv2 as cv
import numpy as np
from features import classify

def proposals(rgb):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 3<=min(w,h) or max(w,h)>192: raise ValueError('raster budget')
    lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32)/255
    smooth=cv.GaussianBlur(lab,(5,5),1.2)
    if float(np.max(np.std(lab,axis=(0,1))))<.008:return []
    b=max(2,min(w,h)//12)
    border=np.concatenate([smooth[:b].reshape(-1,3),smooth[-b:].reshape(-1,3),smooth[:, :b].reshape(-1,3),smooth[:,-b:].reshape(-1,3)])
    bins=np.minimum((border*8).astype(int),7); ids=bins@np.array([64,8,1]); counts=np.bincount(ids,minlength=512)
    centers=np.stack([border[ids==i].mean(axis=0) for i in np.argsort(counts)[-8:] if counts[i]>0]);dist=np.min(np.linalg.norm(smooth[:,:,None,:]-centers[None,None,:,:],axis=3),axis=2)
    global_dist=np.linalg.norm(smooth-smooth.mean(axis=(0,1)),axis=2)
    def norm(a):return np.clip(a/max(float(np.quantile(a,.95)),1e-6),0,1)
    sal=.65*norm(dist)+.35*norm(global_dist)
    cands=[]
    def add(box,source):
        x,y,bw,bh=box;x=max(0,int(x));y=max(0,int(y));bw=min(w-x,int(bw));bh=min(h-y,int(bh));area=bw*bh/(w*h)
        if not .015<=area<=.95 or min(bw,bh)<3:return
        inside=sal[y:y+bh,x:x+bw];pad=max(3,round(min(bw,bh)*.2));x0=max(0,x-pad);x1=min(w,x+bw+pad);y0=max(0,y-pad);y1=min(h,y+bh+pad)
        outer=sal[y0:y1,x0:x1];ring=(float(outer.sum())-float(inside.sum()))/max(1,outer.size-inside.size)
        coverage=float(inside.sum())/max(float(sal.sum()),1e-6)
        density=float(inside.mean());contrast=max(0.,density-ring)
        score=.42*density+.28*coverage+.30*contrast
        cands.append(dict(bbox=[x/w,y/h,bw/w,bh/h],score=score,source=source))
    for v in classify(rgb)['regions']:
        x,y,bw,bh=v['bbox'];add([round(x*w),round(y*h),round(bw*w),round(bh*h)],'contour')
    for threshold in (.38,.52,.66):
        m=np.uint8(sal>=threshold);m=cv.morphologyEx(m,cv.MORPH_CLOSE,np.ones((5,5),np.uint8));n,labels,stats,_=cv.connectedComponentsWithStats(m)
        valid=[s for s in stats[1:] if s[4]>=.008*w*h]
        for x,y,bw,bh,_ in sorted(valid,key=lambda s:-s[4])[:8]:add([x,y,bw,bh],'saliency')
        if valid:
            x=min(s[0] for s in valid);y=min(s[1] for s in valid);xx=max(s[0]+s[2] for s in valid);yy=max(s[1]+s[3] for s in valid);add([x,y,xx-x,yy-y],'saliency_union')
    def iou(a,b):
        i=max(0,min(a[0]+a[2],b[0]+b[2])-max(a[0],b[0]))*max(0,min(a[1]+a[3],b[1]+b[3])-max(a[1],b[1]));return i/max(a[2]*a[3]+b[2]*b[3]-i,1e-9)
    out=[]
    for v in sorted(cands,key=lambda p:-p['score']):
        if all(iou(v['bbox'],q['bbox'])<.55 for q in out):out.append(v)
        if len(out)>=8:break
    return out

def primary(rgb):
    r=proposals(rgb)
    return dict(state='candidate' if r else 'insufficient',region=r[0] if r else None,proposals=r,scope='heuristic single dominant region; not calibrated identity')

# User-confirmed seeds: foreground/background evidence is not an automatic prediction.
def guided_mask(rgb,positive,negative):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(w,h) or max(w,h)>192: raise ValueError('guided raster budget')
    if not 1<=len(positive)<=16 or not 1<=len(negative)<=16:raise ValueError('seed budget')
    def points(seq):
        q=np.asarray(seq,dtype=np.float64)
        if q.shape!=(len(seq),2) or not np.isfinite(q).all() or (q<0).any() or (q[:,0]>=w).any() or (q[:,1]>=h).any():raise ValueError('seed outside raster')
        return np.floor(q).astype(np.int32)
    p,n=points(positive),points(negative)
    if np.min(np.linalg.norm(p[:,None]-n[None,:],axis=2))<=6:raise ValueError('conflicting seeds')
    if float(np.max(np.std(rgb.astype(np.float32),axis=(0,1))))<2:return dict(state='insufficient',polygon=None)
    lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32)
    def dist(q):return np.min(np.linalg.norm(lab[:,:,None]-lab[q[:,1],q[:,0]][None,None],axis=3),axis=2)
    mask=np.where(dist(p)<dist(n),cv.GC_PR_FGD,cv.GC_PR_BGD).astype(np.uint8)
    for x,y in p:cv.circle(mask,(int(x),int(y)),2,cv.GC_FGD,-1)
    for x,y in n:cv.circle(mask,(int(x),int(y)),2,cv.GC_BGD,-1)
    if min(np.count_nonzero((mask==0)|(mask==2)),np.count_nonzero((mask==1)|(mask==3)))<5:return dict(state='insufficient',polygon=None)
    cv.grabCut(cv.cvtColor(rgb,cv.COLOR_RGB2BGR),mask,None,np.zeros((1,65),np.float64),np.zeros((1,65),np.float64),3,cv.GC_INIT_WITH_MASK)
    fg=np.uint8((mask==cv.GC_FGD)|(mask==cv.GC_PR_FGD));num,labels,stats,_=cv.connectedComponentsWithStats(fg)
    ids={int(labels[y,x]) for x,y in p}
    if len(ids)!=1 or 0 in ids:return dict(state='ambiguous_components',polygon=None)
    selected=np.uint8(labels==next(iter(ids)))
    if any(selected[y,x] for x,y in n):return dict(state='seed_conflict',polygon=None)
    cs,_=cv.findContours(selected,cv.RETR_EXTERNAL,cv.CHAIN_APPROX_SIMPLE);c=max(cs,key=cv.contourArea)
    per=cv.arcLength(c,True);poly=cv.approxPolyDP(c,max(.75,.012*per),True)
    if not 3<=len(poly)<=64:return dict(state='complex_contour',polygon=None)
    filled=np.zeros_like(selected);cv.fillPoly(filled,[poly],1)
    agreement=np.count_nonzero(filled&selected)/max(1,np.count_nonzero(filled|selected))
    if agreement<.90 or any(not filled[y,x] for x,y in p) or any(filled[y,x] for x,y in n):return dict(state='polygon_loss',polygon=None,agreement=agreement)
    x,y,bw,bh=cv.boundingRect(c)
    return dict(state='mask_candidate',polygon=(poly[:,0]/[w,h]).tolist(),bbox=[x/w,y/h,bw/w,bh/h],area_fraction=float(selected.mean()),polygon_agreement=agreement,scope='user-guided, requires preview; normalized raster coordinates')
