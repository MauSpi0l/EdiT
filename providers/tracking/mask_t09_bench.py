"""T09 bridge: same Nano detection stream, R21 accepted masks, Rust identity
binding and propagation. No inference on annotations; no recursive seeds."""
import argparse,hashlib,json,subprocess,tempfile,time
from pathlib import Path
import numpy as np
import cv2 as cv
from track_t03_bench import load
from ort_detector import OrtDetector
from track_video_t01 import appearance
from temporal_sandwich_t03 import regional
from consolidated_r21 import process
from learned_provider import sam_model
from yolox_provider import sha
from small_regions import iou
def digest(a):return hashlib.sha256(a.tobytes()).hexdigest()
class Replay:
    def __init__(self,det,rgb,report):self.det=det;self.rgb=rgb;self.report=report;self.hits=0;self.extra=0
    def detect(self,rgb,pixel_sha=None,threshold=.25):
        h=digest(rgb)
        if pixel_sha is not None and h!=pixel_sha:raise ValueError('pixel identity')
        if h==self.report['pixel_sha256'] and np.array_equal(rgb,self.rgb) and threshold>=.10:
            self.hits+=1
            return dict(self.report,regions=[x for x in self.report['regions'] if x['confidence']>=threshold],ms=0.)
        self.extra+=1;return self.det.detect(rgb,pixel_sha,threshold)
def decode_mask(q,w,h):
    raw=bytes.fromhex(q['mask_png_hex'])
    if len(raw)>256*1024 or hashlib.sha256(raw).hexdigest()!=q['mask_sha256']:raise ValueError('PNG identity')
    m=cv.imdecode(np.frombuffer(raw,np.uint8),cv.IMREAD_GRAYSCALE)
    if m is None or m.shape!=(h,w) or not np.isin(m,[0,255]).all():raise ValueError('binary mask')
    m=np.ascontiguousarray(m//255)
    if int(m.sum())!=q['area']:raise ValueError('mask area')
    return m
def bind_candidates(result,ds,w,h):
    out=[];used=set()
    for q in result['accepted']:
        b=q['prompt_bbox']
        matches=[j for j,d in enumerate(ds) if max(abs(a-z) for a,z in zip(b,d['bbox']))<=1e-12]
        if len(matches)!=1 or matches[0] in used:continue
        j=matches[0];used.add(j);m=decode_mask(q,w,h)
        out.append((dict(detection_index=j,mask_sha256=digest(m)),m))
    return out
def execute(exe,identity,planes,rows,candidates,root,tag,cooperative=False):
    h,w=planes[0][1].shape[:2];p=root/(tag+'.rgb');q=root/(tag+'.json');o=root/(tag+'-out.json')
    frames=[]
    with p.open('wb') as f:
        for (meta,rgb),cs in zip(planes,candidates):
            if rgb.shape!=(h,w,3) or digest(rgb)!=meta['analysis_raster_sha256']:raise ValueError('raster identity')
            f.write(rgb.tobytes())
            for _,m in cs:f.write(m.tobytes())
            frames.append(dict(frame=meta['frame'],pixel_sha256=digest(rgb),masks=[c for c,_ in cs],proposals=[x['bbox'] for x in meta.get('ranked_regions',[])][:32]))
    q.write_text(json.dumps(dict(tracking=dict(source_sha256=identity,frames=rows,directional=True,multidirectional=True),width=w,height=h,frames=frames,cooperative=cooperative),allow_nan=False))
    subprocess.run([exe,'multi-track-masks',str(q),str(p),str(o)],check=True,timeout=120)
    r=json.loads(o.read_text())
    assert r['source_sha256']==identity and not r['applied']
    for row,measured in zip(r['frames'],r['measured']):
        assert row['frame']==measured['frame']
        for item in row['items']:
            if item['state']=='semantic_anchor':
                assert item['anchor_frame']==row['frame']
                assert any(x['id']==item['id'] and x['detection_index']==item['measured_index'] for x in measured['observations'])
            else:assert item['anchor_frame']<row['frame']
    return r,p,q
def synthetic(exe,root):
    rng=np.random.default_rng(12);w=h=96;patch=rng.integers(30,256,(48,48,3),np.uint8);planes=[];rows=[];cs=[];truth=[]
    for i in range(7):
        x=18+i;y=20;a=np.zeros((h,w,3),np.uint8);a[y:y+48,x:x+48]=patch
        b=[x/w,y/h,48/w,48/h];m=np.zeros((h,w),np.uint8);m[y:y+48,x:x+48]=1
        # Missing detector at frame 2; new seed only frame 0.
        planes.append((dict(frame=i,analysis_raster_sha256=digest(a),ranked_regions=[dict(bbox=b)]),a))
        rows.append(dict(frame=i,detections=[] if i==2 else [dict(bbox=b,class_id=0,confidence=.9)]))
        cs.append([(dict(detection_index=0,mask_sha256=digest(m)),m)] if i==0 else []);truth.append(m)
    r,p,q=execute(exe,'a'*64,planes,rows,cs,root,'synthetic')
    assert r['audit']['bound']==1 and r['audit']['propagated']==4 and r['audit']['missing_measurement']==1 and r['audit']['expired']==1,r['audit']
    for i in range(5):
        item=r['frames'][i]['items'][0];m=np.zeros(w*h,np.uint8)
        for a,n in item['mask_runs']:m[a:a+n]=1
        assert np.array_equal(m.reshape(h,w),truth[i])
    with p.open('r+b') as f:
        f.seek(w*h*3);v=f.read(1);f.seek(w*h*3);f.write(bytes([v[0]^1]))
    bad=root/'bad.json';z=subprocess.run([exe,'multi-track-masks',str(q),str(p),str(bad)],capture_output=True,text=True,timeout=120)
    assert z.returncode!=0 and not bad.exists() and 'mask hash' in z.stderr
    # Without independent spatial support the absent detection is not emitted.
    no_rosi=[(dict(meta,ranked_regions=[]),rgb) for meta,rgb in planes]
    neg,_,_=execute(exe,'a'*64,no_rosi,rows,cs,root,'no_rosi')
    assert neg['audit']['missing_measurement']==0 and neg['audit']['propagated']==3
    cut=[dict(v,cut=i==2) for i,v in enumerate(rows)]
    reset,_,_=execute(exe,'a'*64,planes,cut,cs,root,'cut')
    assert not reset['frames'][2]['items'] and all(not v['items'] for v in reset['frames'][2:])
    badmask=np.zeros_like(truth[0]);badmask[:12,:12]=1
    wrong,_,_=execute(exe,'a'*64,planes,rows,[[(dict(detection_index=0,mask_sha256=digest(badmask)),badmask)]]+[[] for _ in cs[1:]],root,'wrong_extent')
    assert wrong['audit']['bound']==0 and wrong['audit']['rejected']==1
    return dict(audit=r['audit'],exact_masks=5,mask_tamper_rejected=True,no_rosi_missing=neg['audit']['missing_measurement'],cut_reset=True,wrong_extent_rejected=True)
def real(a,root):
    planes,identity,input_ms=load(a.exe,a.source,a.count)
    det=OrtDetector(a.model,a.sha,threads=2)
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
    sam=sam_model(a.sam);rows=[];candidates=[];all_candidates=[];calls=hits=extra=accepted=0;mask_ms=0.;full_mask_ms=0.;anchor_extra=0;anchor_hits=0;anchor_accepted=0;embeddings=0;anchor_embeddings=0
    for i,(meta,rgb) in enumerate(planes):
        raw=det.detect(rgb,meta['analysis_raster_sha256'],threshold=.10);calls+=1
        ds=[dict(d,appearance=appearance(rgb,d['bbox']),regions=regional(rgb,d['bbox'])) for d in raw['regions'] if d['class_id']==0]
        rows.append(dict(frame=meta['frame'],detections=ds));c=[]
        if i%a.stride==0 or a.audit_full:
            replay=Replay(det,rgb,raw);t=time.perf_counter()
            result=process(rgb,[],[],replay,None,{'class_id':0},sam,'balanced')
            elapsed=(time.perf_counter()-t)*1000;full_mask_ms+=elapsed;hits+=replay.hits;extra+=replay.extra;embeddings+=result['stats']['image_embeddings']
            accepted+=len(result['accepted']);c=bind_candidates(result,ds,rgb.shape[1],rgb.shape[0])
        all_candidates.append(c)
        if i%a.stride==0:
            mask_ms+=elapsed;anchor_hits+=replay.hits;anchor_extra+=replay.extra;anchor_accepted+=len(result['accepted']);anchor_embeddings+=result['stats']['image_embeddings'];candidates.append(c)
        else:candidates.append([])
    r,_,_=execute(a.exe,identity,planes,rows,candidates,root,'real')
    comparison=None
    if a.audit_full:
        full,_,_=execute(a.exe,identity,planes,rows,all_candidates,root,'full')
        def expand(item):
            if item['mask_runs'] is None:return None
            m=np.zeros(planes[0][1].shape[0]*planes[0][1].shape[1],np.uint8)
            for j,n in item['mask_runs']:m[j:j+n]=1
            return m
        scores=[];missing=0;reference=0
        for x,y in zip(full['frames'],r['frames']):
            if x['frame']%a.stride==0:continue
            for item in x['items']:
                if item['state']!='semantic_anchor':continue
                reference+=1;z=next((v for v in y['items'] if v['id']==item['id']),None)
                if z is None or z['mask_runs'] is None:missing+=1;continue
                u,v=expand(item),expand(z);scores.append(float(np.logical_and(u,v).sum()/max(1,np.logical_or(u,v).sum())))
        comparison=dict(reference_masks=reference,compared=len(scores),missing=missing,mean_iou=float(np.mean(scores)) if scores else 0.,coverage_penalized_iou=sum(scores)/max(1,reference),full_embeddings=embeddings,sparse_embeddings=anchor_embeddings,full_mask_stage_ms=full_mask_ms,sparse_mask_stage_ms=mask_ms,scope='R21 per-frame mask agreement, not ground truth; sparse times are subset of full run')
    return dict(source_sha256=identity,frames=len(planes),input_ms=input_ms,original_detector_calls=calls,reused_detector_calls=anchor_hits,masked_verification_calls=anchor_extra,r21_accepted=anchor_accepted,matched_prompts=sum(map(len,candidates)),mask_ms=mask_ms,audit=r['audit'],comparison=comparison)
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','output'):p.add_argument('--'+k,required=True)
    for k in ('source','model','sha','sam','sam-sha'):p.add_argument('--'+k)
    p.add_argument('--audit-full',action='store_true');p.add_argument('--count',type=int,default=12);p.add_argument('--stride',type=int,default=4);a=p.parse_args();a.exe=str(Path(a.exe).resolve())
    if not 1<=a.count<=120 or not 1<=a.stride<=4:raise ValueError('budget')
    with tempfile.TemporaryDirectory() as td:
        r=dict(scope='synthetic exact masks and unannotated actual video R21 smoke; not independent segmentation accuracy',synthetic=synthetic(a.exe,Path(td)))
        if a.source:r['real']=real(a,Path(td))
        Path(a.output).write_text(json.dumps(r,indent=2));print(json.dumps(r))
if __name__=='__main__':main()
