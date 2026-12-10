"""PR018 input 1: compare original and recent-surface candidate against DAVIS.
Same model, detections and native association; labels read only after inference.
Report detector capacity separately from mask quality; no automatic promotion."""
import argparse,hashlib,json,tempfile,time
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,sam_model,sha,ContextSafeProvider,expand
from mask_davis_r3_bench import metrics

def box_iou(a,b):
    x,y,w,h=a;u,v,p,q=b
    z=max(0,min(x+w,u+p)-max(x,u))*max(0,min(y+h,v+q)-max(y,v))
    return z/max(1e-12,w*h+p*q-z)
def quantiles(v):
    return {f'p{x}':float(np.percentile(v,x)) for x in (50,95,99)} if v else {}
def evaluate(a,root,name,det,model):
    base=Path(a.root);paths=sorted((base/'JPEGImages'/'480p'/name).glob('*.jpg'))[:12]
    if len(paths)!=12:raise ValueError('fixed excerpt missing '+name)
    planes=[];rows=[];reports=[];identity=hashlib.sha256();start=time.perf_counter()
    for i,p in enumerate(paths):
        data=p.read_bytes();identity.update(len(data).to_bytes(8,'little'));identity.update(data)
        im=cv.imread(str(p));h,w=im.shape[:2];scale=192/max(h,w);w,h=round(w*scale),round(h*scale)
        rgb=cv.cvtColor(cv.resize(im,(w,h),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB);key=digest(rgb)
        raw=det.detect(rgb,key,threshold=.10);reports.append(raw)
        rows.append(dict(frame=i,detections=[dict(x,appearance=appearance(rgb,x['bbox']),regions=regional(rgb,x['bbox'])) for x in raw['regions'] if x['class_id']==0]))
        planes.append((dict(frame=i,analysis_raster_sha256=key,ranked_regions=[]),rgb))
    prep_ms=(time.perf_counter()-start)*1000
    result={k:[] for k in ('reference','recent')}
    # Four paired executions, alternating order, separate provider caches.
    for rep,order in enumerate((('reference','recent'),('recent','reference'))):
        for mode in order:
            provider=ContextSafeProvider(det,model,0);stats=[];durations=[]
            def masks(i,req):
                t=time.perf_counter();v,z=provider.get(planes[i][1],req,rows[i]['detections'],reports[i]);durations.append((time.perf_counter()-t)*1000);stats.append(z);return v
            t=time.perf_counter()
            r,seen,ms=native(a.exe,identity.hexdigest(),planes,rows,masks,root,f'{name}-{rep}-{mode}',exact_reuse=True,exact_hold=True,association='partition_parallel',recent_surface=mode=='recent')
            host_ms=(time.perf_counter()-t)*1000
            result[mode].append(dict(report=r,host_ms=host_ms,native_protocol_ms=ms,embeddings=sum(x.get('image_embeddings',0) for x in stats),provider_quantiles_ms=quantiles(durations),provider_frames=sorted(seen)))
    gt=[np.asarray(Image.open(base/'Annotations'/'480p'/name/(p.stem+'.png'))) for p in paths]
    if any(g.ndim!=2 for g in gt):raise ValueError('expected palette labels')
    def score(item,g,label):
        m=expand(item,w,h)
        if m is None:m=np.zeros((h,w),np.uint8)
        return metrics(g==label,cv.resize(m,(g.shape[1],g.shape[0]),interpolation=cv.INTER_NEAREST).astype(bool),g!=255)
    ref=result['reference'][0]['report']
    labels=sorted(int(x) for x in np.unique(gt[0]) if x not in (0,255))
    diagnostic={}
    for label in labels:
        per=[]
        for g,raw,f in zip(gt,reports,ref['frames']):
            y,x=np.nonzero(g==label)
            if not len(x):continue
            hh,ww=g.shape;box=[x.min()/ww,y.min()/hh,(x.max()-x.min()+1)/ww,(y.max()-y.min()+1)/hh]
            all_scores=[(box_iou(box,d['bbox']),d['class_id']) for d in raw['regions']]
            best=max(all_scores,default=(0,None),key=lambda q:q[0])
            person=max((v for v,c in all_scores if c==0),default=0.)
            measured=max((box_iou(box,o['bbox']) for o in ref['measured'][f['frame']]['observations']),default=0.)
            mask=max((score(o,g,label)['j'] for o in f['items'] if o['mask_runs'] is not None),default=0.)
            per.append(dict(frame=f['frame'],best_any_class_iou=float(best[0]),best_any_class=best[1],best_person_iou=float(person),best_associated_box_iou=float(measured),best_available_mask_iou=mask))
        diagnostic[str(label)]=per
    # Freeze target identity from reference frame zero, as historical R7;
    # failure to map is an explicit failure, not an excluded scene.
    best=max(((score(x,gt[0],1)['j'],x['id']) for x in ref['frames'][0]['items'] if x['mask_runs'] is not None),default=(0,None),key=lambda z:(z[0],-z[1]))
    track=best[1] if best[0]>=.10 else None
    quality={}
    for mode,runs in result.items():
        q=[]
        for v in runs:
            r=v.pop('report');assert r['measured']==ref['measured'],'association changed'
            scores=[];switches=misses=0;last=track
            for f,g in zip(r['frames'][1:],gt[1:]):
                scores.append(score(next((x for x in f['items'] if x['id']==track),None),g,1))
                if not (g==1).any():continue
                matches=[(score(x,g,1)['j'],x['id']) for x in f['items'] if x['mask_runs'] is not None]
                matched=max(matches,default=(0,None),key=lambda z:(z[0],-z[1]))
                if matched[0]<.5:misses+=1;continue
                switches+=int(last is not None and last!=matched[1]);last=matched[1]
            q.append(dict(**{k:float(np.mean([s[k] for s in scores])) for k in ('dice','j','boundary_f')},coverage=sum(s['j']>0 for s in scores)/len(scores),switches=switches,misses=misses,**v,audit=r['audit']))
        quality[mode]=q
    nonregression=all(b[k]>=a[k]-1e-12 for a,b in zip(quality['reference'],quality['recent']) for k in ('dice','j','boundary_f','coverage')) and all(b[k]<=a[k] for a,b in zip(quality['reference'],quality['recent']) for k in ('switches','misses'))
    speedup=float(np.median([v['host_ms'] for v in quality['reference']])/np.median([v['host_ms'] for v in quality['recent']]))
    return dict(scene=name,track=track,first_mapping_iou=best[0],annotation_sha256=[hashlib.sha256(g.tobytes()).hexdigest() for g in gt],quality=quality,diagnostic=diagnostic,shared_preparation_ms=prep_ms,nonregression=nonregression,host_speedup=speedup,scope='fixed 12-frame excerpt, CPU; target 1 class-person policy; no full editor timing')
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
    a=p.parse_args();a.exe=str(Path(a.exe).resolve());assert sha(a.sam)==a.sam_sha
    det=OrtDetector(a.model,a.sha,threads=2);model=sam_model(a.sam)
    out=dict(cases=[],scope='paired recent-surface experimental candidate; independent annotations after inference; no production promotion')
    with tempfile.TemporaryDirectory() as td:
        for name in ('dance-twirl','parkour','bmx-trees'):
            out['cases'].append(evaluate(a,Path(td),name,det,model))
            Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps(out['cases'][-1]),flush=True)
    out['quality_gate']=all(c['track'] is not None and c['nonregression'] and min(v['coverage'] for v in c['quality']['recent'])>=.9 for c in out['cases'])
    out['encoder_gain']=any(sum(v['embeddings'] for v in c['quality']['recent'])<sum(v['embeddings'] for v in c['quality']['reference']) for c in out['cases'])
    out['qualified']=out['quality_gate'] and out['encoder_gain'] and all(c['host_speedup']>=1 for c in out['cases'])
    Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps({k:v for k,v in out.items() if k!='cases'}),flush=True)
    if not out['qualified']:raise SystemExit('candidate unqualified; preserve R6 default')
if __name__=='__main__':main()
