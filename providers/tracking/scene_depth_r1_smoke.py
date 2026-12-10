"""Synthetic contract audit through the compiled CLI; not model accuracy."""
import hashlib,json,struct,subprocess,sys,tempfile
from pathlib import Path
def sha(b):return hashlib.sha256(b).hexdigest()
def temporal(exe,p):
    s='a'*64;frames=[];measured=[];maps=[];packed=bytearray()
    # Repeated near order, one ambiguous frame, confirmed order, reverse,
    # reverse confirmed, missing, reset; one exact repeated map.
    patterns=[(.9,.2),(.9,.2),(.5,.5),(.9,.2),(.2,.9),(.2,.9),None,(.9,.2),(.9,.2)]
    for i,pair in enumerate(patterns):
        items=[dict(id=j+1,state='semantic_anchor',uncertainty=0.,measured_index=j,mask_runs=[[j*64,64]]) for j in range(2)]
        frames.append(dict(frame=i,items=items))
        measured.append(dict(frame=i,observations=[dict(id=1,detection_index=0,bbox=[.1,.1,.4,.4]),dict(id=2,detection_index=1,bbox=[.35+(i%2)*.02,.1,.4,.4])]))
        key=None
        if pair is not None:
            # Background range keeps equal object-depth intervals ambiguous, not flat.
            d=[pair[0]]*64+[pair[1]]*64+[.1]*64+[.95]*64
            b=struct.pack('<256f',*d);key=sha(b);packed.extend(b)
        raster=sha(bytes([i]))
        maps.append(dict(frame=i,raster_sha256=raster,map_sha256=key,continuity=dict(state='reset' if i in (0,7) else 'supported_translation',shift=None if i in (0,7) else [.01,0.],points=0 if i in (0,7) else 24)))
    q=dict(mask_report=dict(source_sha256=s,association='partition_parallel',width=16,height=16,raster_sha256=[v['raster_sha256'] for v in maps],frames=frames,measured=measured,applied=False),maps=maps,provider='synthetic',model_sha256=s,temporal=True)
    (p/'t.json').write_text(json.dumps(q));(p/'t.bin').write_bytes(packed)
    def run(q,path):
        (p/'t.json').write_text(json.dumps(q));subprocess.run([str(exe),'tracking','scene-depth',str(p/'t.json'),str(p/'t.bin'),str(p/path)],check=True,timeout=120)
        return json.loads((p/path).read_text())
    r=run(q,'temporal.json');expected=[None,1,1,None,None,2,None,None,1]
    assert [f['temporal'][0]['nearer'] for f in r['frames']]==expected
    assert r['frames'][2]['temporal'][0]['state']=='bracketed_hypothesis'
    assert r['frames'][2]['relations'][0]['nearer'] is None
    assert r['audit']['temporal_confirmed']==3 and r['audit']['temporal_bracketed']==1
    assert r['audit']['exact_map_reuses']>=3 and r['audit']['occlusion_candidates']==3 and r['audit']['parallax_candidates']==3
    # No raw-measurement regression; temporal mode is a separate lane.
    q['temporal']=False;raw=run(q,'raw.json')
    assert [f['relations'] for f in r['frames']]==[f['relations'] for f in raw['frames']]
    q['temporal']=True;q['maps'][1]['continuity']=dict(state='exact',shift=[0.,0.],points=0)
    (p/'t.json').write_text(json.dumps(q))
    assert subprocess.run([str(exe),'tracking','scene-depth',str(p/'t.json'),str(p/'t.bin'),str(p/'bad-continuity.json')],timeout=120).returncode!=0
    assert not (p/'bad-continuity.json').exists()
    return dict(audit=r['audit'],states=[f['temporal'][0] for f in r['frames']],raw_parity=True,invalid_continuity_rejected=True)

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
        out.write_text(json.dumps(dict(report=r,temporal=temporal(exe,p),affine_invariant=True,tamper_rejected=True,scope='synthetic input maps, not neural accuracy'),indent=2))
        print(out.read_text())
if __name__=='__main__':main()
