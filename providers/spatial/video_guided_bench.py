"""Independent labelled video evaluation. First annotation is a prompt, never a scored frame.
Input: numeric JPEG frames and same-stem indexed PNG annotations (DAVIS-style).
No downloads or training; only the seed annotation enters inference.
"""
import argparse,hashlib,json,shutil,tempfile,time
from pathlib import Path
import numpy as np
from PIL import Image
from learned_provider import torch_cpu

def digest(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()

def label(p):
    a=np.asarray(Image.open(p))
    if a.ndim!=2 or a.dtype.kind not in 'ui':raise ValueError('indexed annotations required')
    return a

def region_iou(pred,target,valid):
    a=pred&valid;b=target&valid
    union=np.count_nonzero(a|b)
    return float(np.count_nonzero(a&b)/union) if union else 1.

def run(frames,annotations,checkpoint,expected,limit):
    if digest(checkpoint)!=expected:raise ValueError('checkpoint hash mismatch')
    if not 2<=limit<=60:raise ValueError('frame budget')
    paths=sorted((p for p in frames.iterdir() if p.suffix.lower() in ('.jpg','.jpeg')),key=lambda p:int(p.stem))
    if len(paths)<2 or len({int(p.stem) for p in paths})!=len(paths):raise ValueError('video frame identity')
    paths=paths[:limit];truth_paths=[annotations/(p.stem+'.png') for p in paths]
    if not all(p.is_file() for p in truth_paths):raise ValueError('missing independent annotation')
    seed=label(truth_paths[0]);h,w=seed.shape
    if not 16<=min(w,h) or max(w,h)>1920:raise ValueError('raster budget')
    objects=[int(x) for x in np.unique(seed) if x not in (0,255)]
    if not 1<=len(objects)<=8:raise ValueError('seed object budget')
    evidence=[dict(frame=p.name,frame_sha256=digest(p),annotation_sha256=digest(q)) for p,q in zip(paths,truth_paths)]
    for p,q in zip(paths,truth_paths):
        with Image.open(p) as im:
            if im.size!=(w,h):raise ValueError('frame geometry changed')
        if label(q).shape!=(h,w):raise ValueError('annotation geometry changed')
    torch=torch_cpu()
    from sam2.build_sam import build_sam2_video_predictor
    start=time.perf_counter()
    predictor=build_sam2_video_predictor('configs/sam2.1/sam2.1_hiera_t.yaml',str(checkpoint),device='cpu',apply_postprocessing=False)
    load_ms=(time.perf_counter()-start)*1000
    rows=[];seen=set()
    with tempfile.TemporaryDirectory() as tmp:
        for i,p in enumerate(paths):shutil.copyfile(p,Path(tmp)/f'{i:05d}.jpg')
        start=time.perf_counter()
        with torch.inference_mode():
            state=predictor.init_state(video_path=tmp,offload_video_to_cpu=True,offload_state_to_cpu=True)
            for obj in objects:predictor.add_new_mask(state,frame_idx=0,obj_id=obj,mask=seed==obj)
            seed_ms=(time.perf_counter()-start)*1000
            start=time.perf_counter()
            for idx,ids,logits in predictor.propagate_in_video(state):
                if idx==0:continue
                if idx in seen or not 1<=idx<len(paths):raise ValueError('unexpected prediction index')
                seen.add(idx);masks=(logits.detach().cpu().numpy()>0)
                if len(ids)!=len(masks) or len(set(ids))!=len(ids) or set(ids)!=set(objects):raise ValueError('object identity changed')
                ann=label(truth_paths[idx]);valid=ann!=255
                for j,obj in enumerate(ids):
                    mask=masks[j].reshape(h,w)
                    visible=bool(np.any(ann==obj))
                    rows.append(dict(frame=idx,object_id=int(obj),visible=visible,j=region_iou(mask,ann==obj,valid),predicted_area=int(np.count_nonzero(mask&valid))))
        propagation_ms=(time.perf_counter()-start)*1000
    if seen!=set(range(1,len(paths))):raise ValueError('incomplete propagation')
    if any(digest(p)!=e['frame_sha256'] or digest(q)!=e['annotation_sha256'] for p,q,e in zip(paths,truth_paths,evidence)):raise ValueError('video or annotation changed')
    visible=[q for q in rows if q['visible']]
    return dict(scope='first-frame-mask-conditioned video tracking; not automatic discovery; J IoU only, not official DAVIS J&F',frames=len(paths),evaluated_frames=len(seen),objects=len(objects),visible_observations=len(visible),mean_j_visible=float(np.mean([q['j'] for q in visible])) if visible else None,recall_j05_visible=sum(q['j']>=.5 for q in visible)/len(visible) if visible else None,absent_false_positive_observations=sum(not q['visible'] and q['predicted_area']>0 for q in rows),model_load_ms=load_ms,seed_ms=seed_ms,propagation_ms=propagation_ms,checkpoint_sha256=expected,evidence=evidence,rows=rows)

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('frames',type=Path);p.add_argument('annotations',type=Path);p.add_argument('checkpoint',type=Path);p.add_argument('checkpoint_sha256');p.add_argument('output',type=Path);p.add_argument('--max-frames',type=int,default=30);a=p.parse_args()
    result=run(a.frames,a.annotations,a.checkpoint,a.checkpoint_sha256,a.max_frames)
    with a.output.open('x',encoding='utf-8') as f:json.dump(result,f,indent=2,allow_nan=False)
    print(json.dumps({k:v for k,v in result.items() if k not in ('rows','evidence')},allow_nan=False))
