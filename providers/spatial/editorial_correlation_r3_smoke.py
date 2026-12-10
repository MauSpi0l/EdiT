"""Exercise native CYGNUS CLI with real generated PCM, 29.97 fps and hash veto.
Synthetic audio and RGB; no physical sync claim."""
import hashlib,json,struct,subprocess,sys,tempfile,math
from pathlib import Path
def sha(b):return hashlib.sha256(b).hexdigest()
def main():
    exe=Path(sys.argv[1]).resolve()
    if not exe.exists():exe=exe.with_suffix('.exe')
    out=Path(sys.argv[2]).resolve();n=120;w=h=16;sample=lambda f:f*48000*1001//30000
    rasters=[bytes([20 if (i//15)%2 else 230])*(w*h*3) for i in range(n)]
    pcm=bytearray()
    for i in range(sample(n)):
        d=i%24000;x=.8*math.sin(2*math.pi*1000*d/48000)*math.exp(-d/280) if d<1600 else 0.
        pcm.extend(struct.pack('<f',x))
    with tempfile.TemporaryDirectory() as td:
        p=Path(td);m=dict(source_sha256='a'*64,width=w,height=h,raster_sha256=[sha(x) for x in rasters],ranked_regions=[[[0,0,.5,1]] for _ in rasters])
        mb=json.dumps(m).encode();(p/'manifest.json').write_bytes(mb);(p/'frames.rgb').write_bytes(b''.join(rasters));(p/'audio.f32').write_bytes(pcm)
        c=dict(manifest_sha256=sha(mb),pcm_sha256=sha(pcm),fps_num=30000,fps_den=1001,style='music_video',clear=[[0,sample(n)]],protected=[[sample(15),sample(45)]],locked=[[sample(60),sample(90)]],allowed_boundaries=list(range(15,n,15)))
        def run(name):
            (p/'config.json').write_text(json.dumps(c))
            return subprocess.run([str(exe),'editorial-correlate',str(p),str(p/'audio.f32'),str(p/'config.json'),str(p/name)],timeout=120)
        assert run('report.json').returncode==0
        q=json.loads((p/'report.json').read_text());assert q['duration_samples']==192192 and len(q['frames'])==120 and not q['applied']
        assert all(f['sample']==sample(i) and f['end_sample']==sample(i+1) for i,f in enumerate(q['frames']))
        assert all(f['action']=='hold' for f in q['frames'][15:45]+q['frames'][60:90])
        assert all(f['frame'] in c['allowed_boundaries'] for f in q['frames'] if f['action'] in ('cut','dissolve','slide'))
        # Feed the native AV receipt into the real composition contract.
        from scene_composition_r3 import develop
        from trojan_provider_contract import ORDER
        from trojan_evidence import evidence_key
        rows=[[y*w,8] for y in range(h)]
        masks=dict(m,association='partition_parallel',applied=False,frames=[dict(frame=i,items=[dict(id=1,state='semantic_anchor',uncertainty=0.,measured_index=0,mask_runs=rows if i!=45 else None)]) for i in range(n)],measured=[dict(frame=i,observations=[dict(id=1,detection_index=0)]) for i in range(n)])
        (p/'masks.json').write_text(json.dumps(masks))
        intent=dict(roles=[dict(id=1,role='primary',protect=True)],ratio=[1,2],padding=0,focus_anchor='center',continuous=[i for i in range(1,n) if i not in c['allowed_boundaries']],cuts=c['allowed_boundaries'],move_weight=4,focus_weight=1,rank_budget=1,provider_budget=0,demand=['depth','geometry'],provider_configs={s:evidence_key(s,'fixture',{}) for s in ORDER})
        review=develop(p,p/'masks.json',intent,av=p/'report.json')
        assert review['narrative_audit']['primary_observed']==119 and review['narrative_audit']['crop']['feasible']==119
        assert review['frames'][45]['audiovisual_review']['review_action']=='hold'
        assert all(f['audiovisual_review']['review_action']=='hold' for f in review['frames'][15:45]+review['frames'][60:90])
        assert review['narrative_audit']['provider_requests']==0 and review['narrative_audit']['provider_inferences_executed']==0
        c['clear']=[];assert run('unknown.json').returncode==0
        z=json.loads((p/'unknown.json').read_text());assert all(f['action']=='hold' for f in z['frames'])
        c['pcm_sha256']='0'*64;assert run('invalid.json').returncode!=0 and not (p/'invalid.json').exists()
        beats=[f['beat_error_samples'] for f in q['frames'] if f['beat_error_samples'] is not None]
        result=dict(frames=n,duration_samples=q['duration_samples'],rational_clock_exact=True,protected_locked_frames=60,composition_bridge=True,protected_crops=119,unknown_protection_hold=True,hash_rejected=True,detected_beats=len(q['music_map']['beats']),matched_beats=len(beats),max_abs_beat_alignment_samples=max(map(abs,beats),default=None),review_actions=sum(f['action']!='hold' for f in q['frames']),scope='generated click track and RGB, caller alignment, not physical audiovisual latency')
        out.write_text(json.dumps(result,indent=2));print(json.dumps(result))
if __name__=='__main__':main()
