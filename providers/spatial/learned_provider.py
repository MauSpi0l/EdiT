"""Opt-in CPU research provider. No automatic editor mutation or runtime downloads except explicit DISK flag."""
import argparse, hashlib, json, sys, time
from pathlib import Path
import numpy as np
import cv2 as cv
from features import fit_projective
from opencv_provider import read_ppm

def sha(path):
    with Path(path).open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def torch_cpu():
    import torch
    torch.set_num_threads(2);torch.manual_seed(7)
    return torch
def disk_matches(a,b,allow):
    if not allow:raise ValueError('DISK/LightGlue weight acquisition requires explicit --allow-model-download')
    torch=torch_cpu()
    from lightglue import DISK,LightGlue
    from lightglue.utils import rbd
    extractor=DISK(max_num_keypoints=512).eval().cpu(); matcher=LightGlue(features='disk',flash=False).eval().cpu()
    def tensor(rgb):return torch.from_numpy(np.array(rgb,copy=True)).permute(2,0,1).float()/255.
    with torch.inference_mode():
        fa=extractor.extract(tensor(a),resize=None);fb=extractor.extract(tensor(b),resize=None)
        fa,fb,m=[rbd(v) for v in (fa,fb,matcher({'image0':fa,'image1':fb}))]
        pairs=m['matches'];x=fa['keypoints'][pairs[:,0]].cpu().numpy();y=fb['keypoints'][pairs[:,1]].cpu().numpy()
    return x,y
def xfeat_matches(a,b,root):
    torch_cpu();root=Path(root).resolve();sys.path.insert(0,str(root))
    from modules.xfeat import XFeat
    model=XFeat(weights=str(root/'weights/xfeat.pt'),top_k=512)
    return model.match_xfeat(a,b,top_k=512,min_cossim=.80)
def sam_masks(rgb,checkpoint,quality='fast'):
    torch=torch_cpu()
    from sam2.build_sam import build_sam2
    from sam2.automatic_mask_generator import SAM2AutomaticMaskGenerator
    model=build_sam2('configs/sam2.1/sam2.1_hiera_t.yaml',str(checkpoint),device='cpu',apply_postprocessing=False)
    generator=SAM2AutomaticMaskGenerator(model,points_per_side=8 if quality=='fast' else 16,points_per_batch=8,crop_n_layers=0 if quality=='fast' else 1,crop_n_points_downscale_factor=2,pred_iou_thresh=.80,stability_score_thresh=.90)
    with torch.inference_mode():raw=generator.generate(rgb)
    results=[]; selected=[]
    for m in sorted(raw,key=lambda q:-(q['predicted_iou']*q['stability_score'])):
        mask=np.asarray(m['segmentation'],dtype=bool)
        if not 0<mask.sum()<mask.size or any(np.count_nonzero(mask&q)/max(1,np.count_nonzero(mask|q))>=.85 for q in selected):continue
        selected.append(mask)
        if len(selected)>8:break
        mask=np.uint8(m['segmentation']);ok,encoded=cv.imencode('.png',mask*255)
        if not ok:raise ValueError('mask encoding')
        results.append(dict(bbox_px=[float(x) for x in m['bbox']],area=int(m['area']),predicted_iou=float(m['predicted_iou']),stability=float(m['stability_score']),mask_png_hex=encoded.tobytes().hex()))
    return results
def run(a):
    rgb,ha=read_ppm(a.a);start=time.perf_counter()
    result={'schema':1,'provider':a.mode,'input_a_sha256':ha,'grid':[rgb.shape[1],rgb.shape[0]],'applied':False}
    if a.mode=='sam2':
        if not a.checkpoint or not a.checkpoint_sha256 or sha(a.checkpoint)!=a.checkpoint_sha256:raise ValueError('checkpoint identity required')
        result.update(masks=sam_masks(rgb,a.checkpoint,a.quality),checkpoint_sha256=a.checkpoint_sha256,quality=a.quality,scope='automatic instance proposals; not person classification or alpha')
    else:
        b,hb=read_ppm(a.b)
        if b.shape!=rgb.shape or a.polygon.stat().st_size>8192:raise ValueError('matching input')
        polygon=json.loads(a.polygon.read_text())
        x,y=disk_matches(rgb,b,a.allow_model_download) if a.mode=='disk-lightglue' else xfeat_matches(rgb,b,a.xfeat_root)
        result.update(input_b_sha256=hb,match_count=len(x),recovery=fit_projective(x,y,polygon,b.shape[:2]),scope='learned correspondence and shared planar geometry; not semantic identity')
        if a.mode=='xfeat':result['weights_sha256']=sha(a.xfeat_root/'weights/xfeat.pt')
    result['elapsed_ms']=(time.perf_counter()-start)*1000
    return result
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('mode',choices=['disk-lightglue','xfeat','sam2']);p.add_argument('--a',type=Path,required=True);p.add_argument('--b',type=Path);p.add_argument('--polygon',type=Path);p.add_argument('--checkpoint',type=Path);p.add_argument('--checkpoint-sha256');p.add_argument('--xfeat-root',type=Path);p.add_argument('--allow-model-download',action='store_true');p.add_argument('--quality',choices=['fast','detail'],default='fast');p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    r=run(a)
    with a.output.open('x',encoding='utf-8') as f:json.dump(r,f,allow_nan=False)
    print(json.dumps({k:v for k,v in r.items() if k!='masks'},allow_nan=False))
