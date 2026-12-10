"""Quantitative independent analytic fixture for the calibrated geometry CLI.
Synthetic metric maps, not a claim about monocular model or camera calibration."""
import hashlib,json,math,struct,subprocess,sys,tempfile
from pathlib import Path
def sha(b):return hashlib.sha256(b).hexdigest()
def calibration(w,h,maps):
    z=bytearray(b'edit-calibration-v1')+struct.pack('<QQ',w,h)
    for m in maps:
        k=m['intrinsics'];p=m['camera_to_world'];z+=struct.pack('<Q4dB',m['frame'],*[k[v] for v in ('fx','fy','cx','cy')],int(p is not None))
        if p:z+=struct.pack('<12d',*[x for r in p['rotation'] for x in r],*p['translation'])
        z+=bytes([int(m['cut'])])
    return sha(z)
def main():
    exe=Path(sys.argv[1]).resolve()
    if not exe.exists():exe=exe.with_suffix('.exe')
    output=Path(sys.argv[2]).resolve()
    w=h=96;frames=[];measured=[];maps=[];packed=bytearray();s='a'*64
    k=dict(fx=100.,fy=100.,cx=48.,cy=48.)
    corners=[[34.,34.],[56.,34.],[56.,56.],[34.,56.]]
    for i in range(5):
        # First three frames have a world plane Z=2, followed by a curved
        # surface. Last has no metric map. Camera translates by 0.1 m/frame.
        rs=[[y*w+12,72] for y in range(12,84)]
        frames.append(dict(frame=i,items=[dict(id=1,state='semantic_anchor',uncertainty=0.,measured_index=0,mask_runs=rs)]))
        measured.append(dict(frame=i,observations=[dict(id=1,detection_index=0,bbox=[.125,.125,.75,.75])]))
        p=dict(rotation=[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],translation=[.1*i,0.,0.])
        d=[2. if i<3 else 1.5+3*((x+.5-48)/48)**2+3*((y+.5-48)/48)**2 for y in range(h) for x in range(w)]
        b=struct.pack('<'+'f'*(w*h),*d);key=sha(b) if i!=4 else None
        if key:packed.extend(b)
        maps.append(dict(frame=i,raster_sha256=sha(bytes([i])),metric_z_sha256=key,intrinsics=k,camera_to_world=p,cut=i==2))
    q=dict(mask_report=dict(source_sha256=s,association='partition_parallel',width=w,height=h,raster_sha256=[m['raster_sha256'] for m in maps],frames=frames,measured=measured,applied=False),maps=maps,calibration_sha256=calibration(w,h,maps),depth_provenance='synthetic_z_m',anchor=dict(frame=0,id=1,corners_px=corners))
    with tempfile.TemporaryDirectory() as td:
        t=Path(td);(t/'q.json').write_text(json.dumps(q));(t/'z.bin').write_bytes(packed)
        def execute(name):
            return subprocess.run([str(exe),'tracking','scene-geometry',str(t/'q.json'),str(t/'z.bin'),str(t/name)],timeout=120)
        assert execute('out.json').returncode==0
        r=json.loads((t/'out.json').read_text())
        assert r['audit']['accepted']==3 and r['audit']['rejected']==1 and r['audit']['missing_maps']==1
        assert r['audit']['placement_accepted']==2 and r['audit']['placement_rejected']==3 and not r['applied']
        errors=[];normals=[];plane_errors=[]
        for i in range(3):
            p=r['frames'][i]['objects'][0]['plane'];normals.append(math.degrees(math.acos(max(-1,min(1,p['normal_camera'][2])))))
            plane_errors.append(abs(p['distance_camera_m']-2.))
            if i<2:
                got=r['frames'][i]['placement']['corners_px'];expected=[[x-5*i,y] for x,y in corners]
                errors.extend(math.hypot(a-c,b-d) for (a,b),(c,d) in zip(got,expected))
            else:assert r['frames'][i]['placement']['corners_px'] is None
        assert max(errors)<1e-7 and max(plane_errors)<1e-7 and max(normals)<1e-5
        q['maps'][0]['intrinsics']['fx']=101.;(t/'q.json').write_text(json.dumps(q))
        assert execute('tampered.json').returncode!=0 and not (t/'tampered.json').exists()
        q['maps'][0]['intrinsics']['fx']=100.;q['depth_provenance']='relative_inverse_depth';(t/'q.json').write_text(json.dumps(q))
        assert execute('relative.json').returncode!=0 and not (t/'relative.json').exists()
        result=dict(report=r,analytic=dict(max_reprojection_px=max(errors),rmse_reprojection_px=math.sqrt(sum(x*x for x in errors)/len(errors)),max_normal_error_deg=max(normals),max_plane_distance_error_m=max(plane_errors),calibration_tamper_rejected=True,relative_as_metric_rejected=True,cut_veto=True),scope='analytic synthetic geometry, not real-world sensor accuracy')
        output.write_text(json.dumps(result,indent=2));print(output.read_text())
if __name__=='__main__':main()
