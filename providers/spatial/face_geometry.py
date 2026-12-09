"""Optional local facial geometry provider, not face recognition.
A caller-supplied, SHA-pinned YuNet 2023mar ONNX model uses existing OpenCV DNN.
No names, identity embeddings, model download, or automatic journal mutation.
"""
import argparse,hashlib,json,math
from pathlib import Path
import cv2 as cv
import numpy as np
def sha(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def normalize(rows,w,h):
    out=[]
    if rows is None:return out
    for r in rows:
        if len(r)!=15 or not np.isfinite(r).all():continue
        x,y,bw,bh=map(float,r[:4]);score=float(r[14])
        if min(bw,bh)<=0 or not 0<=score<=1:continue
        if x<0 or y<0 or x+bw>w or y+bh>h:continue
        points=np.asarray(r[4:14],dtype=float).reshape(5,2)
        if (points<0).any() or (points[:,0]>=w).any() or (points[:,1]>=h).any():continue
        out.append(dict(bbox=[x/w,y/h,bw/w,bh/h],landmarks_xy=(points/[w,h]).tolist(),landmark_order=['right_eye','left_eye','nose_tip','right_mouth_corner','left_mouth_corner'],score=score))
    return sorted(out,key=lambda q:-q['score'])[:8]
def run(image,model,expected):
    if model.stat().st_size>4*1024*1024 or sha(model)!=expected:raise ValueError('model identity or budget')
    if image.stat().st_size>12*1024*1024:raise ValueError('image budget')
    raw=image.read_bytes()
    # PPM only: geometry checked before decoding to bound memory.
    parts=raw.split(b'\n',3)
    if len(parts)!=4 or parts[0]!=b'P6' or parts[2]!=b'255':raise ValueError('expected canonical P6')
    w,h=map(int,parts[1].split())
    if not 16<=min(w,h) or max(w,h)>768 or len(parts[3])!=w*h*3:raise ValueError('raster geometry')
    rgb=np.frombuffer(parts[3],np.uint8).reshape(h,w,3)
    detector=cv.FaceDetectorYN.create(str(model),'',(w,h),.85,.3,256)
    _,rows=detector.detect(cv.cvtColor(rgb,cv.COLOR_RGB2BGR))
    if sha(model)!=expected:raise ValueError('model changed')
    return dict(schema=1,provider='yunet_face_geometry',input_sha256=hashlib.sha256(raw).hexdigest(),model_sha256=expected,grid=[w,h],regions=normalize(rows,w,h),scope='local face boxes and five landmarks, no persistent identity or facial outline claim')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('image',type=Path);p.add_argument('model',type=Path);p.add_argument('model_sha256');p.add_argument('output',type=Path);a=p.parse_args()
    r=run(a.image,a.model,a.model_sha256)
    with a.output.open('x',encoding='utf-8') as f:json.dump(r,f,indent=2,allow_nan=False)
