"""Optional YOLOX official 416 raw head, CPU OpenCV DNN. No torch/ORT dependency.
Reference: Megvii YOLOX 0.1.1rc0 ONNX demo (Apache-2.0). Independent decode.
"""
import hashlib,time
from pathlib import Path
import cv2 as cv
import numpy as np
from small_regions import iou
SIDE=416
def sha(p):
    with Path(p).open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def preprocess(rgb):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.ndim!=3 or rgb.shape[2]!=3 or not 3<=min(w,h) or max(w,h)>768:raise ValueError('raster budget')
    r=min(SIDE/w,SIDE/h);nw,nh=max(1,int(w*r)),max(1,int(h*r))
    image=np.full((SIDE,SIDE,3),114,np.uint8)
    image[:nh,:nw]=cv.resize(rgb[:,:,::-1],(nw,nh),interpolation=cv.INTER_LINEAR)
    return np.ascontiguousarray(image.transpose(2,0,1)[None],dtype=np.float32),r
def decode(raw,w,h,ratio,threshold=.25):
    out=np.asarray(raw)
    if out.shape!=(1,3549,85) or not np.isfinite(out).all():raise ValueError('unexpected YOLOX raw head')
    p=out[0].astype(np.float64,copy=True)
    if (p[:,4:]<0).any() or (p[:,4:]>1.00001).any():raise ValueError('probability head')
    start=0
    for stride in (8,16,32):
        n=SIDE//stride;yy,xx=np.mgrid[:n,:n];a=p[start:start+n*n]
        a[:,:2]=(a[:,:2]+np.stack([xx.ravel(),yy.ravel()],axis=1))*stride
        a[:,2:4]=np.exp(np.clip(a[:,2:4],-20,12))*stride
        start+=n*n
    cls=p[:,5:].argmax(axis=1);scores=p[:,4]*p[np.arange(len(p)),5+cls]
    order=np.argsort(-scores,kind='stable');result=[]
    for i in order[:512]:
        if scores[i]<threshold:break
        x,y,bw,bh=p[i,:4]/ratio
        a,b,c,d=np.clip([x-bw/2,y-bh/2,x+bw/2,y+bh/2],[0,0,0,0],[w,h,w,h])
        if c-a<1 or d-b<1:continue
        box=[float(a/w),float(b/h),float((c-a)/w),float((d-b)/h)]
        if any(q['class_id']==int(cls[i]) and iou(q['bbox'],box)>=.45 for q in result):continue
        result.append(dict(bbox=box,class_id=int(cls[i]),confidence=float(scores[i])))
        if len(result)==24:break
    return result
class Detector:
    def __init__(self,path,expected,variant):
        self.path=Path(path)
        if variant not in ('nano','tiny') or self.path.stat().st_size>32*1024*1024 or sha(self.path)!=expected:raise ValueError('model identity or budget')
        self.variant=variant;self.digest=expected
        cv.setNumThreads(1)
        # Read verified bytes once, not a mutable path during inference.
        data=self.path.read_bytes()
        if hashlib.sha256(data).hexdigest()!=expected:raise ValueError('model changed')
        self.net=cv.dnn.readNetFromONNX(np.frombuffer(data,np.uint8))
        self.net.setPreferableBackend(cv.dnn.DNN_BACKEND_OPENCV);self.net.setPreferableTarget(cv.dnn.DNN_TARGET_CPU)
    def detect(self,rgb,pixel_sha=None,threshold=.25):
        if not .10<=threshold<=1.:raise ValueError('detection threshold')
        t=time.perf_counter();x,r=preprocess(rgb)
        h,w=rgb.shape[:2];digest=hashlib.sha256(rgb.tobytes()).hexdigest()
        if pixel_sha is not None and digest!=pixel_sha:raise ValueError('pixel identity mismatch')
        self.net.setInput(x);p=self.net.forward();d=decode(p,w,h,r,threshold)
        return dict(provider='yolox_'+self.variant,model_sha256=self.digest,pixel_sha256=digest,grid=[w,h],regions=d,ms=(time.perf_counter()-t)*1000)
