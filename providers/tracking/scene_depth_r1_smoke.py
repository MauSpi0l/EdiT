"""Synthetic contract audit through the compiled CLI; not model accuracy."""
import hashlib,json,struct,subprocess,sys,tempfile
from pathlib import Path
def sha(b):return hashlib.sha256(b).hexdigest()
def main():
    exe=Path(sys.argv[1]).resolve()
    if not exe.exists():exe=exe.with_suffix('.exe')
    out=Path(sys.argv[2]).resolve();s='a'*64;frames=[];measured=[];maps=[];packed=bytearray()
    for i in range(4):
        items=[dict(id=j+1,state='semantic_anchor',uncertainty=0.,measured_index=j,mask_runs=[[j*64,64]]) for j in range(2)]
        frames.append(dict(frame=i,items=items));measured.append(dict(frame=i,observations=[dict(id=j+1,detection_index=j) for j in range(2)]))
        d=[.9]*64+[.2]*64+[.5]*128
        if i==1:d=[4*x+3 for x in d]
        if i==2:d=[.5]*256
        b=struct.pack('<256f',*d);key=sha(b) if i!=3 else None
        if key:packed.extend(b)
        maps.append(dict(frame=i,raster_sha256=s,map_sha256=key))
    q=dict(mask_report=dict(source_sha256=s,association='partition_parallel',width=16,height=16,raster_sha256=[s]*4,frames=frames,measured=measured,applied=False),maps=maps,provider='synthetic',model_sha256=s)
    with tempfile.TemporaryDirectory() as t:
        p=Path(t);(p/'q.json').write_text(json.dumps(q));(p/'maps.bin').write_bytes(packed)
        subprocess.run([str(exe),'tracking','scene-depth',str(p/'q.json'),str(p/'maps.bin'),str(p/'report.json')],check=True,timeout=120)
        r=json.loads((p/'report.json').read_text());assert [f['relations'][0]['nearer'] for f in r['frames']]==[1,1,None,None]
        assert r['audit']['ordered']==2 and r['audit']['abstained']==2 and not r['applied']
        assert abs(r['frames'][0]['relations'][0]['margin']-r['frames'][1]['relations'][0]['margin'])<1e-6
        packed[0]^=1;(p/'maps.bin').write_bytes(packed)
        assert subprocess.run([str(exe),'tracking','scene-depth',str(p/'q.json'),str(p/'maps.bin'),str(p/'invalid.json')],timeout=120).returncode!=0
        assert not (p/'invalid.json').exists()
        out.write_text(json.dumps(dict(report=r,affine_invariant=True,tamper_rejected=True,scope='synthetic input maps, not neural accuracy'),indent=2))
        print(out.read_text())
if __name__=='__main__':main()
