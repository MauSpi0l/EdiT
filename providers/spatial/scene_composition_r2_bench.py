"""PR017 R2: fixed DAVIS person target ranking audit, no labels in inference.
Uses a single binary mask pipeline per clip and the same exact RGB for native
rank. Target ID 1 is an annotated region, NOT a human aesthetic preference.
"""
import argparse,hashlib,json,subprocess,sys,tempfile,time
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'tracking'))
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,sam_model,sha,ContextSafeProvider
from scene_composition_r1 import run as correlate
from scene_composition_r2 import plan,shelves,propose
from intent_resolution import resolve
from focus_rank_r4 import focus_rank
from small_regions import iou

def evaluate(a,root,name,det,model):
    base=Path(a.root);images=sorted((base/'JPEGImages'/'480p'/name).glob('*.jpg'))[:12]
    if len(images)!=12:raise ValueError('fixed excerpt missing')
    planes=[];rows=[];reports=[];identity=hashlib.sha256();ranks=[]
    bundle=root/(name+'-bundle');bundle.mkdir()
    for i,p in enumerate(images):
        identity.update(p.read_bytes());im=cv.imread(str(p),cv.IMREAD_COLOR)
        if im is None:raise ValueError('decode')
        h,w=im.shape[:2];scale=192/max(h,w);w,h=round(w*scale),round(h*scale)
        rgb=cv.cvtColor(cv.resize(im,(w,h),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB)
        key=digest(rgb);raw=det.detect(rgb,key,threshold=.10);reports.append(raw)
        rows.append(dict(frame=i,detections=[dict(v,appearance=appearance(rgb,v['bbox']),regions=regional(rgb,v['bbox'])) for v in raw['regions'] if v['class_id']==0]))
        ppm=f'P6\n{w} {h}\n255\n'.encode()+rgb.tobytes();path=root/'rank.ppm';path.write_bytes(ppm)
        report=json.loads(subprocess.run([a.exe,'region-rank-ppm',str(path)],capture_output=True,text=True,check=True,timeout=60).stdout)
        assert report['input_a_sha256']==hashlib.sha256(ppm).hexdigest() and report['grid']==[w,h]
        rank=[q['bbox'] for q in report['ranked_regions']];ranks.append(rank)
        planes.append((dict(frame=i,analysis_raster_sha256=key,ranked_regions=[]),rgb))
    source=identity.hexdigest()
    provider=ContextSafeProvider(det,model,0)
    def masks(i,req):return provider.get(planes[i][1],req,rows[i]['detections'],reports[i])[0]
    mr,_,ms=native(a.exe,source,planes,rows,masks,root,name+'-binary',exact_reuse=True,exact_hold=True,association='partition_parallel',quality=False)
    (bundle/'manifest.json').write_text(json.dumps(dict(source_sha256=source,width=w,height=h,raster_sha256=[m['analysis_raster_sha256'] for m,_ in planes],ranked_regions=ranks)))
    (bundle/'frames.rgb').write_bytes(b''.join(v.tobytes() for _,v in planes));mp=bundle/'masks.json';mp.write_text(json.dumps(mr))
    t=time.perf_counter();r=correlate(bundle,mp);r2=plan(r);composition_ms=(time.perf_counter()-t)*1000
    # Verify exact implementation parity using the same objective, not labels.
    pairs=[shelves(f) for f in r['frames'] if f['measured_objects']]
    timings={'bounded':[],'exhaustive':[]}
    for order in (('bounded','exhaustive'),('exhaustive','bounded'),('bounded','exhaustive')):
        for mode in order:
            t=time.perf_counter()
            for n,e in pairs:
                q=propose(n,e) if mode=='bounded' else resolve(n,[],extra=e)
            timings[mode].append((time.perf_counter()-t)*1000)
    for f,g in zip(r['frames'],r2['frames']):
        if g['review_rank'] is not None:
            n,e=shelves(f);assert g['review_rank']['regions']==resolve(n,[],extra=e)['regions']
    # Freeze one proposed primary using first-frame visible area only, before labels.
    # This is a heuristic test of identity conditioning, not user intent truth.
    first=r2['frames'][0]['measured_objects'];primary=max(first,key=lambda o:(o['area_fraction'],-o['id']))['id'] if first else None
    focus=[focus_rank(f,primary) if primary is not None else dict(regions=[]) for f in r2['frames']]
    # Ground truth is read only here, after ranking is complete.
    counts={k:dict(top1=0,top8=0) for k in ('native','review','focus')}
    per=[];eligible=0
    for p,f,fr in zip(images,r2['frames'],focus):
        g=np.asarray(Image.open(base/'Annotations'/'480p'/name/(p.stem+'.png')))
        y,x=np.nonzero(g==1)
        if not len(x):continue
        eligible+=1;gh,gw=g.shape
        gt=[int(x.min())/gw,int(y.min())/gh,int(x.max()-x.min()+1)/gw,int(y.max()-y.min()+1)/gh]
        old=f['original_ranked_regions'];review=f['review_rank'];new=[v['bbox'] for v in review['regions']] if review is not None else old
        scores={}
        for mode,boxes in [('native',old),('review',new),('focus',[v['bbox'] for v in fr['regions']])]:
            one=iou(gt,boxes[0]) if boxes else 0.;eight=max((iou(gt,b) for b in boxes[:8]),default=0.)
            counts[mode]['top1']+=int(one>=.5);counts[mode]['top8']+=int(eight>=.5);scores[mode]=[one,eight]
        per.append(dict(frame=f['frame'],scores=scores,annotation_sha256=hashlib.sha256(g.tobytes()).hexdigest()))
    assert eligible>0
    return dict(sequence=name,eligible=eligible,counts=counts,focus_track=primary,focus_policy='largest first-frame measured surface; no annotation access',focus_nonregression=all(counts['focus'][k]>=counts['review'][k] for k in ('top1','top8')),frames=per,mask_ms=ms,composition_ms=composition_ms,scheduler=r2['composition_audit'],rank_timings_ms=timings,exact_rank_parity=True,nonregression=all(counts['review'][k]>=counts['native'][k] for k in ('top1','top8')))

def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
    a=p.parse_args();a.exe=str(Path(a.exe).resolve())
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM checkpoint')
    det=OrtDetector(a.model,a.sha,threads=2);model=sam_model(a.sam)
    with tempfile.TemporaryDirectory() as td:
        root=Path(td);out=dict(cases=[],scope='fixed DAVIS 2017 validation excerpts, target ID 1 box IoU>=.5; not historical 100-photo composition score or aesthetic judgment')
        for name in ('dance-twirl','parkour'):
            out['cases'].append(evaluate(a,root,name,det,model))
            Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps(out['cases'][-1]),flush=True)
        out['nonregression']=all(c['nonregression'] for c in out['cases'])
        out['positive_gain']=any(c['counts']['review'][k]>c['counts']['native'][k] for c in out['cases'] for k in ('top1','top8'))
        out['qualified']=out['nonregression'] and out['positive_gain']
        out['focus_qualified']=all(c['focus_nonregression'] for c in out['cases']) and sum(c['counts']['focus']['top1'] for c in out['cases'])>=.8*sum(c['eligible'] for c in out['cases'])
        Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps({k:v for k,v in out.items() if k!='cases'}),flush=True)
        assert out['qualified'],'review rank not qualified; preserve original ranking'
if __name__=='__main__':main()
