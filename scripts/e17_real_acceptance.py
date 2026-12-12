"""External measured stereo scene, not official full-resolution leaderboard. Diagnostic coverage and error."""
import hashlib,json,pathlib,subprocess,tempfile,sys,urllib.request,math,re,time,os,shutil
import numpy as np
from PIL import Image
P=pathlib.Path
BASE='https://vision.middlebury.edu/stereo/data/scenes2014/datasets/Shopvac-perfect/'
def download(name,p,cap):
 local=os.environ.get('E17_CORPUS_DIR')
 if local:
  src=P(local)/name;assert src.stat().st_size<=cap;shutil.copyfile(src,p);return hashlib.sha256(p.read_bytes()).hexdigest()
 req=urllib.request.Request(BASE+name,headers={'User-Agent':'EdiT-research/1.0 (Middlebury stereo evaluation)','Accept':'*/*'})
 with urllib.request.urlopen(req,timeout=90) as r,p.open('wb') as f:
  n=0
  while True:
   b=r.read(1024*1024)
   if not b:break
   n+=len(b);assert n<=cap;f.write(b)
 return hashlib.sha256(p.read_bytes()).hexdigest()
def pfm(p):
 # Middlebury disparity floats are already in pixel units. Decode the byte
 # order indicated by the sign; do not apply the PFM display scale to disparity.
 # See Middlebury 2014 dataset description and torchvision.datasets.utils._read_pfm.
 with p.open('rb') as f:
  if f.readline().strip()!=b'Pf':raise ValueError('Expected single-channel PFM')
  w,h=map(int,f.readline().split());scale=float(f.readline())
  if not (0<w<=16384 and 0<h<=16384 and w*h<=8_388_608 and math.isfinite(scale) and scale!=0):raise ValueError('Invalid PFM dimensions or scale')
  raw=f.read()
  if len(raw)!=w*h*4:raise ValueError('PFM byte length mismatch')
  a=np.flipud(np.frombuffer(raw,dtype='<f4' if scale<0 else '>f4').reshape(h,w))
  return a,scale
def test_pfm():
 with tempfile.TemporaryDirectory() as d:
  p=P(d)/'test.pfm';expected=np.array([[12.,24.],[36.,float('inf')]],dtype=np.float32)
  for scale in [-0.01,0.01,-1.,1.]:
   data=np.flipud(expected).astype('<f4' if scale<0 else '>f4')
   p.write_bytes(f'Pf\n2 2\n{scale}\n'.encode()+data.tobytes())
   actual,header=pfm(p);assert header==scale;np.testing.assert_array_equal(actual,expected)
  p.write_bytes(b'Pf\n2 2\n-1\n'); 
  try:pfm(p)
  except ValueError:pass
  else:raise AssertionError('Truncated PFM accepted')
def run():
 exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
 with tempfile.TemporaryDirectory() as tmp:
  d=P(tmp);provenance={n:download(n,d/n,32*1024*1024) for n in ['calib.txt','im0.png','im1.png','disp0.pfm']}
  cal=dict(line.split('=',1) for line in (d/'calib.txt').read_text().splitlines() if '=' in line);gt,pfm_scale=pfm(d/'disp0.pfm');h,w=gt.shape;assert (w,h)==(int(cal['width']),int(cal['height']));scale=max(w,h)/360;ww,hh=round(w/scale),round(h/scale);sx,sy=ww/w,hh/h
  def intr(name):
   v=[float(x) for x in re.findall(r'[-+]?\d+(?:\.\d+)?',cal[name])];assert len(v)==9;return dict(fx=v[0]*sx,fy=v[4]*sy,cx=v[2]*sx,cy=v[5]*sy)
  k0,k1=intr('cam0'),intr('cam1');baseline=float(cal['baseline'])/1000;rot=[[1,0,0],[0,1,0],[0,0,1]];views=[];rasters={}
  for i,k in enumerate([k0,k1]):
   im=Image.open(d/f'im{i}.png').convert('RGB');assert im.size==(w,h);raw=im.resize((ww,hh),Image.Resampling.LANCZOS).tobytes();p=d/f'{i}.rgb';p.write_bytes(raw);sha=hashlib.sha256(raw).hexdigest();rasters[str(i)]=dict(path=p.name,sha256=sha);views.append(dict(frame=i,intrinsics=k,pose=dict(rotation=rot,translation=[baseline*i,0,0]),raster_sha256=sha))
  q=dict(width=ww,height=hh,source_sha256=provenance['im0.png'],calibration_provenance='calibrated_external',views=views,reference_frame=0,roi=[2,2,ww-4,hh-4],radius=12,max_error_px=1.,stereo=dict(detail='--detail' in sys.argv,other_frame=1,min_disparity=1,max_disparity=96,step=12,max_relative_jump=.12))
  p=d/'req.json';p.write_text(json.dumps(dict(request=q,rasters=rasters)));o=d/'out.json';subprocess.run([str(exe),'nodal-auto-spatial',str(p),str(o)],check=True);r=json.loads(o.read_text())['report'];a=r['dense'];errors=[];eligible=0;all_gt=0;finite_gt=[]
  for j,y in enumerate(a['sample_y']):
   for i,x in enumerate(a['sample_x']):
    v=float(gt[min(h-1,int((y+.5)/sy)),min(w-1,int((x+.5)/sx))])*sx
    if not math.isfinite(v):continue
    all_gt+=1;finite_gt.append(v)
    if not 1<=v<=96:continue
    eligible+=1;z=a['depth_samples'][j*len(a['sample_x'])+i]
    if z is not None:errors.append(abs(k0['fx']*baseline/z-(k1['cx']-k0['cx'])-v))
  result=dict(detail='--detail' in sys.argv,scope='Middlebury Shopvac-perfect, downscaled to <=360, sampled integer disparities; observed download hashes, not official leaderboard',source=BASE,sha256_observed=provenance,eligible=eligible,all_gt=all_gt,accepted_with_gt=len(errors),coverage=len(errors)/eligible if eligible else None,finite_gt_min=min(finite_gt) if finite_gt else None,finite_gt_max=max(finite_gt) if finite_gt else None,gt_below_search=sum(v<1 for v in finite_gt),gt_above_search=sum(v>96 for v in finite_gt),search_range=[1,96],pfm_header_scale=pfm_scale,pfm_policy='stored disparity floats in pixels; header sign selects endian',source_dimensions=[w,h],evaluation_dimensions=[ww,hh],calibration_ndisp=int(cal['ndisp']),legacy_scaled_eligible=sum(1<=v*abs(pfm_scale)<=96 for v in finite_gt),mae_px=float(np.mean(errors)) if errors else None,bad2_fraction=float(np.mean(np.array(errors)>2)) if errors else None,patch_tests=a['patch_tests'],elapsed_us=r['elapsed_us'],promotion=False)
  P('e17-real-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
  assert eligible>0, 'No eligible ground truth; see receipt (gate unchanged)'
if __name__=='__main__':
 test_pfm()
 if '--self-test' not in sys.argv:run()
