"""R20 experimental local CLI. Requires explicit, hash-verified benchmark model.
No automatic threshold/model promotion; low video route preserves R17 verified transport.
"""
import argparse,json,math,hashlib
from pathlib import Path
import cv2 as cv
import numpy as np
from yolox_provider import Detector,sha
from learned_provider import sam_model
from intent_resolution import resolve
from positive_evidence_r20 import collect,classify,PROFILES,FEATURES
from mask_cooperation_r18 import encode

def load_model(path,digest,profile=None):
    with path.open('rb') as f:raw=f.read(4*1024*1024+1)
    if len(raw)>4*1024*1024 or hashlib.sha256(raw).hexdigest()!=digest:raise ValueError('report identity')
    report=json.loads(raw);m=report['models'][profile or report['chosen']]
    idx=PROFILES[m['profile']];n=len(idx)
    if m['route'] not in ('low','high') or m['target_class']!=0 or m['features']!=[FEATURES[i] for i in idx]:raise ValueError('model contract')
    if m['route']=='low' and m['profile'] not in ('geometry','union'):raise ValueError('low profile')
    for k,size in [('weights',n+1),('mean',n),('std',n)]:
        x=np.asarray(m[k],np.float64)
        if x.shape!=(size,) or not np.isfinite(x).all() or np.max(np.abs(x))>1e6:raise ValueError('model parameter')
    if min(m['std'])<.05 or not math.isfinite(m['threshold']):raise ValueError('model threshold')
    return m

def process(low,high,det,sam,m):
    d=det.detect(low);q=resolve([],[],d['regions'],intent={'class_id':m['target_class']})
    qs,stats=collect(low,high,q,d['regions'],det,sam,m['target_class'],high_mode=m['route']=='high',union_mode=m['profile'] in ('union','all'))
    a,b=classify(qs,m,m['threshold'])
    return dict(accepted=[encode(q) for q in a],review=[encode(q) for q in b],stats=stats,pixel_sha256=d['pixel_sha256'],applied=False)

def main():
    p=argparse.ArgumentParser()
    p.add_argument('--source',type=Path,required=True);p.add_argument('--exe',type=Path);p.add_argument('--frames',type=int,nargs='+')
    for key in ('nano','sam','report'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    p.add_argument('--profile');p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    m=load_model(a.report,a.report_sha,a.profile)
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
    det=Detector(a.nano,a.nano_sha,'nano');sam=sam_model(a.sam)
    if a.frames is not None:
        if a.exe is None or m['route']!='low':raise ValueError('video requires native exe and low profile; no invented high raster')
        from shared_composition_r17 import load_shared
        r,planes,ms=load_shared(a.exe.resolve(),a.source,a.frames,True);memo={};rows=[]
        from semantic_sandwich import TemporalVerifier
        temporal=TemporalVerifier()
        for v,low in planes:
            k=(v['shared_offset'],v['shared_length']);hit=k in memo
            if not hit:memo[k]=process(low,None,det,sam,m)
            result=memo[k];first=result['accepted'][0]['bbox'] if result['accepted'] else None
            rows.append(dict(frame=v['frame'],exact_cache_hit=hit,temporal=temporal.step(low,v['frame'],r['source_sha256'],first),**result))
        out=dict(source_sha256=r['source_sha256'],input_ms=ms,frames=rows)
    else:
        rgb=cv.imread(str(a.source))
        if rgb is None:raise ValueError('image')
        rgb=cv.cvtColor(rgb,cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
        rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
        low=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA)
        high=cv.resize(rgb,(min(w,rw*2),min(h,rh*2)),interpolation=cv.INTER_AREA) if m['route']=='high' else None
        out=process(low,high,det,sam,m)
    out.update(profile=m['profile'],route=m['route'],threshold=m['threshold'],scope='experimental class-specific segmentation; score not probability; no automatic edits',applied=False)
    with a.output.open('x') as f:json.dump(out,f,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__)))
if __name__=='__main__':main()
