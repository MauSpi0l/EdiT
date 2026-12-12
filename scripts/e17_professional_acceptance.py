"""6DoF local refinement and textured mesh/metric occlusion independent fixtures."""
import json,math,pathlib,subprocess,tempfile,sys,struct,random
P=pathlib.Path
def run():
 exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
 with tempfile.TemporaryDirectory() as tmp:
  d=P(tmp);w,h=96,64;k=dict(fx=80,fy=80,cx=48,cy=32);rot=[[1,0,0],[0,1,0],[0,0,1]]
  theta=.07;co,si=math.cos(theta),math.sin(theta);r=[[co,0,si],[0,1,0],[-si,0,co]];t=[.15,-.08,.03];rng=random.Random(174)
  def project(p):
   v=[p[i]-t[i] for i in range(3)];x,y,z=[sum(r[j][i]*v[j] for j in range(3)) for i in range(3)];return [80*x/z+48,80*y/z+32]
  pts=[[rng.uniform(-.6,.6),rng.uniform(-.5,.5),rng.uniform(3,5)] for _ in range(32)];anchors=[dict(world=p,xy=project(p)) for p in pts]
  q=dict(width=w,height=h,intrinsics=k,initial=dict(rotation=rot,translation=[0,0,0]),training=anchors[:20],holdout=anchors[20:],max_error_px=.2)
  p=d/'pose.json';p.write_text(json.dumps(q));o=d/'pose-out.json';subprocess.run([str(exe),'nodal-refine-camera',str(p),str(o)],check=True);rep=json.loads(o.read_text())['report'];assert math.dist(rep['pose']['translation'],t)<1e-6 and rep['max_holdout_px']<1e-6;assert max(abs(rep['pose']['rotation'][i][j]-r[i][j]) for i in range(3) for j in range(3))<1e-6
  q['holdout'][0]['xy'][0]+=10;p.write_text(json.dumps(q));assert subprocess.run([str(exe),'nodal-refine-camera',str(p),str(d/'bad.json')],capture_output=True).returncode!=0
  mesh=dict(intrinsics=k,pose=dict(rotation=rot,translation=[0,0,0]),vertices=[dict(world=[x,y,2],rgb=[1,1,1]) for x,y in [(-.8,-.6),(.8,-.6),(.8,.6),(-.8,.6)]],triangles=[[0,1,2],[0,2,3]],texture=dict(width=2,height=2,rgb8=[255,0,0]*4,uv=[[0,0],[1,0],[1,1],[0,1]]),occlusion=dict(width=w,height=h,z=[1. if x<40 else None if x<50 else 3. for y in range(h) for x in range(w)],margin=.01))
  g=dict(schema=1,width=w,height=h,domain='linear709',output='mesh',nodes=[dict(id='mesh',op='mesh3d',mesh=mesh)])
  p=d/'mesh.json';p.write_text(json.dumps(dict(graph=g,frame=0,pixel_budget_bytes=64*1024*1024,sources={})));o=d/'mesh';subprocess.run([str(exe),'nodal-render',str(p),str(o)],check=True);raw=(o/'frame.rgba32f').read_bytes();at=lambda x:struct.unpack_from('<4f',raw,(32*w+x)*16);assert at(35)==(0,0,0,0) and at(45)==(0,0,0,0) and at(60)==(1,0,0,1)
  b=d/'batch.json';b.write_text(json.dumps(dict(options=dict(tile=32,workers=2,cache_bytes=8*1024*1024,pixel_budget_bytes=64*1024*1024,provider='cpu'),jobs=[dict(graph=g,frame=0,roi=dict(x=0,y=0,w=w,h=h),sources={})])));out=d/'batch';subprocess.run([str(exe),'nodal-batch',str(b),str(out)],check=True);assert raw==(out/'frame-0.rgba32f').read_bytes()
  result=dict(scope='synthetic local pose refinement, opaque UV texture and calibrated occlusion including unknown-depth rejection',pose=rep,occlusion=True,roi_parity=True);P('e17-professional-receipt.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
if __name__=='__main__':run()
