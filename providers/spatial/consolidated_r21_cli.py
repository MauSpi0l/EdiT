"""Single local 2D entry point. Explicit intent and policy, immutable raster,
exact frame reuse and separate temporal verification. Never edits source."""
import argparse,hashlib,json
from pathlib import Path
import numpy as np
import cv2 as cv
from consolidated_r21 import process,qualification,POLICIES
from positive_r20_cli import load_model
from yolox_provider import Detector,sha
from shared_composition_r17 import load_shared
from regions import primary
from semantic_sandwich import TemporalVerifier

def run_video(exe,source,frames,nano,tiny,intent,sam,policy,scope,model=None):
    if model is not None and model['route']!='low':raise ValueError('high-resolution video not supported')
    report,planes,ms=load_shared(exe,source,frames,True);cache={};rows=[];temporal=TemporalVerifier()
    for r,rgb in planes:
        key=(r['shared_offset'],r['shared_length']);hit=key in cache
        if not hit:
            c=primary(rgb)['proposals'] if (intent or {}).get('class_id') is None else []
            cache[key]=process(rgb,r['ranked_regions'],c,nano,tiny,intent,sam,policy,scope,model)
        q=cache[key];p=q['selection']['primary'];b=p['bbox'] if p else None
        if policy!='editorial':b=q['accepted'][0]['bbox'] if q['accepted'] else None
        rows.append(dict(frame=r['frame'],exact_cache_hit=hit,temporal=temporal.step(rgb,r['frame'],report['source_sha256'],b),**q))
    return dict(source_sha256=report['source_sha256'],input_ms=ms,unique_planes=report['shared_raster']['unique_planes'],frames=rows,applied=False)

def main():
    p=argparse.ArgumentParser();p.add_argument('--source',type=Path,required=True);p.add_argument('--exe',type=Path);p.add_argument('--frames',type=int,nargs='+')
    p.add_argument('--class-id',type=int);p.add_argument('--policy',choices=POLICIES,default='editorial');p.add_argument('--scope',choices=['primary','all'],default='all')
    for k in ('nano','tiny','sam','report'):p.add_argument('--'+k,type=Path);p.add_argument('--'+k+'-sha')
    p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    for k in ('nano','tiny','sam','report'):
        if bool(getattr(a,k))!=bool(getattr(a,k+'_sha')):raise ValueError('artifact hash required')
    n=Detector(a.nano,a.nano_sha,'nano') if a.nano else None
    t=Detector(a.tiny,a.tiny_sha,'tiny') if a.tiny else None
    s=None;m=None
    if a.policy!='editorial':
        if not a.sam or sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
        from learned_provider import sam_model
        s=sam_model(a.sam)
    if a.policy=='positive':
        if not a.report:raise ValueError('qualified positive report required')
        raw=a.report.read_bytes()
        if len(raw)>4*1024*1024 or hashlib.sha256(raw).hexdigest()!=a.report_sha:raise ValueError('report identity')
        report=json.loads(raw);gate=qualification(report)
        if not gate['eligible']:raise ValueError('positive profile not eligible: '+','.join(gate['reasons']))
        m=load_model(a.report,a.report_sha,gate['profile']);m['recover_raw']=gate['variant']=='positive_recovery'
    intent={'class_id':a.class_id} if a.class_id is not None else None
    if a.frames is not None:
        if a.exe is None:raise ValueError('native exe required')
        out=run_video(a.exe.resolve(),a.source,a.frames,n,t,intent,s,a.policy,a.scope,m)
    else:
        if intent is None:raise ValueError('editorial stills use native video/PPM route; class required for still')
        im=cv.imread(str(a.source))
        if im is None:raise ValueError('image')
        im=cv.cvtColor(im,cv.COLOR_BGR2RGB);h,w=im.shape[:2];rw,rh=max(16,round(w*192/max(w,h))),max(16,round(h*192/max(w,h)))
        low=cv.resize(im,(rw,rh),interpolation=cv.INTER_AREA)
        high=cv.resize(im,(min(w,rw*2),min(h,rh*2)),interpolation=cv.INTER_AREA) if m and m['route']=='high' else None
        out=process(low,[],[],n,t,intent,s,a.policy,a.scope,m,high)
    out.update(policy=a.policy,scope='CFR30 spatial evidence or still; not export alpha, individual identity or automatic editing',applied=False)
    with a.output.open('x') as f:json.dump(out,f,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__)))
if __name__=='__main__':main()
