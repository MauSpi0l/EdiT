"""Independent stage audit for BMX Trees, fixed target/class pairs after R1 diagnosis.
No annotation enters the provider, association, or mask generation path.
The diagnosed sequence is NOT an untouched holdout. Replays isolate native association
and binding; replay latency is NOT live end-to-end latency."""
import argparse,hashlib,json,tempfile,time
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,sam_model,sha,expand
from mask_t09_bench import Replay,process,bind_candidates,decode_mask
from mask_davis_r3_bench import metrics

def box_iou(a,b):
    x,y,w,h=a;u,v,p,q=b
    z=max(0,min(x+w,u+p)-max(x,u))*max(0,min(y+h,v+q)-max(y,v))
    return float(z/max(1e-12,w*h+p*q-z))
def best(values,key):
    return max(values,key=key,default=None)
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
    a=p.parse_args();a.exe=str(Path(a.exe).resolve());assert sha(a.sam)==a.sam_sha
    det=OrtDetector(a.model,a.sha,threads=2);model=sam_model(a.sam)
    base=Path(a.root);name='bmx-trees';paths=sorted((base/'JPEGImages'/'480p'/name).glob('*.jpg'))[:12]
    if len(paths)!=12:raise ValueError('fixed excerpt')
    planes=[];raw=[];source=hashlib.sha256();detect_ms=[];start=time.perf_counter()
    for i,path in enumerate(paths):
        data=path.read_bytes();source.update(len(data).to_bytes(8,'little'));source.update(data)
        im=cv.imread(str(path));h,w=im.shape[:2];scale=192/max(h,w);w,h=round(w*scale),round(h*scale)
        rgb=cv.cvtColor(cv.resize(im,(w,h),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB);key=digest(rgb)
        t=time.perf_counter();raw.append(det.detect(rgb,key,threshold=.10));detect_ms.append((time.perf_counter()-t)*1000)
        planes.append((dict(frame=i,analysis_raster_sha256=key,ranked_regions=[]),rgb))
    prep_ms=(time.perf_counter()-start)*1000;source=source.hexdigest()
    # Fixed semantic requests, no inference conditioned on annotations.
    prepared={};runs={}
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        for class_id in (0,1):
            rows=[];candidates=[];receipts=[];raw_masks=[]
            for i,((meta,rgb),report) in enumerate(zip(planes,raw)):
                ds=[dict(d,appearance=appearance(rgb,d['bbox']),regions=regional(rgb,d['bbox'])) for d in report['regions'] if d['class_id']==class_id]
                rows.append(dict(frame=i,detections=ds))
                t=time.perf_counter();q=process(rgb,[],[],Replay(det,rgb,report),None,{'class_id':class_id},model,'balanced')
                bound=bind_candidates(q,ds,w,h);elapsed=(time.perf_counter()-t)*1000
                candidates.append(bound)
                rr=[];mm={}
                for state in ('accepted','review'):
                    for c in q[state]:
                        ix=[j for j,d in enumerate(ds) if max(abs(x-y) for x,y in zip(c['prompt_bbox'],d['bbox']))<=1e-12]
                        entry=dict(state=state,prompt=c['prompt'],indices=ix,mask_sha256=c['mask_sha256'],semantic_score=c.get('semantic_score'),masked_evidence=c.get('masked_evidence'),bbox=c['bbox'])
                        rr.append(entry)
                        if len(ix)==1:mm.setdefault(ix[0],[]).append((entry,decode_mask(c,w,h)))
                raw_masks.append(mm)
                receipts.append(dict(frame=i,raster_sha256=meta['analysis_raster_sha256'],detections=ds,provider_candidates=rr,bound_indices=[v['detection_index'] for v,_ in bound],stats=q['stats'],provider_ms=elapsed))
            prepared[class_id]=(rows,candidates,receipts,raw_masks)
            for mode in ('partition_parallel','history','baseline'):
                def provider(i,req):return candidates[i]
                t=time.perf_counter();r,seen,ms=native(a.exe,source,planes,rows,provider,root,f'{class_id}-{mode}',exact_reuse=True,exact_hold=True,association=mode)
                runs[class_id,mode]=(r,dict(replay_host_ms=(time.perf_counter()-t)*1000,replay_protocol_ms=ms,requested_frames=sorted(seen)))
    # Ground truth is opened only after all three stages finish in all modes.
    gt=[np.asarray(Image.open(base/'Annotations'/'480p'/name/(x.stem+'.png'))) for x in paths]
    if any(g.ndim!=2 for g in gt):raise ValueError('palette labels required')
    def score(m,g,label):
        if m is None:m=np.zeros((h,w),np.uint8)
        return metrics(g==label,cv.resize(m,(g.shape[1],g.shape[0]),interpolation=cv.INTER_NEAREST).astype(bool),g!=255)
    result=dict(schema=1,scene=name,scope='post-diagnostic class correction and isolated association replay; no untouched holdout or production speed claim',source_sha256=source,annotation_sha256=[hashlib.sha256(g.tobytes()).hexdigest() for g in gt],model_sha256=a.sha,sam_sha256=a.sam_sha,preparation_ms=prep_ms,detector_wall_ms=detect_ms,targets=[])
    for class_id,label in ((0,1),(1,1),(0,2)):
        rows,cs,receipts,raw_masks=prepared[class_id];target=dict(class_id=class_id,label=label,provider_receipts=receipts,profiles={})
        for mode in ('partition_parallel','history','baseline'):
            r,timing=runs[class_id,mode];records=[];last=None;switches=0;fixed=None
            for i,(g,row,mr,fr) in enumerate(zip(gt,rows,r['measured'],r['frames'])):
                y,x=np.nonzero(g==label)
                if not len(x):continue
                hh,ww=g.shape;box=[float(x.min()/ww),float(y.min()/hh),float((x.max()-x.min()+1)/ww),float((y.max()-y.min()+1)/hh)]
                ix=best(range(len(row['detections'])),lambda j:box_iou(box,row['detections'][j]['bbox']))
                di=box_iou(box,row['detections'][ix]['bbox']) if ix is not None else 0.
                det_ok=di>=.5
                obs=next((o for o in mr['observations'] if o['detection_index']==ix),None) if det_ok else None
                # Association is checked on the very same detection index, not another overlapping box.
                assoc_ok=obs is not None
                if obs is not None:
                    if last is not None and obs['id']!=last:switches+=1
                    last=obs['id']
                    if i==0:fixed=obs['id']
                pp=raw_masks[i].get(ix,[]) if det_ok else []
                raw_score=max((score(m,g,label)['j'] for _,m in pp),default=0.)
                bound=next((m for v,m in cs[i] if v['detection_index']==ix),None) if det_ok else None
                provider_score=score(bound,g,label)['j']
                item=next((v for v in fr['items'] if obs is not None and v['id']==obs['id']),None)
                final=score(expand(item,w,h),g,label)
                fixed_item=next((v for v in fr['items'] if v['id']==fixed),None) if fixed is not None else None
                fixed_score=score(expand(fixed_item,w,h),g,label)
                reason='detection_miss' if not det_ok else 'association_unbound' if not assoc_ok else 'final_mask_ok' if final['j']>=.5 else 'no_usable_decoder_candidate' if raw_score<.5 else 'semantic_or_prompt_binding_loss' if provider_score<.5 else 'native_publication_or_propagation_loss'
                records.append(dict(frame=i,ground_truth_bbox=box,selected_detection_index=ix,selected_detection_confidence=row['detections'][ix]['confidence'] if ix is not None else None,detector_iou=di,detection_ok=det_ok,associated_id=obs['id'] if obs else None,association_ok=assoc_ok,raw_candidate_iou=raw_score,provider_bound_iou=provider_score,final_mask=final,fixed_identity_mask=fixed_score,final_state=item['state'] if item else None,reason=reason))
            stats=dict(frames=len(records),detection_hits=sum(v['detection_ok'] for v in records),association_hits=sum(v['association_ok'] for v in records),decoder_hits=sum(v['raw_candidate_iou']>=.5 for v in records),provider_hits=sum(v['provider_bound_iou']>=.5 for v in records),final_hits=sum(v['final_mask']['j']>=.5 for v in records),fixed_identity_hits=sum(v['fixed_identity_mask']['j']>=.5 for v in records),detection_identity_switches=switches,fixed_id=fixed,mean_fixed_dice=float(np.mean([v['fixed_identity_mask']['dice'] for v in records[1:]])),mean_fixed_boundary=float(np.mean([v['fixed_identity_mask']['boundary_f'] for v in records[1:]])),**timing)
            target['profiles'][mode]=dict(summary=stats,frames=records,native_audit=r['audit'])
        result['targets'].append(target)
    Path(a.output).write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps([dict(class_id=t['class_id'],label=t['label'],profiles={k:v['summary'] for k,v in t['profiles'].items()}) for t in result['targets']]),flush=True)
if __name__=='__main__':main()
