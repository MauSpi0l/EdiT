"""OpenCV on the byte-identical low raster used by the native selector.
Only decoded pixels are given to the provider. Annotation is evaluation only.
"""
import json,hashlib,subprocess,sys,time,collections
from pathlib import Path
import numpy as np
from regions import primary
from small_regions import iou
def run(manifest,report):
    root=manifest.resolve().parent
    cases=json.loads(manifest.read_text())['cases'];refs={x['id']:x for x in report['rows']}
    rows=[];groups=collections.defaultdict(collections.Counter)
    for c in cases:
        x=refs[c['id']];w,h=x['grid'];rw,rh=2*w,2*h
        source=(root/c['source']).resolve()
        if not source.is_relative_to(root):raise ValueError('source outside corpus')
        with source.open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest()!=c['sha256']:raise ValueError('source identity')
        filt=f"fps=30,select=eq(n\\,{c['frame']}),scale={rw}:{rh}:flags=area,format=rgb24"
        raw=subprocess.run(['ffmpeg','-v','error','-noautorotate','-i',str(source),'-map','0:v:0','-an','-sn','-dn','-vf',filt,'-fps_mode','passthrough','-frames:v','1','-threads','1','-f','rawvideo','pipe:1'],check=True,capture_output=True,timeout=60).stdout
        high=np.frombuffer(raw,np.uint8).reshape(h,2,w,2,3)
        low=((high.sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8)
        if hashlib.sha256(low.tobytes()).hexdigest()!=x['analysis_raster_sha256']:raise ValueError('analysis raster mismatch')
        start=time.perf_counter();q=primary(low);ms=(time.perf_counter()-start)*1000
        truth=c['regions'][0];p=q['proposals'];hit=bool(p and iou(p[0]['bbox'],truth)>=.5)
        coverage=any(iou(r['bbox'],truth)>=.5 for r in p[:8])
        g=groups[c['id'].rsplit('-',1)[0]];g['top1']+=int(hit);g['top8']+=int(coverage);g['cases']+=1
        rows.append(dict(id=c['id'],pixel_sha256=x['analysis_raster_sha256'],top1=hit,top8=coverage,ms=ms,proposals=p))
    return dict(scope='same low raster SHA256 verified; pre-encode benchmark not used as paired comparator',cases=len(rows),top1=sum(r['top1'] for r in rows),top8=sum(r['top8'] for r in rows),groups={k:dict(v) for k,v in groups.items()},median_provider_ms=float(np.median([r['ms'] for r in rows])),rows=rows)
if __name__=='__main__':
    r=run(Path(sys.argv[1]),json.loads(Path(sys.argv[2]).read_text()))
    Path(sys.argv[3]).write_text(json.dumps(r,indent=2,allow_nan=False))
    print(json.dumps({k:v for k,v in r.items() if k!='rows'}))
