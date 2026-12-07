"""Independent mathematical/provider tests; does NOT execute Rust."""
import json, math, random, pathlib, tempfile, subprocess
import numpy as np
root=pathlib.Path(__file__).resolve().parents[1]
def run(*args,cwd=None):
    return subprocess.check_output(args,stderr=subprocess.PIPE,cwd=cwd)
def pq(n):
    x=(max(0,min(10000,n))/10000)**(2610/16384)
    return ((3424/4096+2413/128*x)/(1+2392/128*x))**(2523/32)
def inv(v):
    x=v**(32/2523);return 10000*(max(0,x-3424/4096)/(2413/128-2392/128*x))**(16384/2610)
def shoulder(x,k=400,p=1000):return x if x<=k else k+(p-k)*(x-k)/(p-k+x-k)
def grade(n):
    y=sum(a*b for a,b in zip(n,[.2627,.678,.0593]));s=min(shoulder(y)/y if y>1e-9 else 1,1000/max(n) if max(n) else 1);return [pq(x*s) for x in n]
r=random.Random(84);samples=[grade([r.random()*10000 for _ in range(3)]) for _ in range(20000)];maximum=max(inv(v) for x in samples for v in x);assert maximum<=1000.00001
# verify exact integration of piecewise linear rate vs trapezoidal integration
f=np.linspace(0,10,10001);rate=2-.4*f;area=np.cumsum((rate[1:]+rate[:-1])*0.0005);analytic=2*f[1:]-.2*f[1:]**2;err=float(np.max(abs(area-analytic)));assert err<1e-10
# cover geometry: no border for all tested subject positions
count=0
for sw,sh in [(1920,1080),(1080,1920),(3840,2160),(1000,1000)]:
 for dw,dh in [(1080,1920),(1920,1080),(1080,1080)]:
  sx,sy=dw/sw,dh/sh;sc=max(sx,sy);rx,ry=sw*sc/dw,sh*sc/dh
  for _ in range(100):
   x,y=r.random(),r.random();dx=max(-(rx-1)/2,min((rx-1)/2,(.5-x)*rx));dy=max(-(ry-1)/2,min((ry-1)/2,(.5-y)*ry));assert rx/2+1e-9>=abs(dx)+.5 and ry/2+1e-9>=abs(dy)+.5;count+=1
# area resampling conserves global mean, including noninteger scale
src=np.random.default_rng(84).random((73,109,3));dh,dw=31,43;dst=np.zeros((dh,dw,3))
for y in range(dh):
 ya,yb=y*73/dh,(y+1)*73/dh
 for x in range(dw):
  xa,xb=x*109/dw,(x+1)*109/dw
  for j in range(math.floor(ya),min(73,math.ceil(yb))):
   for i in range(math.floor(xa),min(109,math.ceil(xb))):dst[y,x]+=src[j,i]*(min(yb,j+1)-max(ya,j))*(min(xb,i+1)-max(xa,i))/((yb-ya)*(xb-xa))
mean_err=float(max(abs(src.mean((0,1))-dst.mean((0,1)))));assert mean_err<1e-12
# same explicit filter contract as HDR delivery Rust implementation
with tempfile.TemporaryDirectory() as d:
 d=pathlib.Path(d);lut=d/'adaptive.cube';size=65
 with lut.open('w') as f:
  f.write(f'LUT_3D_SIZE {size}\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n')
  nits=[inv(i/(size-1)) for i in range(size)]
  for b in nits:
   for g in nits:
    for r0 in nits:f.write(' '.join(f'{v:.10f}' for v in grade([r0,g,b]))+'\n')
 sdr=d/'sdr.mp4';run('ffmpeg','-v','error','-y','-f','lavfi','-i','testsrc2=s=160x90:r=30:d=1','-f','lavfi','-i','sine=frequency=440:sample_rate=48000:duration=1','-vf','setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709','-c:v','libx264','-x264-params','colorprim=bt709:transfer=bt709:colormatrix=bt709','-c:a','aac','-movflags','+write_colr',str(sdr))
 def convert(src,dst,vf,prim,tr,matrix):
  vf+=f',setparams=range=limited:color_primaries={prim}:color_trc={tr}:colorspace={matrix}'
  run('ffmpeg','-v','error','-y','-i',str(src),'-vf',vf,'-filter_threads','1','-fps_mode','passthrough','-c:v','libx265','-preset','fast','-crf','18','-x265-params',f'pools=2:frame-threads=1:log-level=error:colorprim={prim}:transfer={tr}:colormatrix={matrix}','-pix_fmt','yuv420p10le','-c:a','aac','-movflags','+write_colr',str(dst),cwd=d)
  q=json.loads(run('ffprobe','-v','error','-count_frames','-show_streams','-of','json',str(dst)));v=next(x for x in q['streams'] if x['codec_type']=='video');assert v['nb_read_frames']=='30' and v['pix_fmt']=='yuv420p10le' and v['color_primaries']==prim and v['color_transfer']==tr and v['color_space']==matrix;assert any(x['codec_type']=='audio' for x in q['streams']);return {k:v[k] for k in ['nb_read_frames','pix_fmt','color_primaries','color_transfer','color_space']}
 end=f'lut3d=file=adaptive.cube:interp=tetrahedral,zscale=pin=2020:tin=smpte2084:min=gbr:rin=full:p=2020:t=smpte2084:m=2020_ncl:r=limited,format=yuv420p10le'
 # Escape drive colon for Windows optional harness; use relative path via temp cwd not needed in Linux probe.
 hdr=d/'hdr.mp4';results={'sdr_to_pq':convert(sdr,hdr,f'zscale=pin=709:tin=709:min=709:rin=limited:p=2020:t=linear:m=gbr:r=full:npl=100,format=gbrpf32le,exposure=exposure={math.log2(2.03):.9f},zscale=pin=2020:tin=linear:min=gbr:rin=full:p=2020:t=smpte2084:m=gbr:r=full:npl=100,format=gbrpf32le,{end}','bt2020','smpte2084','bt2020nc')}
 def fromhdr(t):return f'zscale=pin=2020:tin={t}:min=2020_ncl:rin=limited:p=2020:t=linear:m=gbr:r=full:npl=203,format=gbrpf32le'
 topq='zscale=pin=2020:tin=linear:min=gbr:rin=full:p=2020:t=smpte2084:m=gbr:r=full:npl=203,format=gbrpf32le'
 results['pq_to_pq']=convert(hdr,d/'pq.mp4',f'{fromhdr("smpte2084")},{topq},{end}','bt2020','smpte2084','bt2020nc')
 results['pq_to_sdr']=convert(hdr,d/'sdrout.mp4',f'{fromhdr("smpte2084")},tonemap=tonemap=mobius:param=0.3:desat=2:peak={1000/203:.6f},zscale=pin=2020:tin=linear:min=gbr:rin=full:p=709:t=709:m=709:r=limited,format=yuv420p10le','bt709','bt709','bt709')
 hlg=d/'hlg.mp4';convert(hdr,hlg,'zscale=pin=2020:tin=smpte2084:min=2020_ncl:rin=limited:p=2020:t=arib-std-b67:m=2020_ncl:r=limited:npl=203,format=yuv420p10le','bt2020','arib-std-b67','bt2020nc');results['hlg_to_pq']=convert(hlg,d/'hlgpq.mp4',f'{fromhdr("arib-std-b67")},{topq},{end}','bt2020','smpte2084','bt2020nc')
report={'scope':'Independent Python/FFmpeg only; not Rust execution','hdr_samples':len(samples),'max_pq_channel_nits':maximum,'ramp_max_integral_error':err,'reframe_cases':count,'area_mean_error':mean_err,'hdr_provider':results}
(root/'docs/probe-084.json').write_text(json.dumps(report,indent=2));print(json.dumps(report,indent=2))
