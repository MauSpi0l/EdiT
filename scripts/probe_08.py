"""Independent equation and FFmpeg range probe (not Rust execution). Python + NumPy + Pillow for optional chart."""
from pathlib import Path
import json, math, subprocess, tempfile, random
import numpy as np
ROOT=Path(__file__).resolve().parent.parent
CAT=json.loads((ROOT/'looks/catalog.json').read_text())[:12] # historical 0.8.0 subset
W=np.array([.2126,.7152,.0722])
def luma(x):return x@W
def smooth(a,b,x):
 t=np.clip((x-a)/(b-a),0,1);return t*t*(3-2*t)
def hue(x):
 hi=x.max(axis=-1);lo=x.min(axis=-1);d=hi-lo;den=np.maximum(d,1e-6)
 h=np.where(hi==x[...,0],(x[...,1]-x[...,2])/den,np.where(hi==x[...,1],2+(x[...,2]-x[...,0])/den,4+(x[...,0]-x[...,1])/den));return (h*60)%360,d
def gamut(x):
 y=luma(x);neutral=np.clip(y,0,1);d=x-y[...,None];den=np.where(d==0,1,d);a=np.where(d>0,(1-neutral[...,None])/den,np.where(d<0,-neutral[...,None]/den,1));s=np.minimum(a.min(axis=-1),1);return np.clip(neutral[...,None]+d*s[...,None],0,1)
def apply(x,L):
 o=luma(x).clip(0);z=x*2**L.get('exposure_ev',0);y=luma(z).clip(0);v=y.clip(0,1);k=L.get('contrast',1);a=v**k;b=(1-v)**k;ratio=.18**k*.82/(.82**k*.18);t=a/(a+ratio*b)+np.maximum(y-1,0);d=np.maximum(t-.65,0);t=t+L.get('shoulder',0)*np.where(d>0,.65+d/(1+d/.35)-t,0);lift=L.get('black_lift',0);t=lift+(1-lift)*t;z=np.where((y>1e-7)[...,None],z*(t/np.maximum(y,1e-7))[...,None],t[...,None]);h,c=hue(x);warm=(1-smooth(18,50,abs((h-35+180)%360-180)))*smooth(.015,.12,c)*L.get('warm_protection',0);sat=np.maximum(0,L.get('saturation',1)+L.get('vibrance',0)*(1-c.clip(0,1)));sat=1+(sat-1)*(1-warm);sh=1-smooth(.04,.45,o);hi=smooth(.35,.9,o);mid=np.maximum(0,1-sh-hi);tint=(np.array(L.get('shadow_tint',[0]*3))*sh[...,None]+np.array(L.get('mid_tint',[0]*3))*mid[...,None]+np.array(L.get('highlight_tint',[0]*3))*hi[...,None])*(1-warm[...,None]);yz=luma(z);z=yz[...,None]+(z-yz[...,None])*sat[...,None]+tint-luma(tint)[...,None];return gamut(z)
def pack(raw):
 out=bytearray();i=0
 while i<len(raw):
  n=1
  while n<128 and i+n<len(raw) and raw[i+n]==raw[i]:n+=1
  if n>=3:out.extend((128|n-1,raw[i]));i+=n
  else:
   start=i;i+=n
   while i<len(raw) and i-start<128:
    if i+2<len(raw) and raw[i]==raw[i+1]==raw[i+2]:break
    i+=1
   out.append(i-start-1);out.extend(raw[start:i])
  if len(out)>=len(raw):return False,raw
 return True,bytes(out)
def unpack(packed):
 comp,v=packed
 if not comp:return v
 o=bytearray();i=0
 while i<len(v):
  tag=v[i];i+=1;n=(tag&127)+1
  if tag&128:o.extend(bytes([v[i]])*n);i+=1
  else:o.extend(v[i:i+n]);i+=n
 return bytes(o)
def range_probe():
 # neutral gray: legal black/white and full black/white are converted to full RGB.
 result={}
 for r,levels in [('tv',(16,128,235)),('pc',(0,128,255))]:
  vals=[]
  for y in levels:
   raw=bytes([y]*4+[128]*4+[128]*4)
   cmd=['ffmpeg','-v','error','-f','rawvideo','-pixel_format','yuv444p','-video_size','2x2','-color_range',r,'-i','pipe:0','-frames:v','1','-vf','scale=2:2:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=rgba64le','-threads','1','-f','rawvideo','pipe:1']
   b=subprocess.check_output(cmd,input=raw);rgb=np.frombuffer(b,dtype='<u2').reshape(-1,4);vals.append([int(a) for a in rgb[0]])
  assert max(vals[0][:3])<300 and min(vals[-1][:3])>65000,(r,vals)
  result[r]=vals
 return result
rng=np.random.default_rng(42);x=rng.random((20000,3));neutral=apply(x,{});err=float(abs(neutral-x).max());assert err<1e-10
stats={}
for p in CAT:
 z=apply(x,p['layers'][0]['look']);assert np.isfinite(z).all() and z.min()>=0 and z.max()<=1
 stats[p['id']]={'mean_abs_linear_rgb_change':float(abs(z-x).mean()),'mean_luma':float(luma(z).mean())}
neutral_axis=np.linspace(0,1,4096);u=np.stack([neutral_axis]*3,axis=1);tonal=apply(u,{'contrast':1.25});assert np.diff(luma(tonal)).min()>=-1e-12
random.seed(42);cases=[bytes(4096),bytes([1,2,3,4])*1024,bytes(random.randrange(256) for _ in range(4096)),bytes(range(128)),bytes(range(128))+bytes(129)]
for n in range(1,300):cases.append(bytes(random.randrange(6) for _ in range(n)))
ratios=[]
for a in cases:
 b=pack(a);assert unpack(b)==a;assert len(b[1])<=len(a)
 if len(a)==4096:ratios.append({'input_bytes':len(a),'payload_bytes':len(b[1]),'compressed':b[0]})
# Actual FFmpeg probe, independent of Rust.
results={'scope':'independent Python equation reproduction and FFmpeg RGB range contract; not compiled Rust','random_colors_per_look':len(x),'looks':stats,'neutral_max_abs_error_f64':err,'monotonic_neutral_curve':True,'cache_roundtrip_cases':len(cases),'cache_examples':ratios,'ffmpeg_range':range_probe()}
(ROOT/'docs/probe-08.json').write_text(json.dumps(results,indent=2)+'\n')
print(json.dumps(results,indent=2))
