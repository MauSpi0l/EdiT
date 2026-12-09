"""Small-scale local contrast proposals; no semantic identity or area preference."""
import cv2 as cv
import numpy as np
def iou(a,b):
    q=max(0,min(a[0]+a[2],b[0]+b[2])-max(a[0],b[0]))*max(0,min(a[1]+a[3],b[1]+b[3])-max(a[1],b[1]));return q/max(a[2]*a[3]+b[2]*b[3]-q,1e-9)
def small_regions(rgb):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or min(w,h)<16 or max(w,h)>192:raise ValueError('raster budget')
    lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32)/255
    a=cv.GaussianBlur(lab,(3,3),.6); cands=[]
    for sigma in (3.,6.,12.,24.):
        bg=cv.GaussianBlur(a,(0,0),sigma)
        sal=np.linalg.norm(a-bg,axis=2)
        med=float(np.median(sal));mad=float(np.median(np.abs(sal-med)))
        threshold=max(.025,med+3.5*max(mad,.004))
        m=np.uint8(sal>=threshold);m=cv.morphologyEx(m,cv.MORPH_CLOSE,np.ones((3,3),np.uint8))
        _,labels,stats,_=cv.connectedComponentsWithStats(m)
        for k,(x,y,bw,bh,area) in enumerate(stats[1:],1):
            if not 6<=area<=.075*w*h or not 3<=min(bw,bh) or bw*bh>.12*w*h or x==0 or y==0 or x+bw==w or y+bh==h:continue
            s=sal[labels==k];contrast=float(np.mean(s)); yy,xx=np.where((labels==k)&(sal>=max(threshold,float(s.max())*.58)))
            if len(xx)<6:continue
            x,y,bw,bh=int(xx.min()),int(yy.min()),int(xx.max()-xx.min()+1),int(yy.max()-yy.min()+1);density=len(xx)/(bw*bh)
            score=min(1.,contrast/max(threshold,.001)/3)*(.65+.35*density)
            cands.append(dict(bbox=[x/w,y/h,bw/w,bh/h],score=score,scale=sigma,contrast=contrast,support=1))
    out=[]
    for v in sorted(cands,key=lambda p:-p['score']):
        q=next((q for q in out if iou(v['bbox'],q['bbox'])>=.5),None)
        if q is not None:
            q['_scales'].add(v['scale']);q['support']=len(q['_scales']);continue
        out.append(dict(v,_scales={v['scale']}))
    out=[q for q in out if q['support']>=2 and q['contrast']>=.035]
    out.sort(key=lambda q:-(q['score']+.04*q['support']))
    for q in out:q.pop('_scales')
    return out[:8]
