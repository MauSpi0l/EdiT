"""T12 repeated, independent wall-clock measurement of analysis pipeline.
Warm model sessions; each mode decodes and detects again; no shared mask
or raster results across modes. Not editor rendering/export or cold boot."""
import argparse,json,tempfile,time,statistics,subprocess
from pathlib import Path
import numpy as np
from mask_t10_bench import native,compare,digest,load,OrtDetector,appearance,regional,Replay,process,bind_candidates,execute,sam_model,sha
def stable(exe,root):
    rng=np.random.default_rng(11);w=h=96
    a=np.zeros((h,w,3),np.uint8);a[20:68,20:68]=rng.integers(0,256,(48,48,3),np.uint8)
    m=np.zeros((h,w),np.uint8);m[20:68,20:68]=1;b=[20/w,20/h,48/w,48/h]
    planes=[(dict(frame=i,analysis_raster_sha256=digest(a),ranked_regions=[dict(bbox=b)]),a) for i in range(10)]
    rows=[dict(frame=i,detections=[dict(bbox=b,class_id=0,confidence=.9)]) for i in range(10)]
    def provider(i,req):return [(dict(detection_index=0,mask_sha256=digest(m)),m)]
    old,_,_=native(exe,'a'*64,planes,rows,provider,root,'repeat-old')
    new,_,_=native(exe,'a'*64,planes,rows,provider,root,'repeat-new',exact_reuse=True)
    def masks(r):return [[(x['id'],x['mask_runs']) for x in f['items']] for f in r['frames']]
    assert masks(old)==masks(new) and new['audit']['exact_reuses']>0 and new['audit']['patch_tests']==0
    hold,_,_=native(exe,'a'*64,planes,rows,provider,root,'repeat-hold',exact_reuse=True,exact_hold=True)
    assert masks(old)==masks(hold) and hold['audit']['provider_calls']==1 and hold['audit']['exact_holds']==9 and hold['audit']['patch_tests']==0
    cut=[dict(r,cut=i==6) for i,r in enumerate(rows)]
    reset,_,_=native(exe,'a'*64,planes,cut,provider,root,'repeat-cut',exact_reuse=True,exact_hold=True)
    assert reset['audit']['provider_calls']==2 and reset['frames'][6]['items'][0]['state']=='semantic_anchor'
    changed=planes.copy();bimg=a.copy();bimg[0,0,0]=1
    changed[7]=(dict(planes[7][0],analysis_raster_sha256=digest(bimg)),bimg)
    change,_,_=native(exe,'a'*64,changed,rows,provider,root,'repeat-changed',exact_reuse=True,exact_hold=True)
    assert change['frames'][7]['items'][0]['state']=='semantic_anchor'
    return dict(old=old['audit'],new=new['audit'],hold=hold['audit'],mask_parity=True,cut_reset=True,changed_raster_refresh=True)
def run(a,root):
    det=OrtDetector(a.model,a.sha,threads=2)
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
    model=sam_model(a.sam)
    warm,_,_=load(a.exe,a.source,1)
    rgb=warm[0][1];raw=det.detect(rgb,warm[0][0]['analysis_raster_sha256'],threshold=.10)
    process(rgb,[],[],Replay(det,rgb,raw),None,{'class_id':0},model,'balanced')
    def measure(mode,tag):
        start=time.perf_counter()
        planes,identity,input_ms=load(a.exe,a.source,a.count);rows=[];reports=[]
        for meta,rgb in planes:
            raw=det.detect(rgb,meta['analysis_raster_sha256'],threshold=.10);reports.append(raw)
            rows.append(dict(frame=meta['frame'],detections=[dict(d,appearance=appearance(rgb,d['bbox']),regions=regional(rgb,d['bbox'])) for d in raw['regions'] if d['class_id']==0]))
        calls=emb=extra=0;provider_ms=0.
        def provider(i,req):
            nonlocal calls,emb,extra,provider_ms
            t=time.perf_counter();rgb=planes[i][1];replay=Replay(det,rgb,reports[i])
            r=process(rgb,[],[],replay,None,{'class_id':0},model,'balanced')
            cs=bind_candidates(r,rows[i]['detections'],rgb.shape[1],rgb.shape[0])
            calls+=1;emb+=r['stats']['image_embeddings'];extra+=replay.extra;provider_ms+=(time.perf_counter()-t)*1000
            return cs
        if mode=='full':
            r,_,_=execute(a.exe,identity,planes,rows,[provider(i,[]) for i in range(len(planes))],root,tag)
        else:r,_,_=native(a.exe,identity,planes,rows,provider,root,tag,exact_reuse=True,exact_hold=True)
        ms=(time.perf_counter()-start)*1000
        return dict(source_sha256=identity,pixel_sha256=[m['analysis_raster_sha256'] for m,_ in planes],wall_ms=ms,input_ms=input_ms,provider_ms=provider_ms,embeddings=emb,provider_calls=calls,extra_detector_calls=extra,audit=r['audit']),r['frames'],planes[0][1].shape[:2]
    pairs=[]
    for i,order in enumerate([('full','adaptive'),('adaptive','full')]):
        results={mode:measure(mode,f'{i}-{mode}') for mode in order}
        f,fr,shape=results['full'];v,vr,shape2=results['adaptive'];assert shape==shape2 and f['pixel_sha256']==v['pixel_sha256'] and f['source_sha256']==v['source_sha256']
        h,w=shape
        agreement=compare(fr,vr,w,h)
        req=root/f'metric-{i}.json';out=root/f'metric-{i}-out.json';req.write_text(json.dumps(dict(width=w,height=h,reference=fr,candidate=vr)))
        t=time.perf_counter();subprocess.run([a.exe,'tracking','mask-metrics',str(req),str(out)],check=True,timeout=120);metric_ms=(time.perf_counter()-t)*1000
        native_metric=json.loads(out.read_text());assert all(abs(native_metric[k]-v0)<=1e-12 for k,v0 in agreement.items())
        pairs.append(dict(order=order,full=f,adaptive=v,agreement=agreement,native_metric=native_metric,metric_process_ms=metric_ms,speedup=f['wall_ms']/v['wall_ms'],wall_reduction=1-v['wall_ms']/f['wall_ms']))
    return dict(scope='warm source decode through mask report, independent repeated runs, no rendering or model initialization; agreement against R21 not annotated ground truth',frames=a.count,pairs=pairs,median_wall_reduction=statistics.median(p['wall_reduction'] for p in pairs))
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','output'):p.add_argument('--'+k,required=True)
    for k in ('source','model','sha','sam','sam-sha'):p.add_argument('--'+k)
    p.add_argument('--count',type=int,default=12);a=p.parse_args();a.exe=str(Path(a.exe).resolve())
    with tempfile.TemporaryDirectory() as d:
        root=Path(d);r=dict(exact_reuse=stable(a.exe,root))
        if a.source:r['real']=run(a,root)
        Path(a.output).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
if __name__=='__main__':main()
