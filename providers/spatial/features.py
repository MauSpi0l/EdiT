"""Bounded CPU spatial evidence; no trained weights or journal mutation."""
import cv2 as cv
import numpy as np
import math
cv.setNumThreads(1)
cv.setRNGSeed(7)

def gray(rgb):
    return cv.cvtColor(rgb,cv.COLOR_RGB2GRAY)

def classify(rgb):
    h,w=rgb.shape[:2]; g=gray(rgb)
    edge=cv.Canny(g,50,120)
    cs,_=cv.findContours(edge,cv.RETR_EXTERNAL,cv.CHAIN_APPROX_SIMPLE)
    out=[]; union=np.zeros((h,w),np.uint8)
    for c in sorted(cs,key=cv.contourArea,reverse=True)[:32]:
        a=cv.contourArea(c);p=cv.arcLength(c,True)
        if a<12 or p<=0: continue
        x,y,bw,bh=cv.boundingRect(c); poly=cv.approxPolyDP(c,.025*p,True); n=len(poly)
        hull=cv.convexHull(c); solidity=a/max(cv.contourArea(hull),1e-9)
        (_, _),(rw,rh),_=cv.minAreaRect(c); extent=a/max(rw*rh,1e-9)
        circle=min(1.,4*math.pi*a/(p*p)); border=x==0 or y==0 or x+bw>=w or y+bh>=h
        aspect=max(rw,rh)/max(min(rw,rh),1e-9)
        kind='unknown'
        if not border and solidity>=.90:
            if n==3: kind='triangle'
            elif n==4 and extent>=.86: kind='square' if aspect<=1.12 else 'rectangle'
            elif n>=5 and circle>=.70 and aspect<=1.18: kind='circle_candidate'
            elif n>=5 and circle>=.45 and extent>=.65 and aspect>1.18: kind='ellipse_candidate'
            elif 5<=n<=8: kind='polygon_candidate'
        mask=np.zeros_like(union); cv.drawContours(mask,[c],-1,1,-1); union|=mask
        out.append(dict(bbox=[x/w,y/h,bw/w,bh/h],kind=kind,area_fraction=float(mask.mean()),circularity=circle,solidity=solidity,extent=extent,vertices=n,clipped=border,polygon=(poly[:,0]/[w,h]).tolist()))
        if len(out)==8: break
    quadrants=[float(x.mean()) if x.size else 0. for row in np.array_split(union,3,axis=0) for x in np.array_split(row,3,axis=1)]
    return dict(regions=out,area_union=float(union.mean()),area_grid=quadrants,scope='contour proposals, not semantic silhouettes')

def projective(a,b,polygon):
    """Anchor-only features, mutual ratio, robust projective consensus."""
    h,w=a.shape; poly=np.asarray(polygon,np.float32)
    if poly.ndim!=2 or poly.shape[1]!=2 or not 3<=len(poly)<=64 or not np.isfinite(poly).all() or (poly<0).any() or (poly[:,0]>=w).any() or (poly[:,1]>=h).any(): raise ValueError('polygon outside anchor')
    mask=np.zeros_like(a);cv.fillPoly(mask,[np.round(poly).astype(np.int32)],255)
    sift=cv.SIFT_create(nfeatures=512,contrastThreshold=.015)
    ka,da=sift.detectAndCompute(a,mask);kb,db=sift.detectAndCompute(b,None)
    def fail(reason,**extra):return dict(state='unresolved',reason=reason,polygon_px=None,**extra)
    if da is None or db is None or min(len(da),len(db))<8:return fail('insufficient_features')
    bf=cv.BFMatcher(cv.NORM_L2)
    def ratio(x,y):return {m.queryIdx:m.trainIdx for pair in bf.knnMatch(x,y,k=2) if len(pair)==2 for m,n in [pair] if m.distance<.76*n.distance}
    ab=ratio(da,db);ba=ratio(db,da);pairs=[(i,j) for i,j in ab.items() if ba.get(j)==i]
    if len(pairs)<8:return fail('insufficient_unique_matches',matches=len(pairs))
    x=np.float32([ka[i].pt for i,j in pairs]);y=np.float32([kb[j].pt for i,j in pairs])
    return fit_projective(x,y,poly,b.shape)
def fit_projective(x,y,polygon,shape):
    """Shared guarded geometry for classical and learned feature providers."""
    def fail(reason,**extra):return dict(state='unresolved',reason=reason,polygon_px=None,**extra)
    h,w=shape;poly=np.asarray(polygon,np.float32);x=np.asarray(x,np.float32);y=np.asarray(y,np.float32)
    if poly.ndim!=2 or poly.shape[1]!=2 or not 3<=len(poly)<=64 or not np.isfinite(poly).all() or (poly<0).any() or (poly[:,0]>=w).any() or (poly[:,1]>=h).any():return fail('invalid_anchor')
    if x.ndim!=2 or x.shape[1]!=2 or x.shape!=y.shape or not 8<=len(x)<=512 or not np.isfinite(x).all() or not np.isfinite(y).all():return fail('invalid_matches')
    valid=[i for i,p in enumerate(x) if cv.pointPolygonTest(poly,tuple(float(v) for v in p),False)>=0 and 0<=y[i,0]<w and 0<=y[i,1]<h]
    x=x[valid];y=y[valid]
    if min(len(np.unique(x,axis=0)),len(np.unique(y,axis=0)))<8:return fail('insufficient_unique_matches')
    H,m=cv.findHomography(x,y,cv.RANSAC,2.,maxIters=1000,confidence=.995)
    if H is None or m is None or not np.isfinite(H).all():return fail('degenerate_model')
    good=m.ravel()!=0; count=int(good.sum()); fraction=count/len(x)
    if count<8 or fraction<.65:return fail('weak_consensus',inliers=count,matches=len(x))
    area=abs(cv.contourArea(poly));coverage=abs(cv.contourArea(cv.convexHull(x[good])))/max(area,1.)
    if coverage<.15:return fail('clustered_support',coverage=coverage)
    try: inverse=np.linalg.inv(H)
    except np.linalg.LinAlgError:return fail('singular_model')
    q=cv.perspectiveTransform(x[good,None,:],H)[:,0]; rev=cv.perspectiveTransform(y[good,None,:],inverse)[:,0]
    err=np.maximum(np.linalg.norm(q-y[good],axis=1),np.linalg.norm(rev-x[good],axis=1))
    if not np.isfinite(err).all() or np.quantile(err,.9)>2.5:return fail('symmetric_error')
    corners=cv.perspectiveTransform(poly[:,None,:],H)[:,0]; area2=cv.contourArea(corners,oriented=True); area1=cv.contourArea(poly,oriented=True)
    den=np.c_[poly,np.ones(len(poly))]@H[2]
    if not np.isfinite(corners).all() or np.min(np.abs(den))<1e-6 or np.min(den)*np.max(den)<=0 or area2*area1<=0 or not .2<=abs(area2/area1)<=5 or (corners<0).any() or (corners[:,0]>=w).any() or (corners[:,1]>=h).any():return fail('invalid_warp')
    return dict(state='planar_candidate',matrix=H.tolist(),polygon_px=corners.tolist(),inliers=count,matches=len(x),coverage=coverage,p90_symmetric_px=float(np.quantile(err,.9)))

def flow(a,b,points,prediction=None):
    p=np.asarray(points,np.float32).reshape(-1,1,2);h,w=a.shape
    if a.shape!=b.shape or not 1<=len(p)<=8 or not np.isfinite(p).all() or (p<0).any() or (p[:,:,0]>=w).any() or (p[:,:,1]>=h).any():raise ValueError('point geometry')
    # Symmetric prefilter reduces interpolation bias of high-frequency texture.
    a=cv.GaussianBlur(a,(5,5),.8);b=cv.GaussianBlur(b,(5,5),.8)
    kw=dict(winSize=(21,21),maxLevel=3,criteria=(cv.TERM_CRITERIA_EPS|cv.TERM_CRITERIA_COUNT,40,.005))
    flags=0; init=None
    if prediction is not None:
        init=np.asarray(prediction,np.float32).reshape(p.shape).copy()
        if not np.isfinite(init).all() or (init<0).any() or (init[:,:,0]>=w).any() or (init[:,:,1]>=h).any():raise ValueError('prediction geometry')
        flags=cv.OPTFLOW_USE_INITIAL_FLOW
    q,s,e=cv.calcOpticalFlowPyrLK(a,b,p,init,flags=flags,**kw)
    if q is None:return [None]*len(p)
    valid=(s.ravel()!=0)&np.isfinite(q[:,0]).all(axis=1)&np.isfinite(e.ravel());safe=q.copy();safe[~valid]=p[~valid]
    back,t,_=cv.calcOpticalFlowPyrLK(b,a,safe,p.copy(),flags=cv.OPTFLOW_USE_INITIAL_FLOW,**kw)
    if back is None:return [None]*len(p)
    fb=np.linalg.norm(back[:,0]-p[:,0],axis=1)
    valid=valid&(t.ravel()!=0)&np.isfinite(fb)&(fb<=1.)&(e.ravel()<=25)&(q[:,0,0]>=0)&(q[:,0,0]<w)&(q[:,0,1]>=0)&(q[:,0,1]<h)
    return [dict(point_px=q[i,0].tolist(),fb_px=float(fb[i]),error=float(e[i,0])) if ok else None for i,ok in enumerate(valid)]

def evaluate_pair(previous,current,anchor,polygon,points,prediction=None):
    # No frame means no visual observation. Cuts invalidate local continuity.
    if current is None:return dict(state='no_frame',observations=[],recovery=None)
    a,b=gray(previous),gray(current)
    if a.shape!=b.shape or gray(anchor).shape!=b.shape:raise ValueError('raster mismatch')
    hist=lambda g:cv.calcHist([g],[0],None,[32],[0,256]).ravel()/g.size
    hist_delta=float(np.abs(hist(a)-hist(b)).sum()/2)
    pixel_delta=float(np.abs(a.astype(np.float32)-b).mean()/255)
    cut=hist_delta>.40 and pixel_delta>.22
    flat=float(b.std())<2.
    if flat:return dict(state='insufficient_visual_evidence',observations=[],recovery=None,cut_candidate=cut)
    obs=[] if cut else flow(a,b,points,prediction)
    required=max(1,math.ceil(len(points)*2/3))
    if sum(o is not None for o in obs)>=required:return dict(state='local_candidate',observations=obs,recovery=None,cut_candidate=False)
    result=projective(gray(anchor),b,polygon)
    return dict(state='recovery_candidate' if result['state']=='planar_candidate' else 'unresolved',observations=obs,recovery=result,cut_candidate=cut)
