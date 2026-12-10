"""R7 paired SAM2 decoder audit. Same raster, detections, context and masks
policy, no shared embeddings/results between modes. Never promotes automatically."""
import argparse,json,time,tempfile,hashlib
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,sam_model,sha,ContextSafeProvider,expand
from mask_davis_r3_bench import metrics
from phase_evidence_r7 import phase

def quantile(v):
    return {f'p{p}':float(np.percentile(v,p)) for p in (50,95,99)} if v else {}
def evaluate(a,root,name,det,model):
    base=Path(a.root);paths=sorted((base/'JPEGImages'/'480p'/name).glob('*.jpg'))[:12]
    if len(paths)!=12:raise ValueError('fixed excerpt missing '+name)
    planes=[];rows=[];reports=[];hsh=hashlib.sha256();prep_start=time.perf_counter();prep=dict(decode_resize_ms=0.,recognition_ms=0.,descriptors_ms=0.)
    for i,p in enumerate(paths):
        t=time.perf_counter();hsh.update(p.read_bytes());im=cv.imread(str(p));h,w=im.shape[:2];scale=192/max(h,w);w,h=round(w*scale),round(h*scale)
        rgb=cv.cvtColor(cv.resize(im,(w,h),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB);key=digest(rgb)
        prep['decode_resize_ms']+=(time.perf_counter()-t)*1000
        t=time.perf_counter();raw=det.detect(rgb,key,threshold=.10);reports.append(raw);prep['recognition_ms']+=(time.perf_counter()-t)*1000
        t=time.perf_counter()
        rows.append(dict(frame=i,detections=[dict(v,appearance=appearance(rgb,v['bbox']),regions=regional(rgb,v['bbox'])) for v in raw['regions'] if v['class_id']==0]))
        planes.append((dict(frame=i,analysis_raster_sha256=key,ranked_regions=[]),rgb));prep['descriptors_ms']+=(time.perf_counter()-t)*1000
    prep['shared_preparation_ms']=(time.perf_counter()-prep_start)*1000
    source=hsh.hexdigest();outputs={1:[],4:[]};timing={1:[],4:[]};telemetry={1:[],4:[]};pair_times=[]
    # Warm each mode on identical input, with fresh provider caches for measured runs.
    for mode in (1,4):
        if rows[0]['detections']:
            warm=ContextSafeProvider(det,model,0,mode)
            warm.get(planes[0][1],[{'detection_index':0}],rows[0]['detections'],reports[0])
    for rep in range(a.repeats):
        order=(1,4) if rep%2==0 else (4,1)
        pair={}
        for mode in order:
            provider=ContextSafeProvider(det,model,0,mode);stats=[];wall=[]
            def masks(i,req):
                t=time.perf_counter();v,s=provider.get(planes[i][1],req,rows[i]['detections'],reports[i]);wall.append((time.perf_counter()-t)*1000);stats.append(s);return v
            full_start=time.perf_counter();r,_,ms=native(a.exe,source,planes,rows,masks,root,f'{name}-{rep}-{mode}',exact_reuse=True,exact_hold=True,association='partition_parallel')
            host_ms=(time.perf_counter()-full_start)*1000
            outputs[mode].append(r);timing[mode].append(ms);pair[mode]=ms
            telemetry[mode].append(dict(host_wall_ms=host_ms,request_preparation_and_receipt_ms=max(0.,host_ms-ms),provider_fraction_of_scoped_path=sum(wall)/(prep['shared_preparation_ms']+host_ms),provider_wall_ms=wall,provider_quantiles_ms=quantile(wall),**{k:sum(s.get(k,0) for s in stats) for k in ('image_embeddings','decoder_calls','retry_calls','masked_calls','embedding_ms','multi_ms','retry_ms','masked_ms')},audit=r['audit']))
        pair_times.append(dict(reference_ms=pair[1],candidate_ms=pair[4],speedup=pair[1]/pair[4]))
    # Labels read only after both paired runs. Fixed identity mapped on first
    # reference frame, excluded from evaluation; all subsequent misses count.
    gt=[np.asarray(Image.open(base/'Annotations'/'480p'/name/(p.stem+'.png'))) for p in paths]
    def score(item,g):
        m=expand(item,w,h)
        if m is None:m=np.zeros((h,w),np.uint8)
        return metrics(g==1,cv.resize(m.astype(np.uint8),(g.shape[1],g.shape[0]),interpolation=cv.INTER_NEAREST).astype(bool),g!=255)
    best=max(((score(x,gt[0])['j'],x['id']) for x in outputs[1][0]['frames'][0]['items'] if x['mask_runs'] is not None),default=(0,None),key=lambda z:(z[0],-z[1]))
    track=best[1] if best[0]>=.10 else None
    quality={}
    for mode in (1,4):
        q=[]
        for r in outputs[mode]:
            scores=[score(next((x for x in f['items'] if x['id']==track),None),g) for f,g in zip(r['frames'][1:],gt[1:])]
            # Independent target ID continuity: strongest matched mask at IoU>=.5.
            # Preserve last matched identity through gaps; record misses separately.
            previous=track;switches=misses=0
            for f,g in zip(r['frames'][1:],gt[1:]):
                candidates=[(score(x,g)['j'],x['id']) for x in f['items'] if x['mask_runs'] is not None]
                best_match=max(candidates,key=lambda x:(x[0],-x[1]),default=(0,None))
                if best_match[0]<.5:misses+=1;continue
                if previous is not None and previous!=best_match[1]:switches+=1
                previous=best_match[1]
            q.append(dict(**{k:float(np.mean([s[k] for s in scores])) for k in ('j','dice','boundary_f')},coverage=sum(s['j']>0 for s in scores)/len(scores),target_id_switches=switches,target_misses_at_iou50=misses))
        quality[str(mode)]=q
    parity=all(r['frames']==outputs[1][0]['frames'] and r['measured']==outputs[1][0]['measured'] for mode in (1,4) for r in outputs[mode])
    phase_rows=[phase(planes[i-1][1],planes[i][1]) for i in range(1,len(planes))]
    gate=track is not None and parity and all(quality['4'][i][k]>=quality['1'][i][k]-1e-12 for i in range(a.repeats) for k in ('j','dice','boundary_f','coverage'))
    return dict(scene=name,track=track,preparation=prep,repetitions_per_mode=a.repeats,annotation_sha256=[hashlib.sha256(x.tobytes()).hexdigest() for x in gt],quality=quality,exact_native_parity=parity,quality_gate=gate,paired_wall_ms=pair_times,wall_quantiles_ms={str(k):quantile(v) for k,v in timing.items()},telemetry=telemetry,phase_evidence=phase_rows,scope='warm model; scoped JPEG preparation and native tracking/masks; shared preparation measured once, not editor end-to-end; percentiles descriptive only')
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--repeats',type=int,default=2,choices=range(2,9))
    a=p.parse_args();a.exe=str(Path(a.exe).resolve());assert sha(a.sam)==a.sam_sha
    det=OrtDetector(a.model,a.sha,threads=2);model=sam_model(a.sam)
    out=dict(cases=[],scope='fixed DAVIS excerpts, same thresholds; experimental batch=4 versus serial; no production promotion')
    with tempfile.TemporaryDirectory() as td:
        for name in ('dance-twirl','parkour','bmx-trees'):
            out['cases'].append(evaluate(a,Path(td),name,det,model))
            Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps(out['cases'][-1]),flush=True)
    out['qualified']=all(c['quality_gate'] for c in out['cases'])
    # Pair by scene and repetition; resample whole scenes, not adjacent frames.
    # With three scenes, the interval is descriptive and cannot certify generalization.
    delta=np.array([np.mean([b['dice']-a['dice'] for a,b in zip(c['quality']['1'],c['quality']['4'])]) for c in out['cases']]);rng=np.random.default_rng(314)
    boot=delta[rng.integers(0,len(delta),(10000,len(delta)))].mean(axis=1)
    lo,hi=np.percentile(boot,[2.5,97.5]);out['noninferiority']=dict(margin_dice=-.005,mean_delta=float(delta.mean()),cluster_bootstrap_ci95=[float(lo),float(hi)],clusters=len(delta),target_switches_nonincreased=all(b['target_id_switches']<=a['target_id_switches'] for c in out['cases'] for a,b in zip(c['quality']['1'],c['quality']['4'])),descriptive_only=True,production_generalization_qualified=False)
    out['speed_gain']=all(np.median([p['speedup'] for p in c['paired_wall_ms']])>1 for c in out['cases'])
    Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps(dict(qualified=out['qualified'],speed_gain=out['speed_gain'])))
    if not out['qualified'] or not out['speed_gain']:raise SystemExit('experimental batch not qualified; retain serial default')
if __name__=='__main__':main()
