"""Optional official Depth Anything V2 Small local adapter.
No download, no network, no model dependency in Rust. Weights and repository
revision must be supplied explicitly; verified source rasters are mandatory.
"""
import argparse,hashlib,json,subprocess,sys,tempfile,time
from collections import OrderedDict
from pathlib import Path
import numpy as np

def digest(b):return hashlib.sha256(b).hexdigest()
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','bundle','mask-report','repo','revision','weights','sha','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--input-size',type=int,choices=[252,350,518],default=350)
    p.add_argument('--temporal',action='store_true');p.add_argument('--cuts',type=int,nargs='*',default=[])
    a=p.parse_args();root=Path(a.bundle);repo=Path(a.repo).resolve();weights=Path(a.weights).resolve()
    head=subprocess.check_output(['git','-C',str(repo),'rev-parse','HEAD'],text=True).strip()
    if head!=a.revision or subprocess.check_output(['git','-C',str(repo),'status','--porcelain'],text=True).strip():raise ValueError('provider revision or dirty checkout')
    if digest(weights.read_bytes())!=a.sha:raise ValueError('weight hash')
    m=json.loads((root/'manifest.json').read_text());r=json.loads(Path(a.mask_report).read_text())
    w,h=m['width'],m['height'];n=len(m['raster_sha256'])
    if not 16<=min(w,h) or max(w,h)>192 or not 1<=n<=120:raise ValueError('raster budget')
    if any(m[k]!=r[k] for k in ('source_sha256','width','height','raster_sha256')) or r['applied'] or len(r['frames'])!=n:raise ValueError('mask report source binding')
    raw=(root/'frames.rgb').read_bytes()
    if len(raw)!=n*w*h*3:raise ValueError('raster size')
    for i in range(n):
        if digest(raw[i*w*h*3:(i+1)*w*h*3])!=m['raster_sha256'][i]:raise ValueError('raster hash')
    import torch
    sys.path.insert(0,str(repo))
    from depth_anything_v2.dpt import DepthAnythingV2
    torch.set_num_threads(2)
    model=DepthAnythingV2(encoder='vits',features=64,out_channels=[48,96,192,384])
    model.load_state_dict(torch.load(weights,map_location='cpu',weights_only=True),strict=True);model.eval()
    cache=OrderedDict();maps=[];calls=0;hits=0;skipped=0;prev=None;boxes=[];start=time.perf_counter()
    if a.temporal:
        import cv2 as cv
        from track_video_t01 import camera
    # Omit large optional alpha receipts; the Rust depth lane consumes binary masks.
    report={k:r[k] for k in ('source_sha256','association','width','height','raster_sha256','frames','measured','applied')}
    with tempfile.TemporaryDirectory() as td:
        q=Path(td)/'request.json';d=Path(td)/'maps.f32'
        with d.open('wb') as f,torch.inference_mode():
            for i,rgb in enumerate(np.frombuffer(raw,dtype=np.uint8).reshape(n,h,w,3)):
                key=m['raster_sha256'][i]
                continuity=None
                if a.temporal:
                    gray=cv.cvtColor(rgb,cv.COLOR_RGB2GRAY)
                    if prev is None or i in a.cuts or r['frames'][i]['frame']!=r['frames'][i-1]['frame']+1:
                        continuity=dict(state='reset',shift=None,points=0)
                    elif m['raster_sha256'][i-1]==key:
                        continuity=dict(state='exact',shift=[0.,0.],points=0)
                    else:
                        shift,ev=camera(prev,gray,boxes)
                        # Same grayscale is not necessarily the same RGB raster.
                        continuity=dict(state='supported_translation' if ev['state']=='supported_translation' else 'unresolved',shift=shift if ev['state']=='supported_translation' else None,points=ev['points'])
                    prev=gray;boxes=[o['bbox'] for o in r['measured'][i]['observations'] if o.get('detection_index') is not None]
                # No measured eligible surface: no useful object-depth evidence.
                if a.temporal and not any(x.get('mask_runs') and x.get('measured_index') is not None and x['uncertainty']<=.38 and x['state'] in ('semantic_anchor','measured_supported_mask_estimate','partial_visible_estimate') and any(o['id']==x['id'] and o.get('detection_index')==x['measured_index'] for o in r['measured'][i]['observations']) for x in r['frames'][i]['items']):
                    skipped+=1;maps.append(dict(frame=r['frames'][i]['frame'],raster_sha256=key,map_sha256=None,continuity=continuity));continue
                if key in cache:
                    depth=cache[key];cache.move_to_end(key);hits+=1
                else:
                    # Official infer_image expects BGR and returns inverse relative depth.
                    z=model.infer_image(np.ascontiguousarray(rgb[:,:,::-1]),a.input_size)
                    if z.shape!=(h,w) or not np.isfinite(z).all() or (z<0).any():raise ValueError('provider depth contract')
                    depth=np.ascontiguousarray(z,dtype='<f4').tobytes();calls+=1;cache[key]=depth
                    if len(cache)>4:cache.popitem(last=False)
                f.write(depth);maps.append(dict(frame=r['frames'][i]['frame'],raster_sha256=key,map_sha256=digest(depth),continuity=continuity))
        q.write_text(json.dumps(dict(mask_report=report,maps=maps,provider='depth-anything-v2-small:'+head+':'+str(a.input_size),model_sha256=a.sha,temporal=a.temporal),allow_nan=False))
        subprocess.run([str(Path(a.exe).resolve()),'tracking','scene-depth',str(q),str(d),str(Path(a.output).resolve())],check=True,timeout=120)
    print(json.dumps(dict(provider_calls=calls,exact_cache_hits=hits,skipped_no_measured_surface=skipped,analysis_ms=(time.perf_counter()-start)*1000,applied=False,scope='relative inverse depth only; model accuracy not yet qualified')))
if __name__=='__main__':main()
