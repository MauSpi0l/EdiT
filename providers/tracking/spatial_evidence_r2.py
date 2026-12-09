"""Spatial evidence R2, bounded classical descriptors; no biometric identity.
Depth is a perspective proxy unless a separately supplied depth map exists.
Orientation is a 2-D gradient axis, not anatomical heading or skeleton.
Deformation is a normalized crop affine residual, not 3-D reconstruction.
"""
import cv2 as cv
import numpy as np
import math
def unit(x):
    x=np.asarray(x,dtype=np.float64).ravel();n=np.linalg.norm(x)
    return (x/n).tolist() if n>1e-10 else None
def crop(rgb,b):
    h,w=rgb.shape[:2];x,y,bw,bh=b
    p=rgb[max(0,int(y*h)):min(h,math.ceil((y+bh)*h)),max(0,int(x*w)):min(w,math.ceil((x+bw)*w))]
    if min(p.shape[:2])<8:return None
    return cv.resize(p,(32,64),interpolation=cv.INTER_AREA)
def describe(rgb,b,depth=None,pose=None):
    p=crop(rgb,b)
    if p is None:return {}
    g=cv.cvtColor(p,cv.COLOR_RGB2GRAY)
    gx=cv.Sobel(g,cv.CV_32F,1,0);gy=cv.Sobel(g,cv.CV_32F,0,1)
    mag,ang=cv.cartToPolar(gx,gy);bins=np.minimum(8,(ang%np.pi*9/np.pi).astype(int))
    hog=[]
    for y in range(0,64,16):
        for x in range(0,32,16):
            z=np.s_[y:y+16,x:x+16];hog.extend(np.bincount(bins[z].ravel(),weights=mag[z].ravel(),minlength=9))
    mid=g[1:-1,1:-1];lbp=np.zeros_like(mid)
    for k,(dy,dx) in enumerate([(-1,-1),(-1,0),(-1,1),(0,1),(1,1),(1,0),(1,-1),(0,-1)]):
        lbp|=((g[1+dy:63+dy,1+dx:31+dx]>=mid).astype(np.uint8)<<k)
    texture=unit(np.bincount(lbp.ravel(),minlength=256))
    hsv=cv.cvtColor(p,cv.COLOR_RGB2HSV);color=[]
    for strip in np.array_split(hsv,4,axis=0):
        q=cv.calcHist([strip],[0,1],None,[8,4],[0,180,0,256]).ravel();color.extend(q/max(1,q.sum()))
    axis=None;energy=float(mag.sum())
    if energy>1:
        c=float((mag*np.cos(2*ang)).sum()/energy);s=float((mag*np.sin(2*ang)).sum()/energy)
        if math.hypot(c,s)>.2:axis=[c,s]
    x,y,w,h=b
    dep=None
    if depth is not None:
        dh,dw=depth.shape;z=depth[max(0,int(y*dh)):min(dh,math.ceil((y+h)*dh)),max(0,int(x*dw)):min(dw,math.ceil((x+w)*dw))]
        v=z[np.isfinite(z)]
        valid=depth[np.isfinite(depth)]
        if v.size and valid.size:
            # Normalize using frame percentiles; relative map only, not meters.
            lo,hi=np.percentile(valid,[5,95])
            if hi-lo>1e-8:dep=float(np.clip((np.median(v)-lo)/(hi-lo),0,1))
    pose_axis=None
    if pose is not None:
        # COCO keypoints: shoulders 5/6, hips 11/12, normalized image coordinates.
        z=np.asarray(pose,dtype=float)
        if z.shape==(17,3) and np.isfinite(z).all() and min(z[[5,6,11,12],2])>=.5:
            v=(z[5,:2]+z[6,:2]-z[11,:2]-z[12,:2])/2
            if np.linalg.norm(v)>1e-6:pose_axis=unit(v)
    return dict(pose_axis=pose_axis,texture=texture,hog=unit(hog),identity=unit(color),axis=axis,depth=dep,depth_proxy=float(y+h),patch=g.tolist())
def cosine(a,b):
    if a is None or b is None:return None
    return float(np.clip(np.dot(a,b),0,1))
def deformation(a,b):
    if a is None or b is None:return None
    a=np.asarray(a,np.uint8);b=np.asarray(b,np.uint8)
    p=cv.goodFeaturesToTrack(a,24,.02,3)
    if p is None or len(p)<6:return None
    q,s,_=cv.calcOpticalFlowPyrLK(a,b,p,None)
    if q is None:return None
    r,t,_=cv.calcOpticalFlowPyrLK(b,a,q,None)
    if r is None:return None
    ok=(s.ravel()>0)&(t.ravel()>0)&(np.linalg.norm((r-p).reshape(-1,2),axis=1)<1.5)
    if ok.sum()<6:return None
    x=p.reshape(-1,2)[ok];y=q.reshape(-1,2)[ok]
    mat,inliers=cv.estimateAffinePartial2D(x,y,method=cv.LMEDS)
    if mat is None or inliers is None or inliers.mean()<.6:return None
    residual=np.linalg.norm(x@mat[:,:2].T+mat[:,2]-y,axis=1)
    return float(np.exp(-np.median(residual)/3))
def cues(a,b):
    if not a or not b:return []
    out=[]
    for k,w in [('texture',.10),('hog',.12),('identity',.12)]:
        v=cosine(a.get(k),b.get(k))
        if v is not None:out.append((w,v))
    x,y=a.get('axis'),b.get('axis')
    if x is not None and y is not None:
        out.append((.04,(1+float(np.dot(x,y))/(np.linalg.norm(x)*np.linalg.norm(y)))/2))
    p,q=a.get('pose_axis'),b.get('pose_axis')
    if p is not None and q is not None:out.append((.06,(1+float(np.clip(np.dot(p,q),-1,1)))/2))
    # Use actual supplied relative maps only when both observations have one.
    p,q=a.get('depth'),b.get('depth')
    if p is not None and q is not None:out.append((.08,math.exp(-3*abs(p-q))))
    # Perspective proxy is deliberately weak, and never treated as metric depth.
    x,y=a.get('depth_proxy'),b.get('depth_proxy')
    if (p is None or q is None) and x is not None and y is not None:out.append((.03,math.exp(-3*abs(x-y))))
    v=deformation(a.get('patch'),b.get('patch'))
    if v is not None:out.append((.06,v))
    return out
def selftest():
    rng=np.random.default_rng(7);a=rng.integers(0,256,(64,32,3),dtype=np.uint8)
    x=describe(a,[0,0,1,1]);assert len(x['texture'])==256 and len(x['hog'])==72 and len(x['identity'])==128
    assert cosine(x['texture'],x['texture'])>0.9999
    assert x['depth'] is None and x['depth_proxy']==1
    assert describe(a,[0,0,.01,.01])=={}
    depth=np.arange(64*32,dtype=float).reshape(64,32)
    pose=np.zeros((17,3));pose[:,2]=.9;pose[[5,6],1]=.2;pose[[11,12],1]=.6
    z=describe(a,[0,0,1,1],depth,pose);assert abs(z['depth']-.5)<1e-9 and z['pose_axis']==[0.,-1.]
    assert all(0<=s<=1.000001 for _,s in cues(x,x))
if __name__=='__main__':selftest();print('spatial evidence invariants passed')
