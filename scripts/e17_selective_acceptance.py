"""Actual nodal CLI: selected frame interval, independent calibrated perspective oracle."""
import hashlib,json,pathlib,struct,subprocess,tempfile,sys,copy
P=pathlib.Path
def run():
 exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
 with tempfile.TemporaryDirectory() as tmp:
  d=P(tmp);w,h=96,64;pose=dict(rotation=[[1,0,0],[0,1,0],[0,0,1]],translation=[0,0,0])
  verts=[dict(world=[x,y,z],rgb=color) for z,color in [(4,[0,0,1]),(2,[2,-.25,.5])] for x,y in [(-1,-1),(1,-1),(0,1)]]
  mesh=dict(intrinsics=dict(fx=64,fy=64,cx=48,cy=32),poses={'5':pose,'6':pose},vertices=verts,triangles=[[0,1,2],[3,4,5]])
  g=dict(schema=1,width=w,height=h,domain='linear2020',output='switch',nodes=[dict(id='base',op='solid',rgb=[.125,.25,.5],alpha=1),dict(id='mesh',op='mesh3d',mesh=mesh),dict(id='switch',op='frame_switch',base='base',spatial='mesh',ranges=[[5,7]])])
  roi=dict(x=0,y=0,w=w,h=h);jobs=[dict(graph=g,frame=i,roi=roi,sources={}) for i in [0,5,6,7]]
  opts=dict(tile=32,workers=2,cache_bytes=8*1024*1024,pixel_budget_bytes=64*1024*1024,provider='cpu')
  p=d/'batch.json';p.write_text(json.dumps(dict(options=opts,jobs=jobs)));out=d/'batch';subprocess.run([str(exe),'nodal-batch',str(p),str(out)],check=True)
  rec=json.loads((out/'receipt.json').read_text());r=[x['report']['cache'] for x in rec['jobs']]
  assert r[0]['mesh_pixels']==r[2]['mesh_pixels']==r[3]['mesh_pixels']==0 and r[1]['mesh_pixels']==w*h
  assert r[2]['misses']==0 and r[3]['misses']==0
  raw=(out/'frame-1.rgba32f').read_bytes();pix=lambda x,y:struct.unpack_from('<4f',raw,(y*w+x)*16)
  assert pix(48,32)==(2.,-.25,.5,1.) and pix(0,0)==(0.,0.,0.,0.)
  assert (out/'frame-0.rgba32f').read_bytes()==(out/'frame-3.rgba32f').read_bytes()
  m=d/'full.json';m.write_text(json.dumps(dict(graph=g,frame=5,pixel_budget_bytes=64*1024*1024,sources={})));full=d/'full';subprocess.run([str(exe),'nodal-render',str(m),str(full)],check=True);assert raw==(full/'frame.rgba32f').read_bytes()
  jobs[1]['frame']=4;g['nodes'][2]['ranges']=[[4,7]];p.write_text(json.dumps(dict(options=opts,jobs=jobs)));bad=d/'bad';assert subprocess.run([str(exe),'nodal-batch',str(p),str(bad)],capture_output=True).returncode!=0 and not bad.exists()
  # A deliberately nonexistent media binding is on the inactive branch.
  g2=copy.deepcopy(g);g2['nodes'][2]['ranges']=[[5,7]];g2['nodes'].append(dict(id='extra',op='source',source='optional'));g2['nodes'].append(dict(id='overlay',op='merge',background='extra',foreground='mesh',opacity=1.));g2['nodes'][2]['spatial']='overlay'
  missing=dict(path='never-open.raw',sha256='0'*64);job=dict(graph=g2,frame=0,roi=roi,sources={'optional':dict(offset=0,frames={'0':missing})})
  p.write_text(json.dumps(dict(options=opts,jobs=[job])));inactive=d/'inactive';subprocess.run([str(exe),'nodal-batch',str(p),str(inactive)],check=True)
  proof=json.loads((inactive/'receipt.json').read_text())['jobs'][0];assert proof['source_frames']=={} and proof['report']['cache']['mesh_pixels']==0
  # Off-origin ROI must equal corresponding full frame exactly.
  crop=dict(x=19,y=13,w=37,h=29);job=dict(graph=g,frame=5,roi=crop,sources={});p.write_text(json.dumps(dict(options=opts,jobs=[job])));cropdir=d/'crop';subprocess.run([str(exe),'nodal-batch',str(p),str(cropdir)],check=True)
  expected=b''.join(raw[((crop['y']+y)*w+crop['x'])*16:((crop['y']+y)*w+crop['x']+crop['w'])*16] for y in range(crop['h']));assert expected==(cropdir/'frame-0.rgba32f').read_bytes()
  result=dict(scope='synthetic opaque calibrated mesh, z-order and signed FP32; not reconstructed real scene',frames=[0,5,6,7],stats=r,full_tile_parity=True,off_origin_roi_parity=True,inactive_source_not_opened=True);P('e17-selective-receipt.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
if __name__=='__main__':run()
