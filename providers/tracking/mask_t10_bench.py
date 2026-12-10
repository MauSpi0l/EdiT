"""Adaptive provider bridge. Python retains R21/SAM and PNG decoding;
Rust alone decides when to ask, and owns identity/propagation/uncertainty.
Paired reference uses identical detector measurements and cached actual R21
responses. No annotations used to schedule real video."""
import argparse,json,subprocess,tempfile,time
from pathlib import Path
import numpy as np
from mask_t09_bench import (digest,Replay,bind_candidates,execute,load,OrtDetector,appearance,regional,process,sam_model,sha)
def native(exe,identity,planes,rows,provider,root,tag,exact_reuse=False,exact_hold=False,association=None,quality=False):
    h,w=planes[0][1].shape[:2];q=root/(tag+'.json');p=root/(tag+'.rgb');o=root/(tag+'-out.json')
    frames=[];lookup={}
    with p.open('wb') as f:
        for i,(meta,rgb) in enumerate(planes):
            if digest(rgb)!=meta['analysis_raster_sha256'] or rgb.shape!=(h,w,3):raise ValueError('raster')
            f.write(rgb.tobytes());lookup[meta['frame']]=i
            frames.append(dict(frame=meta['frame'],pixel_sha256=digest(rgb),proposals=[v['bbox'] for v in meta.get('ranked_regions',[])][:32]))
    q.write_text(json.dumps(dict(tracking=dict(source_sha256=identity,frames=rows,directional=True,multidirectional=True),width=w,height=h,frames=frames,exact_reuse=exact_reuse,exact_hold=exact_hold,association=association,quality=quality),allow_nan=False))
    t=time.perf_counter()
    with subprocess.Popen([exe,'multi-track-adaptive-masks',str(q),str(p),str(o)],stdin=subprocess.PIPE,stdout=subprocess.PIPE) as child:
        seen=set()
        try:
            for line in child.stdout:
                req=json.loads(line);i=lookup[req['frame']]
                assert i not in seen and 1<=len(req['requested'])<=8
                seen.add(i);requested={v['detection_index'] for v in req['requested']}
                # Legacy full-frame providers may produce more masks; send only requested bindings.
                cs=[(v,m) for v,m in provider(i,req['requested']) if v['detection_index'] in requested]
                child.stdin.write((json.dumps(dict(frame=req['frame'],masks=[v for v,_ in cs]))+'\n').encode())
                for _,m in cs:child.stdin.write(m.tobytes())
                child.stdin.flush()
            child.stdin.close()
            if child.wait(timeout=120)!=0:raise RuntimeError('native adaptive host failed')
        except BaseException:
            child.kill();raise
    r=json.loads(o.read_text());assert r['source_sha256']==identity and not r['applied'] and r['audit']['provider_calls']==len(seen)
    return r,seen,(time.perf_counter()-t)*1000
def requested_candidates(rgb,req,detections,semantic,det,model,class_id):
    """Bounded R19/R21 connector: one embedding and at most one masked
    detector evaluation for explicitly requested measurement indices.
    Returned masks retain exact detector indices and original R21 gates.
    """
    from semantic_masks_r19 import gather,choose,verify_masked
    from consolidated_r21 import partition
    indices=[v['detection_index'] for v in req]
    if not 1<=len(indices)<=8 or len(set(indices))!=len(indices) or any(not 0<=j<len(detections) or detections[j]['class_id']!=class_id for j in indices):raise ValueError('invalid requested prompt binding')
    prompts=[detections[j] for j in indices]
    raw,stats=gather(rgb,{'regions':prompts},model,'lazy',max_prompts=len(prompts))
    candidates,_=choose(raw,semantic,class_id)
    evidence,stats['masked_ms']=verify_masked(rgb,candidates,det,class_id)
    accepted,_=partition(candidates,'balanced',evidence);stats['masked_calls']=int(bool(candidates))
    result=[]
    for q in accepted:
        j=indices[q['prompt']];m=np.ascontiguousarray(q['mask'],dtype=np.uint8)
        result.append((dict(detection_index=j,mask_sha256=digest(m)),m))
    stats['accepted']=len(result)
    return result,stats

class ContextSafeProvider:
    """Keep R21's entire semantic union: selecting prompts earlier changes
    the verification image. Only transport requested masks. Exact-raster
    reuse requires matching detections and class; bounded four-entry LRU.
    """
    def __init__(self,det,model,class_id,decoder_batch=1):
        from collections import OrderedDict
        self.det,self.model,self.class_id=det,model,class_id;self.decoder_batch=decoder_batch
        self.cache=OrderedDict()
    def get(self,rgb,req,rows,raw):
        import hashlib
        # Ordered detections are part of the binding, not just image identity.
        fingerprint=hashlib.sha256(json.dumps(dict(rows=rows,semantic=raw['regions'],class_id=self.class_id),sort_keys=True,separators=(',',':'),allow_nan=False).encode()).hexdigest()
        key=(digest(rgb),fingerprint)
        if key in self.cache:
            self.cache.move_to_end(key);cs=self.cache[key]
            stats=dict(prompts=0,image_embeddings=0,masked_calls=0,decoder_calls=0,exact_cache_hit=True)
        else:
            report=process(rgb,[],[],Replay(self.det,rgb,raw),None,{'class_id':self.class_id},self.model,'balanced',decoder_batch=self.decoder_batch)
            cs=bind_candidates(report,rows,rgb.shape[1],rgb.shape[0])
            stats=dict(report['stats'],exact_cache_hit=False)
            self.cache[key]=cs
            if len(self.cache)>4:self.cache.popitem(last=False)
        requested={v['detection_index'] for v in req}
        result=[(v,m) for v,m in cs if v['detection_index'] in requested]
        returned={v['detection_index'] for v,_ in result}
        stats.update(requested_indices=sorted(requested),returned_indices=sorted(returned),unbound_indices=sorted(requested-returned))
        return result,stats

def expand(item,w,h):
    if item is None or item['mask_runs'] is None:return None
    m=np.zeros(w*h,np.uint8)
    for j,n in item['mask_runs']:m[j:j+n]=1
    return m.reshape(h,w)
def compare(reference,test,w,h):
    scores=[];count=0;extra=0
    for a,b in zip(reference,test):
        truth={v['id']:v for v in a['items'] if v['state']=='semantic_anchor'}
        got={v['id']:v for v in b['items'] if v['mask_runs'] is not None}
        extra+=len(got.keys()-truth.keys())
        for k,v in truth.items():
            count+=1
            if k in got:
                x,y=expand(v,w,h),expand(got[k],w,h);scores.append(float(np.logical_and(x,y).sum()/max(1,np.logical_or(x,y).sum())))
    return dict(reference=count,returned=len(scores),missing=count-len(scores),extra_without_reference=extra,mean_iou=float(np.mean(scores)) if scores else 0.,coverage_penalized_iou=sum(scores)/max(1,count))
def synthetic(exe,root):
    rng=np.random.default_rng(12);w=h=96;patch=rng.integers(30,256,(48,48,3),np.uint8);planes=[];rows=[];truth=[]
    for i in range(10):
        x=18+i;y=20;a=np.zeros((h,w,3),np.uint8);a[y:y+48,x:x+48]=patch
        b=[x/w,y/h,48/w,48/h];m=np.zeros((h,w),np.uint8);m[y:y+48,x:x+48]=1
        planes.append((dict(frame=i,analysis_raster_sha256=digest(a),ranked_regions=[dict(bbox=b)]),a))
        rows.append(dict(frame=i,detections=[] if i==2 else [dict(bbox=b,class_id=0,confidence=.9)]));truth.append(m)
    def provider(i,req):return [(dict(detection_index=0,mask_sha256=digest(truth[i])),truth[i])] if rows[i]['detections'] else []
    r,seen,ms=native(exe,'a'*64,planes,rows,provider,root,'stable')
    scores=[]
    for i,f in enumerate(r['frames']):
        item=next((v for v in f['items'] if v['mask_runs'] is not None),None)
        if item is not None:
            m=expand(item,w,h);scores.append(float(np.logical_and(m,truth[i]).sum()/np.logical_or(m,truth[i]).sum()))
    assert len(scores)==10 and min(scores)>=.99 and 1<len(seen)<10 and r['audit']['missing_measurement']==1,r['audit']
    return dict(audit=r['audit'],provider_frames=sorted(seen),mask_iou=float(np.mean(scores)),coverage=len(scores),process_ms=ms)
def real(a,root):
    planes,identity,input_ms=load(a.exe,a.source,a.count);det=OrtDetector(a.model,a.sha,threads=2)
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
    model=sam_model(a.sam);rows=[];reports=[];cache={};cost={};emb={};hits={};extra={}
    for meta,rgb in planes:
        raw=det.detect(rgb,meta['analysis_raster_sha256'],threshold=.10);reports.append(raw)
        rows.append(dict(frame=meta['frame'],detections=[dict(d,appearance=appearance(rgb,d['bbox']),regions=regional(rgb,d['bbox'])) for d in raw['regions'] if d['class_id']==0]))
    def provider(i,req):
        if i not in cache:
            rgb=planes[i][1];replay=Replay(det,rgb,reports[i]);t=time.perf_counter();r=process(rgb,[],[],replay,None,{'class_id':0},model,'balanced')
            cost[i]=(time.perf_counter()-t)*1000;emb[i]=r['stats']['image_embeddings'];hits[i]=replay.hits;extra[i]=replay.extra
            cache[i]=bind_candidates(r,rows[i]['detections'],rgb.shape[1],rgb.shape[0])
        return cache[i]
    adaptive,seen,wall=native(a.exe,identity,planes,rows,provider,root,'adaptive')
    all_candidates=[provider(i,[]) for i in range(len(planes))]
    full,_,_=execute(a.exe,identity,planes,rows,all_candidates,root,'reference')
    fixed,_,_=execute(a.exe,identity,planes,rows,[v if i%4==0 else [] for i,v in enumerate(all_candidates)],root,'fixed')
    h,w=planes[0][1].shape[:2]
    return dict(source_sha256=identity,frames=len(planes),input_ms=input_ms,detector_calls=len(planes),adaptive_frames=sorted(seen),adaptive=adaptive['audit'],fixed=fixed['audit'],full=full['audit'],adaptive_agreement=compare(full['frames'],adaptive['frames'],w,h),fixed_agreement=compare(full['frames'],fixed['frames'],w,h),adaptive_embeddings=sum(emb[i] for i in seen),full_embeddings=sum(emb.values()),adaptive_mask_stage_ms=sum(cost[i] for i in seen),full_mask_stage_ms=sum(cost.values()),adaptive_masked_detector_calls=sum(extra[i] for i in seen),adaptive_wall_ms=wall,scope='agreement with R21 masks, not independent GT; full times include cached adaptive provider work, no complete speed claim')
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','output'):p.add_argument('--'+k,required=True)
    for k in ('source','model','sha','sam','sam-sha'):p.add_argument('--'+k)
    p.add_argument('--count',type=int,default=12);a=p.parse_args();a.exe=str(Path(a.exe).resolve())
    with tempfile.TemporaryDirectory() as td:
        root=Path(td);r=dict(scope='adaptive scheduling and synthetic mask recovery; real R21 agreement if supplied',synthetic=synthetic(a.exe,root))
        if a.source:r['real']=real(a,root)
        Path(a.output).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
if __name__=='__main__':main()
