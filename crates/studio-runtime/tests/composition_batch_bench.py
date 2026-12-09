"""Same-source single vs batch; compare every substantive report field."""
import json,sys,subprocess,time,statistics,tempfile
from pathlib import Path
from collections import defaultdict
def call(exe,args):
    t=time.perf_counter();r=json.loads(subprocess.run([exe,*args],check=True,capture_output=True,text=True,timeout=180).stdout);return r,(time.perf_counter()-t)*1000
def evidence(r):return {k:v for k,v in r.items() if k not in ('timings_ms','reused_from_frame')}
def cache_probe(exe):
    with tempfile.TemporaryDirectory() as t:
        src=str(Path(t)/'constant.mp4')
        subprocess.run(['ffmpeg','-hide_banner','-loglevel','error','-f','lavfi','-i','color=red:size=160x90:rate=30:duration=1','-pix_fmt','yuv420p','-colorspace','bt709','-color_trc','bt709','-color_primaries','bt709','-c:v','libx264','-y',src],check=True,timeout=60)
        q,_=call(exe,['aesthetic-composition-batch',src,'selective',*map(str,range(10))])
        assert q['analysis_cache_hits']==9 and q['decoded_frames']==10
        for i,f in enumerate(q['frames']):
            assert f['frame']==i
            if i:assert f['reused_from_frame']==0
        for frames in [['0','0'],['2','1'],['0','1000']]:
            p=subprocess.run([exe,'aesthetic-composition-batch',src,'selective',*frames],capture_output=True,timeout=60)
            assert p.returncode!=0
        return dict(frames=10,exact_cache_hits=9,invalid_requests_rejected=3)
def run(exe,manifest):
    groups=defaultdict(list)
    for c in json.loads(manifest.read_text())['cases']:groups[c['source']].append(c)
    rows=[]
    for path,cases in groups.items():
        source=str(manifest.parent/path);frames=sorted({c['frame'] for c in cases});expected=[];single_ms=0
        for f in frames:
            r,t=call(exe,['aesthetic-composition',source,str(f),'--selective']);expected.append(evidence(r));single_ms+=t
        r,t=call(exe,['aesthetic-composition-batch',source,'selective',*map(str,frames)])
        assert [evidence(q) for q in r['frames']]==expected
        rank,rt=call(exe,['aesthetic-composition-batch',source,'rank',*map(str,frames)])
        assert all(q['ranked_regions']==p['ranked_regions'] and 'atlas' not in q for q,p in zip(rank['frames'],r['frames']))
        rows.append(dict(source=path,frames=len(frames),single_ms=single_ms,batch_ms=t,rank_only_ms=rt,cache_hits=r['analysis_cache_hits'],identical_evidence=True))
    return dict(cache_probe=cache_probe(exe),scope='same release binary, same CFR frames; full evidence equality except timing/reuse metadata',rows=rows,frames=sum(r['frames'] for r in rows),speedup=sum(r['single_ms'] for r in rows)/sum(r['batch_ms'] for r in rows),rank_only_speedup=sum(r['single_ms'] for r in rows)/sum(r['rank_only_ms'] for r in rows))
if __name__=='__main__':
    r=run(str(Path(sys.argv[1]).resolve()),Path(sys.argv[2]).resolve());Path(sys.argv[3]).write_text(json.dumps(r,indent=2));print(json.dumps(r))
