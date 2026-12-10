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
def sam_model(checkpoint):
    torch_cpu()
    from sam2.build_sam import build_sam2
    return build_sam2('configs/sam2.1/sam2.1_hiera_t.yaml',str(checkpoint),device='cpu',apply_postprocessing=False)
def sam_masks(rgb,checkpoint,quality='fast',boxes=None,model=None,max_masks=8):
    if not isinstance(max_masks,int) or not 1<=max_masks<=32:raise ValueError('mask output budget')
    if quality not in ('fast','detail','guided','batched','coverage'):raise ValueError('quality profile')
    torch=torch_cpu()
    from sam2.automatic_mask_generator import SAM2AutomaticMaskGenerator
    if model is None:model=sam_model(checkpoint)
    rgb=np.array(rgb,copy=True,order='C') # torch must not receive read-only PPM buffer
    start=time.perf_counter()
    if quality=='guided':
        from sam2.sam2_image_predictor import SAM2ImagePredictor
        from regions import primary
        from small_regions import small_regions
        # Explicit boxes or automatically selected classical proposals. One embedding only.
        h,w=rgb.shape[:2]
        if boxes is None:
            from small_regions import iou
            boxes=[]
            for v in primary(rgb)['proposals'][:4]+small_regions(rgb)[:2]:
                b=v['bbox']
                if all(iou(b,q)<.55 for q in boxes):boxes.append(b)
        if len(boxes)>6:raise ValueError('prompt budget')
        pred=SAM2ImagePredictor(model);raw=[]
        with torch.inference_mode():
            pred.set_image(rgb);embedding_ms=(time.perf_counter()-start)*1000
            for box in boxes:
                x,y,bw,bh=map(float,box)
                if not np.isfinite([x,y,bw,bh]).all() or min(x,y)<0 or min(bw,bh)<=0 or x+bw>1.00001 or y+bh>1.00001:raise ValueError('prompt geometry')
                p=np.array([x*w,y*h,min(w-1,(x+bw)*w),min(h-1,(y+bh)*h)],np.float32)
                masks,scores,logits=pred.predict(box=p,multimask_output=True)
                for m,score,l in zip(masks,scores,logits):
                    high=np.count_nonzero(l>1.);low=np.count_nonzero(l>-1.);stability=high/max(1,low)
                    if score<.80 or stability<.90:continue
                    xx,yy,ww,hh=cv.boundingRect(np.uint8(m))
                    raw.append(dict(segmentation=m,bbox=[xx,yy,ww,hh],area=int(np.count_nonzero(m)),predicted_iou=float(score),stability_score=float(stability)))
        profile=dict(image_embeddings=1,prompts=len(boxes),embedding_ms=embedding_ms,inference_ms=(time.perf_counter()-start)*1000)
    else:
        generator=SAM2AutomaticMaskGenerator(model,points_per_side=16 if quality in ('detail','coverage') else 8,points_per_batch=16 if quality in ('batched','coverage') else 8,crop_n_layers=1 if quality in ('detail','coverage') else 0,crop_n_points_downscale_factor=2,pred_iou_thresh=.80,stability_score_thresh=.90)
        with torch.inference_mode():raw=generator.generate(rgb)
        profile=dict(inference_ms=(time.perf_counter()-start)*1000)

    results=[]; selected=[]
    for m in sorted(raw,key=lambda q:-(q['predicted_iou']*q['stability_score'])):
        mask=np.asarray(m['segmentation'],dtype=bool)
        if not 0<mask.sum()<mask.size or any(np.count_nonzero(mask&q)/max(1,np.count_nonzero(mask|q))>=.85 for q in selected):continue
        if len(selected)>=max_masks:break
        selected.append(mask)
        mask=np.uint8(m['segmentation']);ok,encoded=cv.imencode('.png',mask*255)
        if not ok:raise ValueError('mask encoding')
        results.append(dict(bbox_px=[float(x) for x in m['bbox']],area=int(m['area']),predicted_iou=float(m['predicted_iou']),stability=float(m['stability_score']),mask_png_hex=encoded.tobytes().hex()))
    return results,profile
def run(a):
    rgb,ha=read_ppm(a.a);start=time.perf_counter()
    result={'schema':1,'provider':a.mode,'input_a_sha256':ha,'grid':[rgb.shape[1],rgb.shape[0]],'applied':False}
    if a.mode=='sam2':
        if not a.checkpoint or not a.checkpoint_sha256 or sha(a.checkpoint)!=a.checkpoint_sha256:raise ValueError('checkpoint identity required')
        boxes=None
        if a.boxes:
            if a.boxes.stat().st_size>4096:raise ValueError('prompt file budget')
            boxes=json.loads(a.boxes.read_text())
        masks,profile=sam_masks(rgb,a.checkpoint,a.quality,boxes)
        result.update(masks=masks,profile=profile,checkpoint_sha256=a.checkpoint_sha256,quality=a.quality,scope='automatic instance proposals; not person classification or alpha')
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
    p=argparse.ArgumentParser();p.add_argument('mode',choices=['disk-lightglue','xfeat','sam2']);p.add_argument('--a',type=Path,required=True);p.add_argument('--b',type=Path);p.add_argument('--polygon',type=Path);p.add_argument('--checkpoint',type=Path);p.add_argument('--checkpoint-sha256');p.add_argument('--xfeat-root',type=Path);p.add_argument('--allow-model-download',action='store_true');p.add_argument('--quality',choices=['fast','detail','guided','batched'],default='fast');p.add_argument('--boxes',type=Path);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    r=run(a)
    with a.output.open('x',encoding='utf-8') as f:json.dump(r,f,allow_nan=False)
    print(json.dumps({k:v for k,v in r.items() if k!='masks'},allow_nan=False))
