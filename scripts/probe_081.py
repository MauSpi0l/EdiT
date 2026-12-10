"""Independent numerical and FFmpeg data probe. Does NOT execute Rust or GPU."""
import json, subprocess, time, random
from pathlib import Path
import numpy as np
ROOT=Path(__file__).resolve().parent.parent
# Reuse the historical independent equations without executing the old test harness.
exec((ROOT/'scripts/probe_08.py').read_text().split('rng=np.random.default_rng(42)')[0])
M1=np.array([[.41222147,.53633255,.051445995],[.2119035,.6806995,.10739696],[.08830246,.28171885,.6299787]])
M2=np.array([[.21045426,.7936178,-.004072047],[1.9779985,-2.4285922,.4505937],[.025904037,.78277177,-.80867577]])
IM2=np.array([[1,.39633778,.21580376],[1,-.105561346,-.06385417],[1,-.08948418,-1.2914855]])
IM1=np.array([[4.0767417,-3.3077116,.23096994],[-1.268438,2.6097574,-.3413194],[-.0041960863,-.7034186,1.7076147]])
def lab(x):return np.cbrt(x@M1.T)@M2.T
def rgb(x):return ((x@IM2.T)**3)@IM1.T
def inside(x):return ((x>=-1e-6)&(x<=1+1e-6)).all(axis=-1)
def perc_gamut(x):
 x=x.copy();x[:,0]=x[:,0].clip(0,1);v=rgb(x);good=inside(v);lo=np.zeros(len(x));hi=np.ones(len(x))
 for _ in range(16):
  m=(lo+hi)/2;q=x.copy();q[:,1:]*=m[:,None];ok=inside(rgb(q));lo=np.where(ok,m,lo);hi=np.where(ok,hi,m)
 q=x.copy();q[:,1:]*=np.where(good,1,lo)[:,None];return rgb(q).clip(0,1)
def curve(p,x,d,periodic=False):
 if not p:return np.broadcast_to(d,x.shape)
 a,b=np.array(p).T
 if periodic:return np.interp(x,a,b,period=1)
 return np.interp(x,a,b)
def pro(x,p):
 if not p:return x
 y=luma(x).clip(0);ev=np.log2(y.clip(1e-6))-np.log2(.18);zone=np.interp((ev+4).clip(0,6),np.arange(7),p.get('zone_ev',[0]*7));z=x*2**zone[:,None];y=luma(z);m=curve(p.get('master'),y,y);z=np.where((y>1e-7)[:,None],z*(m/np.maximum(y,1e-7))[:,None],m[:,None]);z=z@np.array(p.get('matrix',np.eye(3))).T
 for i,k in enumerate(p.get('channels',[[],[],[]])):z[:,i]=curve(k,z[:,i],z[:,i])
 l,a,b=lab(z).T;c=np.hypot(a,b);h=np.arctan2(b,a);u=(h/(2*np.pi))%1;warm=np.abs((u-.12+.5)%1-.5);protect=1-p.get('preserve_warm',0)*(1-warm/.10).clip(0,1)*(c/.06).clip(0,1)
 nh=h+np.radians(curve(p.get('hue_vs_hue'),u,0,True))*protect
 nc=c*(1+(curve(p.get('hue_vs_chroma'),u,1,True)*curve(p.get('light_vs_chroma'),l,1)*curve(p.get('chroma_vs_chroma'),(c/.4).clip(0,1),1)-1)*protect)
 nl=l+(curve(p.get('hue_vs_light'),u,0,True)+curve(p.get('chroma_vs_light'),(c/.4).clip(0,1),0))*protect
 q=np.stack([nl,nc*np.cos(nh),nc*np.sin(nh)],1);return perc_gamut(q) if p.get('perceptual_gamut',True) else gamut(rgb(q))
def proxy_encode(raw):
 if len(raw)%8:return (False,raw)
 a=np.frombuffer(raw,dtype=np.uint8).reshape(-1,8);d=a.copy();d[1:]=a[1:]-a[:-1];ok,data=pack(d.T.copy().tobytes());return (ok,data) if ok else (False,raw)
def proxy_decode(pair,n):
 if not pair[0]:return pair[1]
 d=np.frombuffer(unpack(pair),dtype=np.uint8).reshape(8,-1).T;return np.cumsum(d,axis=0,dtype=np.uint64).astype(np.uint8).tobytes()
rng=np.random.default_rng(81);x=rng.random((10000,3));roundtrip=float(abs(rgb(lab(x))-x).max());assert roundtrip<1e-5
cat=json.loads((ROOT/'looks/catalog.json').read_text());templates=json.loads((ROOT/'looks/layers.json').read_text());assert len(cat)==36 and len(templates)==16
stats={}
for item in cat:
 z=x.copy()
 for layer in item['layers']:
  if layer.get('look'):z=apply(z,layer['look'])
  if layer.get('pro'):z=pro(z,layer['pro'])
 assert np.isfinite(z).all() and z.min()>=0 and z.max()<=1,item['id'];stats[item['id']]={'mean_delta_oklab':float(np.linalg.norm(lab(z)-lab(x),axis=-1).mean())}
# Template operator tests exercise the correction, not mask weighting.
for item in templates:
 z=x.copy()
 for layer in item['layers']:
  if layer.get('look'):z=apply(z,layer['look'])
  if layer.get('pro'):z=pro(z,layer['pro'])
 assert np.isfinite(z).all() and z.min()>=0 and z.max()<=1,item['id']
# Actual video frame bytes from FFmpeg; encode/decode independent codec reproduction.
proxies={}
for name,filt in [('flat','color=c=0x557799:s=320x180:r=30:d=1'),('moving','testsrc2=s=320x180:r=30:d=1'),('pattern','testsrc=s=320x180:r=30:d=1')]:
 raw=subprocess.check_output(['ffmpeg','-v','error','-f','lavfi','-i',filt,'-vf','scale=in_color_matrix=bt709:out_range=pc,format=rgba64le','-threads','1','-f','rawvideo','pipe:1']);size=320*180*8;frames=[raw[i:i+size]for i in range(0,len(raw),size)];t=time.perf_counter();packed=[proxy_encode(f)for f in frames];dt=time.perf_counter()-t
 assert len(frames)==30 and all(proxy_decode(q,size)==f for q,f in zip(packed,frames));stored=sum(len(q[1])for q in packed);proxies[name]={'frames':len(frames),'raw_bytes':len(raw),'stored_payload_bytes':stored,'saving_pct':100*(1-stored/len(raw)),'python_encode_s':dt}
random_cases=[rng.integers(0,256,size=n*8,dtype=np.uint8).tobytes() for n in range(1,257)]
for a in random_cases:assert proxy_decode(proxy_encode(a),len(a))==a
# Tile halo: independent chained neighborhood operations with global-coordinate vignette/grain.
def box(a,r):
 # direct float64 reference with clipped boundary
 out=np.empty_like(a)
 for y in range(a.shape[0]):
  for x in range(a.shape[1]):out[y,x]=a[max(0,y-r):min(a.shape[0],y+r+1),max(0,x-r):min(a.shape[1],x+r+1)].mean(axis=(0,1))
 return out
def pipeline(a,ox,oy,W,H):
 a=box(a,3); # blur
 p=np.pad(a,((1,1),(1,1),(0,0)),mode='edge');n=(p[:-2,1:-1]+p[2:,1:-1]+p[1:-1,:-2]+p[1:-1,2:])/4;a=(a+.5*(a-n)).clip(0,1)
 avg=box(a,4);y=luma(a);sur=luma(avg);detail=(y-sur)*.4;glow=np.maximum(sur-.4,0)*.2;a=gamut(a+detail[...,None]+glow[...,None]);yy,xx=np.indices(a.shape[:2]);v=1-.25*((2*(xx+ox+.5)/W-1)**2+(2*(yy+oy+.5)/H-1)**2);return a*v[...,None]
a=rng.random((99,135,3));full=pipeline(a,0,0,135,99);errs={}
for tile in [16,32,64,128]:
 out=np.zeros_like(a);halo=8
 for y in range(0,99,tile):
  for x0 in range(0,135,tile):
   w=min(tile,135-x0);h=min(tile,99-y);ox=max(0,x0-halo);oy=max(0,y-halo);q=pipeline(a[oy:min(99,y+h+halo),ox:min(135,x0+w+halo)],ox,oy,135,99);out[y:y+h,x0:x0+w]=q[y-oy:y-oy+h,x0-ox:x0-ox+w]
 err=float(abs(full-out).max());assert err<1e-10;errs[str(tile)]=err
result={'scope':'independent Python/NumPy equations and actual FFmpeg synthetic frames; no Rust or GPU execution','looks':len(cat),'layer_templates':len(templates),'colors_per_look':len(x),'looks_stats':stats,'oklab_roundtrip_max':roundtrip,'proxy':proxies,'random_proxy_roundtrips':len(random_cases),'tile_halo_max_abs_linear_error':errs}
(ROOT/'docs/probe-081.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps({k:v for k,v in result.items() if k!='looks_stats'},indent=2))
