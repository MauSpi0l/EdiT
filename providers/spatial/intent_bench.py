"""R15 actual batch route and paired ablations; editorial targets evaluation only."""
import collections,hashlib,json,subprocess,sys,time
from pathlib import Path
import numpy as np
from intent_resolution import resolve,cascade,grouped_calibration,recovery
from yolox_provider import Detector
from semantic_sandwich import check
from regions import primary
from small_regions import iou
def run(exe,manifest,nano,tiny):
    groups=collections.defaultdict(list)
    for c in json.loads(manifest.read_text())['cases']:groups[c['source']].append(c)
    rows=[];batch_times=[]
    for name,cases in groups.items():
        cases=sorted(cases,key=lambda c:c['frame']);frames=[c['frame'] for c in cases];path=(manifest.parent/name).resolve()
        if not path.is_relative_to(manifest.parent.resolve()):raise ValueError('source path')
        t=time.perf_counter()
        r=json.loads(subprocess.run([exe,'aesthetic-composition-batch',str(path),'sandwich-rank',*map(str,frames)],check=True,capture_output=True,text=True,timeout=180).stdout)
        batch_ms=(time.perf_counter()-t)*1000
        if r['source_sha256']!=cases[0]['sha256'] or len(r['frames'])!=len(cases):raise ValueError('native identity')
        w,h=r['frames'][0]['grid'];rw,rh=2*w,2*h
        filt='fps=30,select='+'+'.join(f'eq(n\\,{i})' for i in frames)+f',scale={rw}:{rh}:flags=area,format=rgb24'
        t=time.perf_counter()
        raw=subprocess.run(['ffmpeg','-v','error','-noautorotate','-i',str(path),'-map','0:v:0','-an','-sn','-dn','-vf',filt,'-fps_mode','passthrough','-frames:v',str(len(frames)),'-threads','1','-f','rawvideo','pipe:1'],check=True,capture_output=True,timeout=60).stdout
        high=np.frombuffer(raw,np.uint8).reshape(len(frames),rh,rw,3);decode_ms=(time.perf_counter()-t)*1000
        with path.open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest()!=r['source_sha256']:raise ValueError('source changed')
        # One independent single-frame parity sample per source; not included in batch timing.
        single=json.loads(subprocess.run([exe,'aesthetic-composition',str(path),str(frames[0]),'--sandwich'],check=True,capture_output=True,text=True,timeout=60).stdout)
        if single['ranked_regions']!=r['frames'][0]['ranked_regions'] or single['analysis_raster_sha256']!=r['frames'][0]['analysis_raster_sha256']:raise ValueError('batch parity')
        batch_times.append(dict(source=name,frames=len(frames),native_ms=batch_ms,second_decode_ms=decode_ms))
        for c,x,hr in zip(cases,r['frames'],high):
            low=((hr.reshape(h,2,w,2,3).sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8)
            digest=hashlib.sha256(low.tobytes()).hexdigest()
            if digest!=x['analysis_raster_sha256'] or c['frame']!=x['frame']:raise ValueError('raster mismatch')
            n=x['ranked_regions'];t=time.perf_counter();classic=primary(low)['proposals'];classic_ms=(time.perf_counter()-t)*1000
            # Each ablation runs its own real provider calls; no oracle gate.
            modes={};timing={}
            for key,nn,tt,extra in [('geometry',None,None,False),('adaptive_nano',nano,None,False),('adaptive_tiny',None,tiny,False),('adaptive_layers',nano,tiny,True)]:
                t=time.perf_counter();q=cascade(low,n,classic,nn,tt,allow_recovery=extra);timing[key]=(time.perf_counter()-t)*1000;modes[key]=q
            t=time.perf_counter();d=tiny.detect(low,digest);check(d,digest,[w,h]);q=resolve(n,classic,d['regions']);timing['always_tiny']=(time.perf_counter()-t)*1000;modes['always_tiny']=dict(**q,calls=['yolox_tiny'])
            t=time.perf_counter();q=resolve(n,classic,d['regions'],recovery(low));timing['always_recovery']=(time.perf_counter()-t)*1000;modes['always_recovery']=dict(**q,calls=['yolox_tiny','signed_local'])
            truth=c['regions'][0];out={}
            for key,q in modes.items():
                p=q['regions'];hit=bool(p and iou(p[0]['bbox'],truth)>=.5);top8=any(iou(v['bbox'],truth)>=.5 for v in p[:8]);out[key]=dict(hit=hit,top8=top8,margin=q['margin'],calls=q['calls'],needs_recovery=q['needs_recovery'],proposals=len(p))
            out['baseline_r13']=dict(hit=bool(n and iou(n[0]['bbox'],truth)>=.5),top8=any(iou(v['bbox'],truth)>=.5 for v in n))
            out['opencv']=dict(hit=bool(classic and iou(classic[0]['bbox'],truth)>=.5),top8=any(iou(v['bbox'],truth)>=.5 for v in classic))
            rows.append(dict(id=c['id'],group=name,pixel_sha256=digest,modes=out,classic_ms=classic_ms,timing=timing))
    metrics={}
    for k in rows[0]['modes']:
        a=[r['modes'][k] for r in rows];metrics[k]=dict(top1=sum(v['hit'] for v in a),top8=sum(v['top8'] for v in a),provider_calls=dict(collections.Counter(c for v in a for c in v.get('calls',[]))),median_additional_ms=float(np.median([r['timing'][k] for r in rows])) if k in rows[0]['timing'] else None)
    calibration=grouped_calibration([dict(group=r['group'],hit=r['modes']['adaptive_tiny']['hit'],margin=r['modes']['adaptive_tiny']['margin']) for r in rows])
    return dict(scope='100 derived editorial cases; identical decoded pixels; source held out calibration not personal feedback',cases=len(rows),metrics=metrics,calibration=calibration,batch_times=batch_times,rows=rows)
if __name__=='__main__':
    exe,manifest,nano,nh,tiny,th,out=sys.argv[1:8]
    r=run(str(Path(exe).resolve()),Path(manifest).resolve(),Detector(nano,nh,'nano'),Detector(tiny,th,'tiny'));Path(out).write_text(json.dumps(r,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))));print(json.dumps({k:v for k,v in r.items() if k not in ('rows','calibration')},default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))));print('Brier:',r['calibration']['brier'])
