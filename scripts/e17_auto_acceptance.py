"""Calibrated independently generated shifted textured plane; sparse and sampled stereo, blank rejection."""
import hashlib,json,pathlib,random,subprocess,tempfile,sys,struct,copy
P=pathlib.Path
def run():
 exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
 with tempfile.TemporaryDirectory() as tmp:
  d=P(tmp);w,h=96,64;rng=random.Random(173);base=[rng.randrange(15,240) for _ in range(w*h)];k=dict(fx=100,fy=100,cx=48,cy=32);rot=[[1,0,0],[0,1,0],[0,0,1]]
  views=[];rasters={}
  for f,shift in enumerate([0,5,10]):
   data=bytes(v for y in range(h) for x in range(w) for v in [base[y*w+x+shift] if x+shift<w else 0]*3);p=d/f'{f}.rgb';p.write_bytes(data);sha=hashlib.sha256(data).hexdigest();rasters[str(f)]=dict(path=p.name,sha256=sha);views.append(dict(frame=f,intrinsics=k,pose=dict(rotation=rot,translation=[shift/50,0,0]),raster_sha256=sha))
  q=dict(width=w,height=h,source_sha256='a'*64,calibration_provenance='synthetic',views=views,reference_frame=0,roi=[20,8,60,48],radius=12,max_error_px=1.,stereo=dict(other_frame=1,min_disparity=2,max_disparity=12,step=4,max_relative_jump=.05))
  p=d/'req.json'
  def call(name,obj,ok=True):
   p.write_text(json.dumps(obj));o=d/(name+'.json');res=subprocess.run([str(exe),'nodal-auto-spatial',str(p),str(o)],capture_output=True);assert (res.returncode==0)==ok,res.stderr.decode();return json.loads(o.read_text())['report'] if ok else None
  req=dict(request=q,rasters=rasters);rep=call('good',req);sp=rep['sparse'];den=rep['dense'];assert sp['accepted']>=12 and den['valid']==den['attempted'];assert max(abs(t['world'][2]-2) for t in sp['points'] if t['world'])<1e-7;assert max(abs(z-2) for z in den['depth_samples'] if z is not None)<1e-9;assert den['mesh'] and den['omitted_triangles']==0
  g=dict(schema=1,width=w,height=h,domain='linear709',output='mesh',nodes=[dict(id='mesh',op='mesh3d',mesh=den['mesh'])]);m=d/'mesh.json';m.write_text(json.dumps(dict(graph=g,frame=0,pixel_budget_bytes=64*1024*1024,sources={})));o=d/'mesh';subprocess.run([str(exe),'nodal-render',str(m),str(o)],check=True);assert struct.unpack_from('<4f',(o/'frame.rgba32f').read_bytes(),(30*w+45)*16)[3]==1.
  bad=copy.deepcopy(req);bad['request']['views'][1]['pose']['translation'][1]=.1;call('nonrectified',bad,False)
  bad=copy.deepcopy(req);bad['request']['views'][0]['raster_sha256']='0'*64;call('wronghash',bad,False)
  blank=copy.deepcopy(req)
  for i,v in enumerate(blank['request']['views']):
   data=bytes([120])*(w*h*3);f=d/f'blank{i}.rgb';f.write_bytes(data);sha=hashlib.sha256(data).hexdigest();v['raster_sha256']=sha;blank['rasters'][str(i)]=dict(path=f.name,sha256=sha)
  br=call('blank',blank);assert br['sparse']['accepted']==0 and br['dense']['valid']==0 and br['dense']['mesh'] is None
  result=dict(scope='synthetic rectified plane, exact integer shifts; no real scene or learned depth',sparse=sp['accepted'],dense=den['valid'],attempted=den['attempted'],triangles=len(den['mesh']['triangles']),max_depth_error=max(abs(z-2) for z in den['depth_samples'] if z is not None),blank_accepted=br['dense']['valid'],patch_tests=den['patch_tests'],elapsed_us=rep['elapsed_us']);P('e17-auto-receipt.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
if __name__=='__main__':run()
