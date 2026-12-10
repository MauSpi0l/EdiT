"""R7 change evidence only: phase correlation in a periodic window.
Never authorizes mask reuse. RGB identity is the only exact reuse criterion.
Assumes sRGB transfer for this experimental descriptor, not HDR."""
import numpy as np
def luminance(rgb):
    x=rgb.astype(np.float64)/255
    x=np.where(x<=.04045,x/12.92,((x+.055)/1.055)**2.4)
    return np.log1p(255*(x@[.2126,.7152,.0722]))
def phase(a,b):
    if a.shape!=b.shape or a.dtype!=np.uint8 or b.dtype!=np.uint8 or a.ndim!=3 or a.shape[2]!=3 or not 16<=min(a.shape[:2])<=max(a.shape[:2])<=192:raise ValueError('raster')
    if np.array_equal(a,b):return dict(state='exact_rgb',shift_px=[0,0],psr=None,residual=None,mask_reuse_authorized=False)
    x,y=luminance(a),luminance(b);h,w=x.shape
    x-=x.mean();y-=y.mean()
    if min(x.std(),y.std())<1e-6:return dict(state='insufficient_texture',shift_px=None,psr=None,residual=None,mask_reuse_authorized=False)
    f=np.fft.rfft2(x);g=np.fft.rfft2(y);z=g*np.conj(f);mag=np.abs(z)
    r=np.fft.irfft2(np.divide(z,mag,out=np.zeros_like(z),where=mag>1e-9),s=x.shape)
    iy,ix=np.unravel_index(r.argmax(),r.shape)
    yy,xx=np.indices(r.shape);dx=np.minimum((xx-ix)%w,(ix-xx)%w);dy=np.minimum((yy-iy)%h,(iy-yy)%h)
    side=r[(dx>2)|(dy>2)];psr=float((r[iy,ix]-side.mean())/max(side.std(),1e-9))
    sx=int(ix if ix<=w//2 else ix-w);sy=int(iy if iy<=h//2 else iy-h)
    # Compare only common, non-wrapped support. A strong global peak does
    # not exclude a local change, occlusion, or a newly visible border.
    x0=max(0,-sx);x1=min(w,w-sx);y0=max(0,-sy);y1=min(h,h-sy)
    u=x[y0:y1,x0:x1];v=y[y0+sy:y1+sy,x0+sx:x1+sx]
    residual=float(np.mean(np.abs(u-v)))
    return dict(state='translation_candidate' if psr>=8 and abs(sx)<=w/4 and abs(sy)<=h/4 else 'unresolved',shift_px=[sx,sy],psr=psr,residual=residual,overlap_fraction=u.size/(h*w),mask_reuse_authorized=False)
