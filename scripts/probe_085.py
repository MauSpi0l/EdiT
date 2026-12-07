"""Independent NumPy reference for motion graphics geometry, temporal sampling and tile parity.
Does not execute Rust. Use --demo PATH to encode a short illustrative video with FFmpeg.
"""
import argparse,json,math,pathlib,subprocess,time
import numpy as np
ROOT=pathlib.Path(__file__).resolve().parents[1]
S=json.loads((ROOT/'examples/motion-style.json').read_text())['motion']
def ease(t,c):
    if t<=0 or t>=1:return min(1,max(0,t))
    def f(u,a,b):return 3*(1-u)**2*u*a+3*(1-u)*u*u*b+u**3
    lo,hi=0.,1.
    for _ in range(24):
        m=(lo+hi)/2
        if f(m,c[0],c[2])<t:lo=m
        else:hi=m
    return f((lo+hi)/2,c[1],c[3])
def at(v,t):
    if not isinstance(v,list):return v
    if t<=v[0]['frame']:return v[0]['value']
    for a,b in zip(v,v[1:]):
        if t<b['frame']:
            f=ease((t-a['frame'])/(b['frame']-a['frame']),a.get('bezier',[0,0,1,1]));return a['value']+(b['value']-a['value'])*f
    return v[-1]['value']
def render(frame,w,h,x0=0,y0=0,rw=None,rh=None,background=False):
    rw=w if rw is None else rw;rh=h if rh is None else rh
    y,x=np.mgrid[y0:y0+rh,x0:x0+rw]
    bg=np.zeros((rh,rw,3),np.float64)
    if background:
        bg[:]=np.stack([.015+.06*y/h,.021+.08*x/w,.045+.08*(1-y/h)],axis=-1)
    out=np.zeros_like(bg);n=S['temporal_samples'] if S['shutter'] else 1
    for i in range(n):
        t=max(0,frame+((i+.5)/n-.5)*S['shutter'])
        for dx,dy in [(0.25,0.25),(.75,.25),(.25,.75),(.75,.75)]:
            xx=(x+dx-w*.5)/h;yy=(y+dy-h*.5)/h;dst=bg.copy()
            for l in S['layers']:
                if not l['start']<=t<l['end']:continue
                u=t-l['start'];a=at(l['opacity'],u);x1=xx-at(l['x'],u);y1=yy-at(l['y'],u);ang=math.radians(at(l['rotation'],u));c=math.cos(ang);s=math.sin(ang);qx=(c*x1+s*y1)/at(l['width'],u);qy=(-s*x1+c*y1)/at(l['height'],u)
                shape=l['shape'];kind=shape['kind']
                if kind=='rounded_rect':
                    r=shape['radius'];vx=np.abs(qx)-.5+r;vy=np.abs(qy)-.5+r;inside=np.hypot(np.maximum(vx,0),np.maximum(vy,0))+np.minimum(np.maximum(vx,vy),0)-r<=0
                elif kind=='ellipse':inside=np.hypot(qx,qy)<=.5
                elif kind=='polygon':
                    inside=np.zeros_like(qx,dtype=bool);pts=shape['points']
                    for a1,b1 in zip(pts,pts[1:]+pts[:1]):
                        if b1[1]!=a1[1]:inside^=((a1[1]>qy)!=(b1[1]>qy))&(qx<(b1[0]-a1[0])*(qy-a1[1])/(b1[1]-a1[1])+a1[0])
                else:raise ValueError(kind)
                paint=l['paint'];alpha=(inside*a)[...,None]
                if paint['kind']=='solid':color=np.array(paint['rgb'])
                else:
                    theta=math.radians(paint['angle']);mix=np.clip(.5+qx*math.cos(theta)+qy*math.sin(theta),0,1)[...,None];f=np.array(paint['from']);color=f+mix*(np.array(paint['to'])-f)
                dst=color*alpha+dst*(1-alpha)
            out+=(dst-bg)/(n*4)
    return bg+out
if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--demo',type=pathlib.Path);parser.add_argument('--report',type=pathlib.Path,default=ROOT/'docs/probe-085.json');args=parser.parse_args();start=time.perf_counter()
    err=max(abs(ease(i/1000,[0,0,1,1])-i/1000) for i in range(1001));assert err<1e-6
    w,h=97,69;cases=[]
    for frame in [0,8,18,35,60,74,75]:
        full=render(frame,w,h,background=True)
        for tile in [16,32,64,128]:
            tiled=np.empty_like(full)
            for y in range(0,h,tile):
                for x in range(0,w,tile):
                    ww,hh=min(tile,w-x),min(tile,h-y);tiled[y:y+hh,x:x+ww]=render(frame,w,h,x,y,ww,hh,True)
            error=float(np.max(np.abs(tiled-full)));assert error==0;cases.append({'frame':frame,'tile':tile,'max_abs_error':error})
    base=render(100,w,h);assert np.count_nonzero(base)==0
    changed=int(np.count_nonzero(np.any(render(35,w,h)!=0,axis=-1)));assert changed>0
    report={'implementation':'independent NumPy reference, not Rust','bezier_cases':1001,'max_bezier_linear_error':err,'tile_cases':len(cases),'max_tile_error':max(v['max_abs_error'] for v in cases),'active_pixels_frame35':changed,'inactive_nonzero_pixels':0,'cases':cases,'elapsed_seconds':time.perf_counter()-start}
    if args.demo:
        proc=subprocess.Popen(['ffmpeg','-v','error','-n','-f','rawvideo','-pix_fmt','rgb24','-s','320x180','-r','30','-i','-','-an','-c:v','libx264','-pix_fmt','yuv420p','-movflags','+faststart',str(args.demo)],stdin=subprocess.PIPE)
        try:
            for frame in range(75):
                rgb=render(frame,320,180,background=True);enc=np.where(rgb<=.0031308,12.92*rgb,1.055*np.maximum(rgb,0)**(1/2.4)-.055);proc.stdin.write(np.rint(np.clip(enc,0,1)*255).astype(np.uint8).tobytes())
            proc.stdin.close()
        finally:
            if proc.wait()!=0:raise RuntimeError('demo encode failed')
        report['demo_frames']=75
    args.report.write_text(json.dumps(report,indent=2)+'\n');print(json.dumps({k:v for k,v in report.items() if k!='cases'},indent=2))
