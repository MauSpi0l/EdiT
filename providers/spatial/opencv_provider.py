"""Explicit opt-in evidence provider. No journal write, no model downloads.
Use P6 PPM native proofs or source frames. Coordinates refer to the input raster."""
import argparse
import hashlib
import json
import math
import time
from pathlib import Path
import cv2 as cv
import numpy as np
from features import classify, evaluate_pair
from regions import primary, guided_mask
from small_regions import small_regions

cv.setNumThreads(1)
cv.setRNGSeed(7)

def read_ppm(path):
    if path.stat().st_size > 196800: raise ValueError("PPM budget")
    raw=path.read_bytes()
    magic,wh,maximum,body=raw.split(b"\n",3)
    w,h=map(int,wh.split())
    if magic!=b"P6" or maximum!=b"255" or not(3<=w<=192 and 3<=h<=192) or len(body)!=3*w*h:
        raise ValueError("Require bounded native P6 proof")
    rgb=np.frombuffer(body,np.uint8).reshape(h,w,3)
    return rgb,hashlib.sha256(raw).hexdigest()

def track(a,b,points):
    if a.shape!=b.shape or a.ndim!=2 or not 1<=len(points)<=8: raise ValueError("Tracking input geometry")
    h,w=a.shape
    p=np.asarray(points,np.float32).reshape(-1,1,2)
    if not np.isfinite(p).all() or (p<0).any() or (p[:,:,0]>=w).any() or (p[:,:,1]>=h).any(): raise ValueError("Point outside raster")
    kw=dict(winSize=(21,21),maxLevel=3,criteria=(cv.TERM_CRITERIA_EPS|cv.TERM_CRITERIA_COUNT,30,.01))
    q,s,e=cv.calcOpticalFlowPyrLK(a,b,p,None,**kw)
    if q is None or s is None or e is None: raise ValueError("No forward evidence")
    valid=(s.ravel()!=0)&np.isfinite(q[:,0]).all(axis=1)&np.isfinite(e.ravel())
    safe=q.copy()
    safe[~valid]=p[~valid]
    back,t,_=cv.calcOpticalFlowPyrLK(b,a,safe,None,**kw)
    if back is None or t is None: raise ValueError("No backward evidence")
    fb=np.linalg.norm(back[:,0]-p[:,0],axis=1)
    valid=valid&(t.ravel()!=0)&np.isfinite(fb)&(fb<=1.5)&(e.ravel()<=25)&(q[:,0,0]>=0)&(q[:,0,0]<w)&(q[:,0,1]>=0)&(q[:,0,1]<h)
    return [{"index":i,"point_px":q[i,0].astype(float).tolist() if ok else None,"fb_error_px":float(fb[i]) if math.isfinite(float(fb[i])) else None,"photometric_error":float(e[i,0]) if bool(s[i,0]) and math.isfinite(float(e[i,0])) else None,"observed":bool(ok)} for i,ok in enumerate(valid)]

def contours(rgb):
    h,w=rgb.shape[:2]
    gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY)
    edge=cv.Canny(gray,50,120)
    cs,_=cv.findContours(edge,cv.RETR_EXTERNAL,cv.CHAIN_APPROX_SIMPLE)
    out=[]
    for c in sorted(cs,key=cv.contourArea,reverse=True)[:32]:
        a=cv.contourArea(c);p=cv.arcLength(c,True)
        if a<12 or p<=0: continue
        x,y,bw,bh=cv.boundingRect(c)
        poly=cv.approxPolyDP(c,.025*p,True)
        out.append({"bbox":[x/w,y/h,bw/w,bh/h],"area_fraction":a/(w*h),"circularity":min(1.,4*math.pi*a/(p*p)),"vertices":len(poly),"touches_frame":x==0 or y==0 or x+bw>=w or y+bh>=h})
    return {"contours":out[:8],"scope":"edge contour proposals; not semantic objects or confirmed silhouettes"}

def self_test():
    rng=np.random.default_rng(7)
    a=np.zeros((160,192),np.uint8)+25
    for y,x in [(40,40),(40,90),(40,140),(100,40),(100,90),(100,140)]:
        a[y-10:y+11,x-10:x+11]=rng.integers(45,250,(21,21),dtype=np.uint8)
    points=[[40,40],[90,40],[140,40],[40,100],[90,100],[140,100]]
    b=cv.warpAffine(a,np.float32([[1,0,13],[0,1,7]]),(192,160),borderValue=25)
    b[36:59,39:70]=25
    start=time.perf_counter()
    obs=track(a,b,points)
    ms=(time.perf_counter()-start)*1000
    errors=[float(np.linalg.norm(np.array(row["point_px"])-np.array(points[i])-[13,7])) for i,row in enumerate(obs) if row["observed"]]
    assert not obs[0]["observed"] and len(errors)>=5 and max(errors)<1
    im=np.zeros((96,128,3),np.uint8)+20
    cv.rectangle(im,(20,20),(55,65),(230,230,230),-1)
    cv.circle(im,(93,45),13,(230,230,230),-1)
    shapes=contours(im)["contours"]
    assert len(shapes)>=2
    return {"opencv":cv.__version__,"numpy":np.__version__,"points":6,"accepted":len(errors),"occluded_rejected":True,"mean_error_px":float(np.mean(errors)),"max_error_px":max(errors),"elapsed_ms":ms,"contours":shapes,"scope":"synthetic fixture only"}

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("mode",choices=["self-test","composition","track","atlas","recover","dominant","guided-mask","small"])
    p.add_argument("--anchor",type=Path);p.add_argument("--a",type=Path);p.add_argument("--b",type=Path);p.add_argument("--points",type=Path);p.add_argument("--output",type=Path)
    args=p.parse_args()
    if args.mode=="self-test": result=self_test()
    else:
        a,ha=read_ppm(args.a)
        result={"schema":1,"provider":"opencv","opencv":cv.__version__,"input_a_sha256":ha,"grid":[a.shape[1],a.shape[0]],"coordinates":"input raster, not inferred source mapping","applied":False}
        if args.mode=="composition": result.update(contours(a))
        elif args.mode=="atlas": result.update(classify(a))
        elif args.mode=="dominant": result.update(primary(a));result["small_candidates"]=small_regions(a) if min(a.shape[:2])>=16 else []
        elif args.mode=="small": result.update(small_candidates=small_regions(a))
        elif args.mode=="guided-mask":
            if args.points.stat().st_size>4096: raise ValueError("Seed budget")
            seeds=json.loads(args.points.read_text(encoding="utf-8"))
            result.update(guided_mask(a,seeds["positive"],seeds["negative"]))
        elif args.mode=="recover":
            b,hb=read_ppm(args.b);anchor,hc=read_ppm(args.anchor)
            if args.points.stat().st_size>8192: raise ValueError("Recovery configuration budget")
            config=json.loads(args.points.read_text(encoding="utf-8"))
            result.update(input_b_sha256=hb,anchor_sha256=hc,**evaluate_pair(a,b,anchor,config["polygon"],config["points"],config.get("prediction")))
        else:
            b,hb=read_ppm(args.b)
            if args.points.stat().st_size>4096: raise ValueError("Point file budget")
            points=json.loads(args.points.read_text(encoding="utf-8"))
            result.update(input_b_sha256=hb,observations=track(cv.cvtColor(a,cv.COLOR_RGB2GRAY),cv.cvtColor(b,cv.COLOR_RGB2GRAY),points))
    report=json.dumps(result,indent=2,allow_nan=False)
    if args.output:
        with args.output.open("x",encoding="utf-8") as f: f.write(report)
    print(report)
