"""Local, optional composition 2D provider. JSON-only output, no journal mutation.
Canonical P6 input, bounded sequence, verified model bytes, single warm detector.
"""
import argparse,hashlib,json,subprocess,tempfile
from pathlib import Path
import numpy as np,cv2 as cv
from yolox_provider import Detector,sha
from semantic_sandwich import choose,check,segment,TemporalVerifier
from regions import primary
from small_regions import small_regions

def read_ppm(data,low_only=False):
    if len(data)>450000:raise ValueError('PPM budget')
    p=data.split(b'\n',3)
    if len(p)!=4 or p[0]!=b'P6' or p[2]!=b'255':raise ValueError('canonical P6 required')
    w,h=map(int,p[1].split())
    if not (16 if low_only else 32)<=min(w,h) or max(w,h)>(192 if low_only else 384) or len(p[3])!=w*h*3 or (not low_only and (w%2 or h%2)):raise ValueError('grid')
    return np.frombuffer(p[3],np.uint8).reshape(h,w,3)
def run(exe,paths,detector=None,target=None,checkpoint=None,model=None,low_only=False,detector_high=False):
    if not 1<=len(paths)<=24:raise ValueError('frame budget')
    if low_only and detector_high:raise ValueError('no genuine high raster')
    verifier=TemporalVerifier();rows=[];memo={}
    inputs=[]
    for p in paths:
        if p.stat().st_size>450000:raise ValueError('PPM budget')
        with p.open('rb') as f:data=f.read(450001)
        if len(data)>450000:raise ValueError('PPM budget')
        inputs.append(data)
    stream=hashlib.sha256(b'ordered-ppm-sequence'+b''.join(hashlib.sha256(p).digest() for p in inputs)).hexdigest()
    with tempfile.TemporaryDirectory() as t:
        p=Path(t)/'high.ppm'
        for frame,data in enumerate(inputs):
            src=read_ppm(data,low_only)
            if low_only:
                low=src;high=np.repeat(np.repeat(low,2,axis=0),2,axis=1)
            else:
                high=src;hh,ww=high.shape[:2];low=((high.reshape(hh//2,2,ww//2,2,3).sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8)
            h,w=low.shape[:2];digest=hashlib.sha256(low.tobytes()).hexdigest();high_digest=hashlib.sha256(high.tobytes()).hexdigest()
            key=(digest,high_digest,w,h)
            hit=key in memo
            if hit:
                layers=memo[key]
            else:
                raw=f'P6\n{2*w} {2*h}\n255\n'.encode()+high.tobytes();p.write_bytes(raw)
                n=json.loads(subprocess.run([str(exe),'region-rank-sandwich-ppm',str(p)],capture_output=True,text=True,check=True,timeout=60).stdout)
                if n['input_a_sha256']!=hashlib.sha256(raw).hexdigest():raise ValueError('native raster mismatch')
                classic=primary(low)['proposals']
                det_rgb,det_sha=(high,high_digest) if detector_high else (low,digest)
                d=detector.detect(det_rgb,det_sha) if detector else None
                if d:check(d,det_sha,[det_rgb.shape[1],det_rgb.shape[0]])
                selection=choose(n['sandwich'],classic,d['regions'] if d else None,target,small_regions(low))
                masks=segment(low,selection,checkpoint,model) if model else None
                layers=dict(native=n['sandwich'],classical=classic,semantic=d,selection=selection,segmentation=masks)
                # Bounded exact-pixel cache: only two recent complete layer results.
                if len(memo)>=2:memo.pop(next(iter(memo)))
                memo[key]=layers
            box=layers['selection']['primary']['bbox'] if layers['selection']['primary'] else None
            matched=layers['selection']['state']=='class_intent' if target is not None else box is not None
            temporal=verifier.step(low,frame,stream,box if matched else None)
            masked=bool(layers['segmentation'] and any(q['prompt']==0 for q in layers['segmentation']['accepted']))
            verified=bool(matched and masked and temporal['stable'])
            rows.append(dict(frame=frame,pixel_sha256=digest,high_pixel_sha256=high_digest,grid=[w,h],exact_cache_hit=hit,temporal=temporal,primary_evidence=dict(intent_satisfied=matched,mask_supported=masked,temporal_supported=temporal['stable'],all_three=verified),**layers))
    return dict(schema=1,provider='semantic_sandwich_r14',target_class=target,stream_sha256=stream,frames=rows,applied=False,scope='ordered still rasters, not media PTS certificate; high raster used by native selective refinement' if not low_only else 'low-only input; no source-resolution detail reconstructed')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--exe',type=Path,required=True);p.add_argument('--model',type=Path);p.add_argument('--model-sha');p.add_argument('--variant',choices=['nano','tiny'],default='nano');p.add_argument('--target-class',type=int);p.add_argument('--sam',type=Path);p.add_argument('--sam-sha');p.add_argument('--low-only',action='store_true');p.add_argument('--detector-high',action='store_true');p.add_argument('--output',type=Path,required=True);p.add_argument('frames',type=Path,nargs='+');a=p.parse_args()
    if bool(a.model)!=bool(a.model_sha) or bool(a.sam)!=bool(a.sam_sha):raise ValueError('model hash required')
    detector=Detector(a.model,a.model_sha,a.variant) if a.model else None
    model=None
    if a.sam:
        if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
        from learned_provider import sam_model
        model=sam_model(a.sam)
    r=run(a.exe.resolve(),a.frames,detector,a.target_class,a.sam,model,a.low_only,a.detector_high)
    with a.output.open('x',encoding='utf8') as f:json.dump(r,f,indent=2,allow_nan=False)
