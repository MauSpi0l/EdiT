"""Guided alpha estimation; no learned person detector or general transparency claim."""
import numpy as np
import cv2 as cv
def alpha_matte(rgb,trimap,transfer='srgb'):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or trimap.shape!=(h,w) or not 16<=min(w,h) or max(w,h)>192 or not np.isin(trimap,[0,128,255]).all():raise ValueError('matte geometry')
    f=trimap==255;b=trimap==0;u=trimap==128
    if not f.any() or not b.any():raise ValueError('foreground and background required')
    c=rgb.astype(np.float32)/255.
    if transfer=='srgb':c=np.where(c<=.04045,c/12.92,((c+.055)/1.055)**2.4)
    elif transfer=='bt709':c=np.where(c<.081,c/4.5,((c+.099)/1.099)**(1/.45))
    elif transfer!='linear':raise ValueError('explicit transfer required')
    def nearest(mask):
        dist,labels=cv.distanceTransformWithLabels(np.uint8(~mask),cv.DIST_L2,5,labelType=cv.DIST_LABEL_PIXEL)
        colors=np.zeros((int(labels.max())+1,3),np.float32);colors[labels[mask]]=c[mask];return dist,colors[labels]
    df,F=nearest(f);db,B=nearest(b);v=F-B;den=np.sum(v*v,axis=2);a=np.clip(np.sum((c-B)*v,axis=2)/np.maximum(den,1e-8),0,1)
    residual=np.linalg.norm(c-(a[:,:,None]*F+(1-a[:,:,None])*B),axis=2)
    valid=(den>=.012)&(residual<=.07)&(df<=40)&(db<=40)
    # Bounded edge-aware regularizer of valid observations, never fill unknowns.
    observed=a.copy()
    for _ in range(4):
        num=8*observed;denom=np.full(a.shape,8.,np.float32)
        for axis,shift in ((0,1),(0,-1),(1,1),(1,-1)):
            neighbor=np.roll(a,shift,axis=axis);support=np.roll(valid,shift,axis=axis)
            colors=np.roll(c,shift,axis=axis)
            if axis==0:support[0 if shift==1 else -1,:]=False
            else:support[:,0 if shift==1 else -1]=False
            weight=np.exp(-np.sum((c-colors)**2,axis=2)/.0025)*support
            num+=weight*neighbor;denom+=weight
        candidate=np.clip(num/denom,0,1)
        e=np.linalg.norm(c-(candidate[:,:,None]*F+(1-candidate[:,:,None])*B),axis=2)
        change=u&valid&(e<=residual+.002)
        a[change]=candidate[change];a[f]=1;a[b]=0
    a[f]=1;a[b]=0;valid[f|b]=True
    a[u&~valid]=0 # unresolved separate mask; not transparent evidence
    return a,valid
