"""Independent pinhole oracle, noisy correspondences, outlier, pure rotation, camera holdout, nodal render."""
import json,math,pathlib,subprocess,tempfile,sys,random,struct
P=pathlib.Path
def run():
 exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
 with tempfile.TemporaryDirectory() as tmp:
  d=P(tmp);k=dict(fx=640,fy=640,cx=320,cy=240);rot=[[1,0,0],[0,1,0],[0,0,1]]
  def pose(x):return dict(rotation=rot,translation=x)
  def project(p,c):return [640*(p[0]-c[0])/(p[2]-c[2])+320,640*(p[1]-c[1])/(p[2]-c[2])+240]
  cams=[[-.6,0,0],[-.3,.1,0],[0,0,0],[.3,-.1,0],[.6,0,0]];rng=random.Random(17)
  views=[dict(frame=i,intrinsics=k,pose=pose(c),raster_sha256='a'*64) for i,c in enumerate(cams)]
  truth=[[-.4,-.3,3.5],[.4,-.3,3.6],[0,.4,3.7]]+[[rng.uniform(-.6,.6),rng.uniform(-.5,.5),rng.uniform(3,5)] for _ in range(37)]
  tracks=[]
  for i,p in enumerate(truth):
   obs=[]
   for j,c in enumerate(cams):
    xy=project(p,c);xy=[v+rng.uniform(-.12,.12) for v in xy]
    if j==4:xy[0]+=35;xy[1]-=20
    obs.append(dict(frame=j,xy=xy))
   tracks.append(dict(id=i+1,rgb=[1.5,-.1,.3],observations=obs))
  q=dict(width=640,height=480,source_sha256='b'*64,calibration_provenance='synthetic',views=views,tracks=tracks,triangles=[[1,2,3]],render_frame=2,max_error_px=1.)
  def call(cmd,obj,name,ok=True):
   p=d/(name+'.json');p.write_text(json.dumps(obj));o=d/(name+'-receipt.json');r=subprocess.run([str(exe),cmd,str(p),str(o)],capture_output=True);assert (r.returncode==0)==ok,r.stderr.decode()
   return json.loads(o.read_text())['report'] if ok else None
  rep=call('nodal-reconstruct',q,'tri');assert rep['accepted']==40 and rep['rejected']==0
  errors=[math.dist(x['world'],truth[i]) for i,x in enumerate(rep['points'])];assert max(errors)<.025;assert all(x['inlier_frames']==[0,1,2,3] for x in rep['points'])
  g=dict(schema=1,width=640,height=480,domain='linear2020',output='mesh',nodes=[dict(id='mesh',op='mesh3d',mesh=rep['mesh'])]);m=d/'manifest.json';m.write_text(json.dumps(dict(graph=g,frame=2,pixel_budget_bytes=64*1024*1024,sources={})));o=d/'mesh';subprocess.run([str(exe),'nodal-render',str(m),str(o)],check=True);raw=(o/'frame.rgba32f').read_bytes();assert struct.unpack_from('<4f',raw,(240*640+320)*16)[3]==1.
  for v in views:v['pose']=pose([0,0,0])
  for i,t in enumerate(tracks):
   for ob in t['observations']:ob['xy']=project(truth[i],[0,0,0])
  deg=call('nodal-reconstruct',q,'degenerate');assert deg['accepted']==0 and deg['mesh'] is None
  actual=[.12,-.08,.04];anchors=[dict(world=p,xy=project(p,actual)) for p in truth];cam=dict(width=640,height=480,intrinsics=k,rotation=rot,training=anchors[:20],holdout=anchors[20:],max_error_px=1.)
  cr=call('nodal-camera',cam,'camera');assert math.dist(cr['pose']['translation'],actual)<1e-8 and cr['max_holdout_px']<1e-7
  cam['holdout'][0]['xy'][0]+=20;call('nodal-camera',cam,'bad-camera',False)
  result=dict(scope='synthetic known-camera noisy correspondence oracle; translation only with known orientation',accepted=rep['accepted'],max_world_error=max(errors),rmse_world=(sum(v*v for v in errors)/len(errors))**.5,degenerate_accepted=deg['accepted'],camera_translation_error=math.dist(cr['pose']['translation'],actual),holdout_max_px=cr['max_holdout_px'],mesh_rendered=True,elapsed_us=rep['elapsed_us']);P('e17-reconstruction-receipt.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
if __name__=='__main__':run()
