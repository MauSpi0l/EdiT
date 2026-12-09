"""R16 full-frame MSER, bounded component descriptors and actual support masks.
No per-tile MSER: connected regions may cross tile boundaries.
"""
import cv2 as cv
import numpy as np
from small_regions import iou

def mser_regions(rgb,limit=8):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(w,h) or max(w,h)>192 or not 1<=limit<=16:raise ValueError('MSER budget')
    gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY)
    if int(gray.max())-int(gray.min())<8:return []
    detector=cv.MSER_create(5,max(6,int(.001*w*h)),int(.75*w*h),.25,.2)
    points,boxes=detector.detectRegions(gray)
    candidates=[]
    for pts,(x,y,bw,bh) in zip(points,boxes):
        if min(bw,bh)<3 or not 0<=x<x+bw<=w or not 0<=y<y+bh<=h:continue
        if bw*bh>.90*w*h:continue
        pts=np.asarray(pts).reshape(-1,2)
        if len(pts)<6:continue
        fill=len(pts)/(bw*bh)
        if fill<.12:continue
        # Compare actual support to nearby pixels, not just the box.
        x0=max(0,x-3);x1=min(w,x+bw+3);y0=max(0,y-3);y1=min(h,y+bh+3)
        region=np.zeros((y1-y0,x1-x0),np.uint8);region[pts[:,1]-y0,pts[:,0]-x0]=1
        ring=cv.dilate(region,np.ones((5,5),np.uint8))>0;ring &= region==0
        if not ring.any():continue
        patch=gray[y0:y1,x0:x1].astype(np.float32)
        contrast=abs(float(patch[region>0].mean()-patch[ring].mean()))/255
        if contrast<.025:continue
        score=contrast*(.5+.5*min(1.,fill))
        candidates.append((score,[x/w,y/h,bw/w,bh/h],pts))
    candidates.sort(key=lambda z:-z[0]);out=[]
    for score,b,pts in candidates:
        if any(iou(b,p['bbox'])>=.70 for p in out):continue
        mask=np.zeros((h,w),np.uint8);mask[pts[:,1],pts[:,0]]=1
        out.append(dict(bbox=b,score=score,source='mser',mask=mask))
        if len(out)==limit:break
    return out

def proposals(regions):
    return [{k:v for k,v in p.items() if k!='mask'} for p in regions]
