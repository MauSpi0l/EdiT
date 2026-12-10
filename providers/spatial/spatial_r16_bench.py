"""R16 independent rank parity, same-source recovery and mask quality benchmark.
No test annotations used for gating, training, prompt selection or refinement.
"""
import collections,hashlib,json,subprocess,sys,time
from pathlib import Path
import cv2 as cv
import numpy as np
from bounded_rank import bounded
from intent_resolution import resolve
from spatial_manager_r16 import manage
from mser_recovery import mser_regions,proposals
from guided_local import refine_region,guided
from regions import primary
from small_regions import iou
from yolox_provider import Detector
def editorial(exe,manifest,nano,tiny):
    groups=collections.defaultdict(list)
    for c in json.loads(manifest.read_text())['cases']:groups[c['source']].append(c)
    rows=[]
    for name,cases in groups.items():
        cases=sorted(cases,key=lambda c:c['frame']);frames=[c['frame'] for c in cases];path=(manifest.parent/name).resolve()
        if not path.is_relative_to(manifest.parent.resolve()):raise ValueError('source path')
        native=json.loads(subprocess.run([exe,'aesthetic-composition-batch',str(path),'sandwich-rank',*map(str,frames)],check=True,capture_output=True,text=True,timeout=180).stdout)
        if native['source_sha256']!=cases[0]['sha256'] or len(native['frames'])!=len(cases):raise ValueError('source identity')
        w,h=native['frames'][0]['grid'];rw,rh=2*w,2*h
        filt='fps=30,select='+'+'.join(f'eq(n\\,{i})' for i in frames)+f',scale={rw}:{rh}:flags=area,format=rgb24'
        raw=subprocess.run(['ffmpeg','-v','error','-noautorotate','-i',str(path),'-map','0:v:0','-an','-sn','-dn','-vf',filt,'-fps_mode','passthrough','-frames:v',str(len(frames)),'-threads','1','-f','rawvideo','pipe:1'],check=True,capture_output=True,timeout=60).stdout
        high=np.frombuffer(raw,np.uint8).reshape(len(frames),rh,rw,3)
        with path.open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest()!=native['source_sha256']:raise ValueError('source changed')
        for c,n,hr in zip(cases,native['frames'],high):
            low=((hr.reshape(h,2,w,2,3).sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8)
            digest=hashlib.sha256(low.tobytes()).hexdigest()
            if digest!=n['analysis_raster_sha256'] or c['frame']!=n['frame']:raise ValueError('raster mismatch')
            a=n['ranked_regions'];b=primary(low)['proposals'];d=tiny.detect(low,digest)['regions']
            t=time.perf_counter();ref=resolve(a,b,d);old_ms=(time.perf_counter()-t)*1000
            t=time.perf_counter();new=bounded(a,b,d);new_ms=(time.perf_counter()-t)*1000
            stats=new.pop('search')
            if new!=ref:raise AssertionError('exact rank parity')
            t=time.perf_counter();r=manage(low,a,b,nano);manager_ms=(time.perf_counter()-t)*1000
            t=time.perf_counter();both=manage(low,a,b,nano,tiny);both_ms=(time.perf_counter()-t)*1000
            t=time.perf_counter();m=mser_regions(low);mser_ms=(time.perf_counter()-t)*1000
            # Matched same-input ablation: with and without MSER, all else equal.
            expanded=bounded(a,b,d,proposals(m))
            truth=c['regions'][0]
            def metrics(q):
                boxes=q['regions']
                return dict(hit=bool(boxes and iou(boxes[0]['bbox'],truth)>=.5),top8=bool(any(iou(v['bbox'],truth)>=.5 for v in boxes[:8])))
            rows.append(dict(id=c['id'],pixel_sha256=digest,rank=stats,old_ms=old_ms,new_ms=new_ms,manager_ms=manager_ms,mser_ms=mser_ms,baseline=metrics(ref),expanded=metrics(expanded),adaptive=metrics(r['selection']),adaptive_both=metrics(both['selection']),both_ms=both_ms,both_stages=[v['stage'] for v in both['audit']],mser_coverage=bool(any(iou(v['bbox'],truth)>=.5 for v in m)),stages=[v['stage'] for v in r['audit']]))
    summary={}
    for k in ('baseline','expanded','adaptive','adaptive_both'):
        summary[k]=dict(top1=sum(r[k]['hit'] for r in rows),top8=sum(r[k]['top8'] for r in rows))
    total=sum(r['rank']['exhaustive_rank_iou_evaluations'] for r in rows);actual=sum(r['rank']['rank_iou_evaluations'] for r in rows)
    return dict(scope='100 dependent editorial variants; exact rank parity; all hashes checked',cases=len(rows),metrics=summary,rank_pairs=dict(exhaustive=total,actual=actual),median_ms={k:float(np.median([r[k] for r in rows])) for k in ('old_ms','new_ms','manager_ms','both_ms','mser_ms')},mser_coverage=sum(r['mser_coverage'] for r in rows),rows=rows)

def mask_bench(root,nano):
    from PIL import Image
    paths=sorted((root/'PNGImages').glob('*.png'))
    if len(paths)<24:raise ValueError('dataset')
    a=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)];other=[p for p in paths if p not in a];b=[other[i] for i in np.linspace(0,len(other)-1,12,dtype=int)]
    rows=[]
    for split,paths in [('regression',a),('holdout',b)]:
        for p in paths:
            rgb=cv.cvtColor(cv.imread(str(p)),cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
            rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
            low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA);label=np.asarray(Image.open(root/'PedMasks'/(p.stem+'_mask.png')))
            if label.shape!=(h,w):raise ValueError('annotation grid')
            truth=[cv.resize(np.uint8(label==v),(rw,rh),interpolation=cv.INTER_NEAREST)>0 for v in np.unique(label) if v!=0]
            t=time.perf_counter();d=nano.detect(low);components=mser_regions(low);component_ms=(time.perf_counter()-t)*1000
            q=bounded([],[],d['regions'],intent={'class_id':0});seeds=[];masks=[];fallback=0;guided_ms=0.
            for r in q['regions']:
                box=r['bbox']
                if not components:fallback+=1;continue
                c=max(components,key=lambda v:iou(v['bbox'],box))
                if iou(c['bbox'],box)<.5:fallback+=1;continue
                t=time.perf_counter();z=refine_region(low,c['mask'],box);guided_ms+=(time.perf_counter()-t)*1000
                if z['state']!='preview_candidate':fallback+=1;continue
                seeds.append(c['mask']>0);masks.append(z['mask']>0)
            def match(pred):
                owners={}
                def add(i,seen):
                    for j,q in enumerate(pred):
                        if j in seen or np.count_nonzero(truth[i]&q)/max(1,np.count_nonzero(truth[i]|q))<.5:continue
                        seen.add(j)
                        if j not in owners or add(owners[j],seen):owners[j]=i;return True
                    return False
                return sum(add(i,set()) for i in range(len(truth)))
            rows.append(dict(split=split,image=p.name,truth=len(truth),prompts=len(q['regions']),accepted=len(masks),fallback=fallback,seed_tp=match(seeds),guided_tp=match(masks),component_and_detector_ms=component_ms,guided_ms=guided_ms))
    totals={}
    for split in ('regression','holdout'):
        totals[split]={k:sum(r[k] for r in rows if r['split']==split) for k in ('truth','prompts','accepted','fallback','seed_tp','guided_tp')}
    return dict(scope='independent photos, one-to-one mask IoU .5; preview acceptance not certified quality; SAM fallback requested not executed',totals=totals,rows=rows)

if __name__=='__main__':
    exe,manifest,nano,nh,tiny,th,dataset,out=sys.argv[1:9]
    n=Detector(nano,nh,'nano');t=Detector(tiny,th,'tiny')
    r=dict(editorial=editorial(str(Path(exe).resolve()),Path(manifest).resolve(),n,t),masks=mask_bench(Path(dataset),n))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))))
    print(json.dumps({k:{a:b for a,b in v.items() if a!='rows'} for k,v in r.items()},default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))))
