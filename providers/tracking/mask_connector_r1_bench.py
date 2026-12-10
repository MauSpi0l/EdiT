"""Input 1 connector acceptance on actual decoded video.
Paired providers use identical source, detections, R8 identity profile and
native scheduling. Agreement is NOT independently annotated pixel accuracy.
"""
import argparse,json,tempfile,time
from pathlib import Path
import numpy as np
from mask_t10_bench import native,digest,load,OrtDetector,appearance,regional,Replay,process,bind_candidates,sam_model,sha,requested_candidates,ContextSafeProvider,expand,synthetic
from mask_t12_bench import stable

def compare_all(a,b,w,h):
    refs=returned=extra=0;total=0.
    for x,y in zip(a['frames'],b['frames']):
        assert x['frame']==y['frame']
        p={v['id']:v for v in x['items'] if v['mask_runs'] is not None}
        q={v['id']:v for v in y['items'] if v['mask_runs'] is not None}
        refs+=len(p);returned+=len(p.keys()&q.keys());extra+=len(q.keys()-p.keys())
        for k in p.keys()&q.keys():
            u,v=expand(p[k],w,h),expand(q[k],w,h)
            total+=float(np.logical_and(u,v).sum()/max(1,np.logical_or(u,v).sum()))
    return dict(reference=refs,returned=returned,missing=refs-returned,extra=extra,penalized_iou=total/max(1,refs))

def real(a,root):
    planes,identity,input_ms=load(a.exe,a.source,a.count)
    det=OrtDetector(a.model,a.sha,threads=2)
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
    model=sam_model(a.sam);rows=[];reports=[]
    for meta,rgb in planes:
        raw=det.detect(rgb,meta['analysis_raster_sha256'],threshold=.10);reports.append(raw)
        rows.append(dict(frame=meta['frame'],detections=[dict(d,appearance=appearance(rgb,d['bbox']),regions=regional(rgb,d['bbox'])) for d in raw['regions'] if d['class_id']==0]))
    # Same pinned weights warmed once; paired order rotates to reduce order bias.
    rgb=planes[0][1];process(rgb,[],[],Replay(det,rgb,reports[0]),None,{'class_id':0},model,'balanced')
    results=[]
    for pair,order in enumerate([('historical','requested','context_safe','quality'),('quality','context_safe','requested','historical')]):
        measured={}
        for mode in order:
            stats=[];t0=time.perf_counter();safe=ContextSafeProvider(det,model,0)
            def provider(i,req):
                rgb=planes[i][1]
                if mode=='requested':
                    cs,st=requested_candidates(rgb,req,rows[i]['detections'],reports[i]['regions'],det,model,0)
                    assert st['prompts']==len(req)
                elif mode=='context_safe':
                    cs,st=safe.get(rgb,req,rows[i]['detections'],reports[i])
                else:
                    r=process(rgb,[],[],Replay(det,rgb,reports[i]),None,{'class_id':0},model,'balanced')
                    cs=bind_candidates(r,rows[i]['detections'],rgb.shape[1],rgb.shape[0]);st=r['stats']
                stats.append(st);return cs
            report,_,wall=native(a.exe,identity,planes,rows,provider,root,f'{pair}-{mode}',exact_reuse=True,exact_hold=True,association='partition_parallel',quality=mode=='quality')
            measured[mode]=(report,dict(wall_ms=wall,observed_ms=(time.perf_counter()-t0)*1000,audit=report['audit'],prompts=sum(x['prompts'] for x in stats),embeddings=sum(x['image_embeddings'] for x in stats)))
        h,w=planes[0][1].shape[:2];x,p=measured['historical'];y,q=measured['requested']
        assert x['measured']==y['measured'] and x['raster_sha256']==y['raster_sha256']
        agreement=compare_all(x,y,w,h)
        safe_report,safe_stats=measured['context_safe'];assert safe_report['frames']==x['frames'] and safe_report['measured']==x['measured'],'context-safe changed historical decisions'
        safe_agreement=compare_all(x,safe_report,w,h)
        z,k=measured['quality'];assert x['measured']==z['measured'] and x['raster_sha256']==z['raster_sha256']
        assert x['audit']['provider_calls']==z['audit']['provider_calls'] and x['audit']['requested']==z['audit']['requested']
        qa=compare_all(x,z,w,h);assert qa['missing']==0 and qa['penalized_iou']>=1.-1e-12,'quality pass changed accepted binary masks'
        qlog={key:value for key,value in z['quality'].items() if key!='alpha'}
        qlog['alpha_receipts']=len(z['quality']['alpha'])
        for receipt in z['quality']['alpha']:
            alpha=np.asarray(receipt['alpha16'],dtype='<u2');assert alpha.size==w*h and digest(alpha)==receipt['alpha_sha256']
        
        assert agreement['reference']>0,'empty real reference'
        results.append(dict(order=order,historical=p,requested=q,context_safe=safe_stats,context_safe_agreement=safe_agreement,context_safe_exact_parity=True,quality=k,quality_agreement=qa,quality_audit=qlog,agreement=agreement,measured_identity_parity=True))
    return dict(source_sha256=identity,input_ms=input_ms,frames=len(planes),pairs=results,scope='provider agreement, not independent mask GT; rendering not timed')

def main():
    p=argparse.ArgumentParser()
    for k in ('exe','source','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--count',type=int,default=12);a=p.parse_args();a.exe=str(Path(a.exe).resolve())
    with tempfile.TemporaryDirectory() as td:
        root=Path(td);out=dict(synthetic=synthetic(a.exe,root),exact_reuse=stable(a.exe,root),real=real(a,root))
        Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps(out))
if __name__=='__main__':main()
