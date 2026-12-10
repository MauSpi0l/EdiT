"""Native tensor/decoder bridge; caller-owned contiguous buffers, no IPC.
ORT executes unchanged model. No implicit promotion of bilinear candidate."""
import ctypes as C
import hashlib,time
from pathlib import Path
import numpy as np
import cv2 as cv
from ort_detector import OrtDetector
from yolox_provider import preprocess,decode
U8=np.ctypeslib.ndpointer(dtype=np.uint8,flags=('C_CONTIGUOUS','ALIGNED'))
F32=np.ctypeslib.ndpointer(dtype=np.float32,flags=('C_CONTIGUOUS','ALIGNED'))
F64=np.ctypeslib.ndpointer(dtype=np.float64,flags=('C_CONTIGUOUS','ALIGNED'))
class NativeCore:
    def __init__(self,path):
        self.lib=C.CDLL(str(Path(path).resolve()))
        self.lib.edit_detector_abi.restype=C.c_uint32
        if self.lib.edit_detector_abi()!=2:raise ValueError('native ABI')
        self.lib.edit_prepare.argtypes=[U8,C.c_size_t,C.c_size_t,C.c_size_t,F32,C.c_size_t];self.lib.edit_prepare.restype=C.c_int32
        if hasattr(self.lib,'edit_prepare_staged'):
            self.lib.edit_prepare_staged.argtypes=self.lib.edit_prepare.argtypes;self.lib.edit_prepare_staged.restype=C.c_int32
        self.lib.edit_pack.argtypes=[U8,C.c_size_t,C.c_size_t,C.c_size_t,F32,C.c_size_t];self.lib.edit_pack.restype=C.c_int32
        self.lib.edit_decode.argtypes=[F32,C.c_size_t,C.c_size_t,C.c_size_t,C.c_double,C.c_double,F64,C.c_size_t];self.lib.edit_decode.restype=C.c_int32
        self.tensor=np.empty((1,3,416,416),np.float32);self.output=np.empty((24,6),np.float64)
    def prepare(self,rgb):
        if rgb.dtype!=np.uint8 or rgb.ndim!=3 or rgb.shape[2]!=3:raise ValueError('rgb')
        h,w=rgb.shape[:2];rgb=np.ascontiguousarray(rgb)
        if self.lib.edit_prepare(rgb,rgb.size,w,h,self.tensor,self.tensor.size)!=0:raise ValueError('native prepare')
        return self.tensor,min(416/w,416/h)
    def prepare_staged(self,rgb):
        if rgb.dtype!=np.uint8 or rgb.ndim!=3 or rgb.shape[2]!=3:raise ValueError('rgb')
        h,w=rgb.shape[:2];rgb=np.ascontiguousarray(rgb)
        if self.lib.edit_prepare_staged(rgb,rgb.size,w,h,self.tensor,self.tensor.size)!=0:raise ValueError('staged prepare')
        return self.tensor,min(416/w,416/h)
    def prepare_compatible(self,rgb):
        if rgb.dtype!=np.uint8 or rgb.ndim!=3 or rgb.shape[2]!=3:raise ValueError('rgb')
        h,w=rgb.shape[:2]
        if not 3<=min(w,h) or max(w,h)>768:raise ValueError('raster budget')
        r=min(416/w,416/h);nw,nh=max(1,int(w*r)),max(1,int(h*r))
        resized=np.ascontiguousarray(cv.resize(rgb[:,:,::-1],(nw,nh),interpolation=cv.INTER_LINEAR))
        if self.lib.edit_pack(resized,resized.size,nw,nh,self.tensor,self.tensor.size)!=0:raise ValueError('native pack')
        return self.tensor,r
    def decode(self,raw,w,h,r,threshold):
        if raw.dtype!=np.float32 or raw.shape!=(1,3549,85):raise ValueError('head contract')
        raw=np.ascontiguousarray(raw);n=self.lib.edit_decode(raw,raw.size,w,h,r,threshold,self.output,self.output.size)
        if not 0<=n<=24:raise ValueError('native decode')
        return [dict(bbox=v[:4].tolist(),class_id=int(v[4]),confidence=float(v[5])) for v in self.output[:n]]
class NativeOrtDetector(OrtDetector):
    def __init__(self,path,expected,library,threads=2,preparation='reference'):
        super().__init__(path,expected,'nano',threads)
        self.core=NativeCore(library)
        self.prepare_input={'reference':preprocess,'compatible':self.core.prepare_compatible,'native':self.core.prepare,'staged':self.core.prepare_staged}[preparation]
    def detect(self,rgb,pixel_sha=None,threshold=.25):
        start=time.perf_counter();h,w=rgb.shape[:2]
        digest=hashlib.sha256(rgb.tobytes()).hexdigest()
        if pixel_sha is not None and digest!=pixel_sha:raise ValueError('pixel identity')
        t=time.perf_counter();x,r=self.prepare_input(rgb);prep=(time.perf_counter()-t)*1000
        t=time.perf_counter();y=self.session.run([self.output],{self.name:x})[0];infer=(time.perf_counter()-t)*1000
        t=time.perf_counter();d=self.core.decode(y,w,h,r,threshold);post=(time.perf_counter()-t)*1000
        return dict(provider='yolox_nano',backend='ort_native_core',model_sha256=self.digest,pixel_sha256=digest,grid=[w,h],regions=d,ms=(time.perf_counter()-start)*1000,stages=dict(prepare_ms=prep,inference_ms=infer,decode_ms=post))
