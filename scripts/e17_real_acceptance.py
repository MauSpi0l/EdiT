"""External measured stereo scene, not official full-resolution leaderboard. Diagnostic coverage and error."""
import hashlib,json,pathlib,subprocess,tempfile,sys,urllib.request,urllib.error,math,re,zipfile
import numpy as np
from PIL import Image
P=pathlib.Path
BASE='https://vision.middlebury.edu/stereo/data/scenes2014/datasets/Shopvac-perfect/'
ARCHIVE='https://vision.middlebury.edu/stereo/data/scenes2014/zip/Shopvac-perfect.zip'
FILES=('calib.txt','im0.png','im1.png','disp0.pfm')
LIMIT=32*1024*1024
def copy_checked(r,p,cap):
 with p.open('wb') as f:
  n=0;digest=hashlib.sha256()
  while True:
   b=r.read(1024*1024)
   if not b:break
   n+=len(b)
   if n>cap:raise ValueError(f'oversized input: {p.name}')
   digest.update(b);f.write(b)
  if not n:raise ValueError(f'empty input: {p.name}')
 return digest.hexdigest()
def download(url,p,cap):
 req=urllib.request.Request(url,headers={'User-Agent':'EdiT-stereo-evaluation/1.0 (+https://github.com/MauSpi0l/EdiT)'})
 with urllib.request.urlopen(req,timeout=90) as r:
  return copy_checked(r,p,cap)
def scene(d):
 try:
  return BASE,{n:download(BASE+n,d/n,LIMIT) for n in FILES}
 except (urllib.error.URLError,TimeoutError) as exc:
  print(f'Individual scene download failed ({exc}); checking official archive',flush=True)
 archive=d/'scene.zip'
 download(ARCHIVE,archive,96*1024*1024)
 hashes={}
 with zipfile.ZipFile(archive) as z:
  for name in FILES:
   entries=[i for i in z.infolist() if i.filename in (name,'Shopvac-perfect/'+name)]
   if len(entries)!=1 or not 0<entries[0].file_size<=LIMIT:
    raise ValueError(f'invalid scene member: {name}')
   with z.open(entries[0]) as stream:
    hashes[name]=copy_checked(stream,d/name,LIMIT)
 return ARCHIVE,hashes
def pfm(p):
 with p.open('rb') as f:
  if f.readline().strip()!=b'Pf':raise ValueError('expected grayscale Middlebury disparity')
  w,h=map(int,f.readline().split());s=float(f.readline())
  if w<=0 or h<=0 or not math.isfinite(s) or s==0:raise ValueError('invalid PFM header')
  # Middlebury stores disparity directly in pixels. Only the sign selects byte order.
  # https://vision.middlebury.edu/stereo/data/scenes2014/
  a=np.frombuffer(f.read(),dtype='<f4' if s<0 else '>f4').reshape(h,w)
  return np.flipud(a)
def run():
 exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
 with tempfile.TemporaryDirectory() as tmp:
  d=P(tmp);source,provenance=scene(d)
  cal=dict(line.split('=',1) for line in (d/'calib.txt').read_text().splitlines() if '=' in line);gt=pfm(d/'disp0.pfm');h,w=gt.shape;scale=max(w,h)/360;ww,hh=round(w/scale),round(h/scale);sx,sy=ww/w,hh/h
  def intr(name):
   v=[float(x) for x in re.findall(r'[-+]?\d+(?:\.\d+)?',cal[name])];assert len(v)==9;return dict(fx=v[0]*sx,fy=v[4]*sy,cx=v[2]*sx,cy=v[5]*sy)
  k0,k1=intr('cam0'),intr('cam1');baseline=float(cal['baseline'])/1000;rot=[[1,0,0],[0,1,0],[0,0,1]];views=[];rasters={}
  for i,k in enumerate([k0,k1]):
   im=Image.open(d/f'im{i}.png').convert('RGB');assert im.size==(w,h);raw=im.resize((ww,hh),Image.Resampling.LANCZOS).tobytes();p=d/f'{i}.rgb';p.write_bytes(raw);sha=hashlib.sha256(raw).hexdigest();rasters[str(i)]=dict(path=p.name,sha256=sha);views.append(dict(frame=i,intrinsics=k,pose=dict(rotation=rot,translation=[baseline*i,0,0]),raster_sha256=sha))
  q=dict(width=ww,height=hh,source_sha256=provenance['im0.png'],calibration_provenance='calibrated_external',views=views,reference_frame=0,roi=[2,2,ww-4,hh-4],radius=12,max_error_px=1.,stereo=dict(other_frame=1,min_disparity=1,max_disparity=96,step=12,max_relative_jump=.12))
  p=d/'req.json';p.write_text(json.dumps(dict(request=q,rasters=rasters)));o=d/'out.json';subprocess.run([str(exe),'nodal-auto-spatial',str(p),str(o)],check=True);r=json.loads(o.read_text())['report'];a=r['dense'];errors=[];eligible=0;all_gt=0
  for j,y in enumerate(a['sample_y']):
   for i,x in enumerate(a['sample_x']):
    v=float(gt[min(h-1,int((y+.5)/sy)),min(w-1,int((x+.5)/sx))])*sx
    if not math.isfinite(v):continue
    all_gt+=1
    if not 1<=v<=96:continue
    eligible+=1;z=a['depth_samples'][j*len(a['sample_x'])+i]
    if z is not None:errors.append(abs(k0['fx']*baseline/z-(k1['cx']-k0['cx'])-v))
  if not eligible or not errors:raise ValueError('no comparable stereo samples')
  result=dict(scope='Middlebury Shopvac-perfect, downscaled to <=360, sampled integer disparities; observed download hashes, not official leaderboard',source=source,sha256_observed=provenance,eligible=eligible,all_gt=all_gt,accepted_with_gt=len(errors),coverage=len(errors)/eligible,mae_px=float(np.mean(errors)) if errors else None,bad2_fraction=float(np.mean(np.array(errors)>2)) if errors else None,patch_tests=a['patch_tests'],elapsed_us=r['elapsed_us'],promotion=False)
  P('e17-real-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
if __name__=='__main__':run()
