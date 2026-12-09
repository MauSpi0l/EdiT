"""Verified low raster transport from Rust to external spatial providers.
One native decode, no provider-side FFmpeg. File is temporary, exact range
identity is checked before the provider may consume pixels.
"""
import hashlib,json,subprocess,tempfile,time
from pathlib import Path
import numpy as np
from regions import primary
from selective_r17 import select

def verify_bundle(report,raw,frames,unique_verify=False):
    meta=report.get('shared_raster',{})
    if meta.get('format')!='rgb24-packed-low-v1' or not 1<=len(raw)<=32*192*192*3 or meta.get('bytes')!=len(raw) or hashlib.sha256(raw).hexdigest()!=meta.get('sha256'):raise ValueError('shared bundle identity')
    if not 1<=len(frames)<=32 or any(type(v)!=int or v<0 for v in frames) or any(a>=b for a,b in zip(frames,frames[1:])):raise ValueError('frame request')
    rr=report['frames']
    if [v['frame'] for v in rr]!=frames or report['decoded_frames']!=len(frames):raise ValueError('frame sequence')
    ranges={};validated={};out=[];grid=None
    for r in rr:
        w,h=r['grid'];offset=r['shared_offset'];length=r['shared_length']
        if grid is None:grid=[w,h]
        if r['grid']!=grid or not 3<=min(w,h) or max(w,h)>192 or type(offset)!=int or type(length)!=int or length!=w*h*3 or not 0<=offset<=len(raw)-length:raise ValueError('plane range')
        if r['source_sha256']!=report['source_sha256'] or r['rank_mode']!='sandwich_r13':raise ValueError('source or rank identity')
        key=(offset,length)
        if key in ranges:
            if r.get('reused_from_frame')!=ranges[key]:raise ValueError('reuse provenance')
        else:
            if 'reused_from_frame' in r:raise ValueError('unexpected reuse')
            ranges[key]=r['frame']
        if unique_verify and key in validated:
            digest,view,rank=validated[key]
            if digest!=r['analysis_raster_sha256'] or rank!=r['ranked_regions']:raise ValueError('reused evidence mismatch')
        else:
            data=memoryview(raw)[offset:offset+length];digest=hashlib.sha256(data).hexdigest()
            if digest!=r['analysis_raster_sha256']:raise ValueError('plane digest')
            view=np.frombuffer(data,np.uint8).reshape(h,w,3)
            if unique_verify:validated[key]=(digest,view,r['ranked_regions'])
        out.append((r,view))
    end=0
    for offset,length in sorted(ranges):
        if offset!=end:raise ValueError('plane overlap or gap')
        end+=length
    if end!=len(raw) or len(ranges)!=meta['unique_planes'] or len(frames)-len(ranges)!=report['analysis_cache_hits']:raise ValueError('plane accounting')
    return out

def load_shared(exe,source,frames,unique_verify=False):
    with tempfile.TemporaryDirectory() as t:
        p=Path(t)/'planes.rgb'
        start=time.perf_counter()
        report=json.loads(subprocess.run([str(exe),'aesthetic-composition-shared',str(source),str(p),*map(str,frames)],capture_output=True,text=True,check=True,timeout=180).stdout)
        with p.open('rb') as f:raw=f.read(32*192*192*3+1)
        verified=verify_bundle(report,raw,frames,unique_verify)
        return report,verified,(time.perf_counter()-start)*1000

def compose(exe,source,frames,nano=None,tiny=None,intent=None,recovery=False,sam=None,mask_scope='none',mask_profile='r15',semantic_threshold=0.,masked_threshold=None):
    if mask_profile not in ('r15','strict_retry','relaxed_retry','guided_retry','semantic_r19'):raise ValueError('mask profile')
    if mask_scope not in ('none','primary','all') or (mask_scope!='none' and sam is None):raise ValueError('mask scope requires model')
    from semantic_sandwich import TemporalVerifier
    temporal=TemporalVerifier()
    if mask_profile=='semantic_r19' and ((intent or {}).get('class_id') is None or recovery):raise ValueError('R19 requires explicit class; MSER removed')
    report,planes,ms=load_shared(exe,source,frames,True) if mask_profile=='semantic_r19' else load_shared(exe,source,frames)
    memo={};out=[]
    for r,rgb in planes:
        key=(r['shared_offset'],r['shared_length'])
        hit=key in memo
        if not hit:
            if mask_profile=='semantic_r19':
                from selective_r19 import select as select19
                selected=select19(rgb,[],[],nano,tiny,intent)
            else:
                classic=primary(rgb)['proposals']
                selected=select(rgb,r['ranked_regions'],classic,nano,tiny,intent,recovery)
            masks=None
            if mask_scope!='none':
                from intent_resolution import segment_targeted
                q=selected['selection']
                if mask_scope=='primary':q=dict(q,regions=q['regions'][:1])
                if mask_profile=='r15':masks=segment_targeted(rgb,q,sam)
                elif mask_profile=='semantic_r19':
                    from semantic_masks_r19 import segment
                    masks=segment(rgb,q,sam,selected['semantic_detections'],intent['class_id'],semantic_threshold,nano if masked_threshold is not None else None,masked_threshold or 0.)
                else:
                    from mask_cooperation_r18 import segment
                    masks=segment(rgb,q,sam,mask_profile)
            memo[key]=dict(selected,segmentation=masks)
        q=memo[key]['selection'];box=q['primary']['bbox'] if q['primary'] else None
        verification=temporal.step(rgb,r['frame'],report['source_sha256'],box)
        out.append(dict(frame=r['frame'],reused_exact=hit,temporal=verification,**memo[key]))
    return dict(schema=1,source_sha256=report['source_sha256'],shared_input_ms=ms,decoded_frames=report['decoded_frames'],unique_planes=report['shared_raster']['unique_planes'],mask_scope=mask_scope,mask_profile=mask_profile,frames=out,applied=False,scope='single native CFR30 decode, requested mask evidence; not source PTS or export alpha')

if __name__=='__main__':
    import argparse
    from yolox_provider import Detector
    p=argparse.ArgumentParser();p.add_argument('--exe',type=Path,required=True);p.add_argument('--source',type=Path,required=True);p.add_argument('--frames',type=int,nargs='+',required=True);p.add_argument('--nano',type=Path);p.add_argument('--nano-sha');p.add_argument('--tiny',type=Path);p.add_argument('--tiny-sha');p.add_argument('--recovery',action='store_true');p.add_argument('--class-id',type=int);p.add_argument('--sam',type=Path);p.add_argument('--sam-sha');p.add_argument('--mask-scope',choices=['none','primary','all'],default='none');p.add_argument('--mask-profile',choices=['r15','strict_retry','relaxed_retry','guided_retry','semantic_r19'],default='r15');p.add_argument('--semantic-threshold',type=float,default=0.);p.add_argument('--masked-threshold',type=float);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    for m,d in ((a.nano,a.nano_sha),(a.tiny,a.tiny_sha),(a.sam,a.sam_sha)):
        if bool(m)!=bool(d):raise ValueError('model hash required')
    n=Detector(a.nano,a.nano_sha,'nano') if a.nano else None
    t=Detector(a.tiny,a.tiny_sha,'tiny') if a.tiny else None
    intent={'class_id':a.class_id} if a.class_id is not None else None
    sam=None
    if a.mask_scope!='none':
        from yolox_provider import sha
        from learned_provider import sam_model
        if not a.sam or sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
        sam=sam_model(a.sam)
    r=compose(a.exe.resolve(),a.source,a.frames,n,t,intent,a.recovery,sam,a.mask_scope,a.mask_profile,a.semantic_threshold,a.masked_threshold)
    with a.output.open('x',encoding='utf8') as f:json.dump(r,f,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__)))
