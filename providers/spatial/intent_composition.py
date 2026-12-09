"""Opt-in local R15 CLI. Explicit intent, lazy inference, prompt-proven masks.
No journal writes, no automatic downloads, no personal feedback inferred."""
import argparse,hashlib,json,subprocess,tempfile
from pathlib import Path
import numpy as np
from semantic_composition import read_ppm
from semantic_sandwich import TemporalVerifier
from intent_resolution import cascade,segment_targeted,feedback
from regions import primary
from yolox_provider import Detector,sha

def run(exe,paths,nano=None,tiny=None,intent=None,sam=None,events=(),r16=False,preview_masks=False):
    if not 1<=len(paths)<=24:raise ValueError('frame budget')
    intent={} if intent is None else intent
    inputs=[]
    for path in paths:
        with path.open('rb') as f:raw=f.read(450001)
        if len(raw)>450000:raise ValueError('raster budget')
        inputs.append(raw)
    stream=hashlib.sha256(b'R15-ordered-raster'+b''.join(hashlib.sha256(v).digest() for v in inputs)).hexdigest()
    memo={};verifier=TemporalVerifier();rows=[]
    with tempfile.TemporaryDirectory() as tmp:
        p=Path(tmp)/'frame.ppm'
        for frame,raw in enumerate(inputs):
            high=read_ppm(raw);hh,ww=high.shape[:2];w,h=ww//2,hh//2
            low=((high.reshape(h,2,w,2,3).sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8)
            hi=hashlib.sha256(high.tobytes()).hexdigest();lo=hashlib.sha256(low.tobytes()).hexdigest();key=(hi,lo,w,h)
            hit=key in memo
            if hit:layer=memo[key]
            else:
                # Class-specific route avoids unrelated geometry when intent is known.
                n=[];c=[]
                if intent.get('class_id') is None:
                    canonical=f'P6\n{ww} {hh}\n255\n'.encode()+high.tobytes();p.write_bytes(canonical)
                    a=json.loads(subprocess.run([str(exe),'region-rank-sandwich-ppm',str(p)],check=True,capture_output=True,text=True,timeout=60).stdout)
                    if a['input_a_sha256']!=hashlib.sha256(canonical).hexdigest():raise ValueError('native raster mismatch')
                    n=a['sandwich'];c=primary(low)['proposals']
                if r16:
                    from spatial_manager_r16 import manage
                    managed=manage(low,n,c,nano,tiny,intent,mask=preview_masks or sam is not None)
                    q=managed['selection']
                    # Preview masks do not replace confirmed masks for export or journal.
                    # Explicit SAM configuration retains full requested segmentation.
                    masks=segment_targeted(low,q,sam) if sam is not None else None
                    layer=dict(selection=q,segmentation=masks,preview_mask=managed['mask'],manager_audit=managed['audit'],geometry_evaluated=intent.get('class_id') is None)
                else:
                    q=cascade(low,n,c,nano,tiny,intent)
                    masks=segment_targeted(low,q,sam) if sam is not None else None
                    layer=dict(selection=q,segmentation=masks,geometry_evaluated=intent.get('class_id') is None)
                if len(memo)>=2:memo.pop(next(iter(memo)))
                memo[key]=layer
            q=layer['selection'];box=q['primary']['bbox'] if q['primary'] else None
            temporal=verifier.step(low,frame,stream,box)
            verified=bool(box is not None and layer['segmentation'] and any(m['prompt']==0 for m in layer['segmentation']['masks']) and temporal['stable'])
            rows.append(dict(frame=frame,high_pixel_sha256=hi,low_pixel_sha256=lo,exact_cache_hit=hit,temporal=temporal,mask_and_temporal_supported=verified,**layer))
    return dict(schema=1,provider='bounded_spatial_r16' if r16 else 'intent_r15',stream_sha256=stream,intent=intent,frames=rows,applied=False,scope='ordered raster evidence; not source PTS or personalized probability')

def read_json(path):
    with path.open('rb') as f:data=f.read(1048577)
    if len(data)>1048576:raise ValueError('JSON budget')
    return json.loads(data)

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--exe',type=Path,required=True);p.add_argument('--nano',type=Path);p.add_argument('--nano-sha');p.add_argument('--tiny',type=Path);p.add_argument('--tiny-sha');p.add_argument('--sam',type=Path);p.add_argument('--sam-sha');p.add_argument('--intent',type=Path);p.add_argument('--feedback',type=Path);p.add_argument('--context');p.add_argument('--r16',action='store_true');p.add_argument('--preview-masks',action='store_true');p.add_argument('--output',type=Path,required=True);p.add_argument('frames',type=Path,nargs='+');a=p.parse_args()
    for m,d in ((a.nano,a.nano_sha),(a.tiny,a.tiny_sha),(a.sam,a.sam_sha)):
        if bool(m)!=bool(d):raise ValueError('model hash required')
    n=Detector(a.nano,a.nano_sha,'nano') if a.nano else None
    t=Detector(a.tiny,a.tiny_sha,'tiny') if a.tiny else None
    s=None
    if a.sam:
        if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
        from learned_provider import sam_model
        s=sam_model(a.sam)
    intent=read_json(a.intent) if a.intent else {}
    r=run(a.exe.resolve(),a.frames,n,t,intent,s,r16=a.r16,preview_masks=a.preview_masks)
    if a.feedback:
        r['preference']=feedback(read_json(a.feedback),a.context)
    with a.output.open('x',encoding='utf8') as f:json.dump(r,f,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__)))
