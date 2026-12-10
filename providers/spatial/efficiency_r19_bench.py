"""R19 same-pixel rank cache and immutable raster verification ablation."""
import collections,json,subprocess,sys,tempfile,time
from pathlib import Path
import numpy as np
from shared_composition_r17 import verify_bundle
from shared_r17_bench import Cached,Replay
from selective_r17 import select as select17
from selective_r19 import select as select19
from yolox_provider import Detector
from regions import primary

def clean(q):
    return {k:v for k,v in q.items() if k!='search'}
def run(exe,manifest,det):
    groups=collections.defaultdict(list)
    for c in json.loads(manifest.read_text())['cases']:groups[c['source']].append(c)
    rows=[];bundles=[]
    with tempfile.TemporaryDirectory() as t:
        for index,(name,cases) in enumerate(groups.items()):
            cases=sorted(cases,key=lambda c:c['frame']);frames=[c['frame'] for c in cases];p=Path(t)/f'{index}.rgb';source=manifest.parent/name
            r=json.loads(subprocess.run([exe,'aesthetic-composition-shared',str(source),str(p),*map(str,frames)],capture_output=True,text=True,check=True,timeout=180).stdout)
            if r['source_sha256']!=cases[0]['sha256']:raise ValueError('source')
            raw=p.read_bytes();times=[[],[]]
            for k in range(20):
                for mode in (False,True) if k%2==0 else (True,False):
                    t0=time.perf_counter();planes=verify_bundle(r,raw,frames,mode);times[int(mode)].append((time.perf_counter()-t0)*1000)
            bundles.append(dict(source=name,old_median_ms=float(np.median(times[0])),unique_median_ms=float(np.median(times[1])),frames=len(frames),unique=r['shared_raster']['unique_planes']))
            for n,rgb in planes:
                classic=primary(rgb)['proposals'];native=n['ranked_regions'];d=Replay(det)
                old=select17(rgb,native,classic,d);replay=Cached(d.last)
                new=select19(rgb,native,classic,replay)
                if clean(old['selection'])!=clean(new['selection']) or old['calls']!=new['calls']:raise AssertionError('selection parity')
                # Measure identical cached detector output; no model inference
                # savings credited to ranking memo. Alternate order.
                a=[];b=[]
                for k in range(6):
                    for mode in (False,True) if k%2==0 else (True,False):
                        start=time.perf_counter()
                        (select19 if mode else select17)(rgb,native,classic,replay)
                        (b if mode else a).append((time.perf_counter()-start)*1000)
                rows.append(dict(frame=n['frame'],old_ms=float(np.median(a)),new_ms=float(np.median(b)),cache_hits=sum(q.get('cache_hits',0) for q in new['rank_audit']),unique_iou=sum(q.get('unique_iou_evaluations',0) for q in new['rank_audit'])))
    return dict(scope='100 same-pixel selection parity; replay detector for ranking timings; verification only, not entire native input',cases=len(rows),cache_hits=sum(r['cache_hits'] for r in rows),unique_iou=sum(r['unique_iou'] for r in rows),old_rank_ms=sum(r['old_ms'] for r in rows),new_rank_ms=sum(r['new_ms'] for r in rows),old_verify_ms=sum(r['old_median_ms'] for r in bundles),unique_verify_ms=sum(r['unique_median_ms'] for r in bundles),bundles=bundles,rows=rows)
if __name__=='__main__':
    exe,manifest,nano,digest,out=sys.argv[1:6]
    r=run(str(Path(exe).resolve()),Path(manifest).resolve(),Detector(nano,digest,'nano'))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False))
    print(json.dumps({k:v for k,v in r.items() if k not in ('rows','bundles')}))
