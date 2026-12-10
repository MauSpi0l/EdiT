"""R16 independent grayscale guided filter using two box-filter stages.
Tiles have a 2r halo (two radius-r dependency stages). Replicate true image
borders only; tile cores never touch artificial patch borders.
"""
import cv2 as cv
import numpy as np

def validate(guide,seed,r,eps):
    if guide.ndim!=2 or guide.shape!=seed.shape or guide.dtype!=np.float32 or seed.dtype!=np.float32:raise ValueError('float32 guide and seed required')
    if not 1<=r<=16 or not 0<eps<=1 or min(guide.shape)<3 or max(guide.shape)>768:raise ValueError('filter budget')
    if not np.isfinite(guide).all() or not np.isfinite(seed).all() or min(guide.min(),seed.min())<0 or max(guide.max(),seed.max())>1:raise ValueError('range')

def _kernel(i,p,r,eps):
    k=(2*r+1,2*r+1)
    def mean(x):return cv.boxFilter(x,cv.CV_32F,k,normalize=True,borderType=cv.BORDER_REPLICATE)
    mi,mp=mean(i),mean(p)
    var=np.maximum(mean(i*i)-mi*mi,0.)
    cov=mean(i*p)-mi*mp
    a=cov/(var+eps);b=mp-a*mi
    return np.clip(mean(a)*i+mean(b),0.,1.)

def guided(guide,seed,r=3,eps=.001,tile=64,budget=1024*1024):
    validate(guide,seed,r,eps)
    if not 16<=tile<=256 or budget<4096:raise ValueError('tile budget')
    h,w=guide.shape;halo=2*r
    # Conservative model of kernel-owned float32 planes (not process RSS or
    # measured traffic). Inputs and output retained independently.
    planes=16
    global_scratch=h*w*4*planes
    if global_scratch<=budget:
        return _kernel(guide,seed,r,eps),dict(mode='global',halo=halo,tiles=1,scratch_upper_estimate=global_scratch,processed_pixels=h*w)
    while tile>=16 and min(h,tile+2*halo)*min(w,tile+2*halo)*4*planes>budget:
        tile//=2
    if tile<16:raise ValueError('tile scratch budget cannot be satisfied')
    out=np.empty_like(seed);count=work=peak=0
    for y in range(0,h,tile):
        for x in range(0,w,tile):
            yy=min(h,y+tile);xx=min(w,x+tile)
            y0=max(0,y-halo);x0=max(0,x-halo);y1=min(h,yy+halo);x1=min(w,xx+halo)
            patch=_kernel(guide[y0:y1,x0:x1],seed[y0:y1,x0:x1],r,eps)
            out[y:yy,x:xx]=patch[y-y0:yy-y0,x-x0:xx-x0]
            count+=1;work+=patch.size;peak=max(peak,patch.size*4*planes)
    return out,dict(mode='tiled',halo=halo,tiles=count,scratch_upper_estimate=peak,processed_pixels=work)

def refine_region(rgb,component,box,budget=1024*1024):
    """Conservative mask proposal; acceptance is structural, not correctness."""
    from small_regions import iou
    from fusion import valid_box
    h,w=rgb.shape[:2]
    if not valid_box(box) or component.shape!=(h,w) or not np.isin(component,[0,1]).all():raise ValueError('mask input')
    gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY).astype(np.float32)/255
    p=component.astype(np.float32)
    q,stats=guided(gray,p,budget=budget)
    m=np.uint8(q>=.5)
    a=int(m.sum());old=int(component.sum())
    if not 0<a<h*w or not old:return dict(state='needs_sam',reason='empty_or_full',stats=stats)
    x,y,bw,bh=cv.boundingRect(m);b=[x/w,y/h,bw/w,bh/h]
    agreement=float(np.count_nonzero(m&component)/max(1,np.count_nonzero(m|component)))
    band=float(np.count_nonzero((q>=.4)&(q<=.6))/max(1,a))
    if iou(b,box)<.5 or agreement<.75 or not .7<=a/old<=1.3 or band>.25:
        return dict(state='needs_sam',reason='structural_disagreement',stats=stats,agreement=agreement)
    return dict(state='preview_candidate',mask=m,bbox=b,agreement=agreement,uncertainty_band=band,stats=stats)
