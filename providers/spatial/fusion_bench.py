"""Independent pedestrian annotation smoke test, no training or dataset redistribution.
Class-agnostic proposals can be correct non-pedestrian objects; count them as FP
only for this explicitly pedestrian-target protocol."""
import json,sys,time,subprocess,hashlib,tempfile
from pathlib import Path
import numpy as np,cv2 as cv
from PIL import Image
from learned_provider import sam_model,sam_masks,sha
from fusion import fuse,fuse_wide,fuse_sandwich
from small_regions import iou
def match(truth,pred):
    owners={}
    def add(i,seen):
        for j,p in enumerate(pred):
            if j in seen or iou(truth[i],p)<.5:continue
            seen.add(j)
            if j not in owners or add(owners[j],seen):owners[j]=i;return True
        return False
    return sum(add(i,set()) for i in range(len(truth)))
def run(exe,root,checkpoint,expected,wide=False,split='regression'):
    if sha(checkpoint)!=expected:raise ValueError('checkpoint identity mismatch')
    paths=sorted((root/'PNGImages').glob('*.png'))
    if len(paths)<12:raise ValueError('dataset missing')
    selected=[paths[i] for i in np.linspace(0,len(paths)-1,12,dtype=int)]
    if split=='holdout':
        remaining=[p for p in paths if p not in selected]
        if len(remaining)<12:raise ValueError('holdout unavailable')
        selected=[remaining[i] for i in np.linspace(0,len(remaining)-1,12,dtype=int)]
    elif split!='regression':raise ValueError('unknown split')
    t=time.perf_counter();model=sam_model(checkpoint);load_ms=(time.perf_counter()-t)*1000
    rows=[]
    with tempfile.TemporaryDirectory() as t:
        ppm=Path(t)/'frame.ppm'
        for p in selected:
            rgb=np.asarray(Image.open(p).convert('RGB'));mask_path=root/'PedMasks'/(p.stem+'_mask.png')
            labels=np.asarray(Image.open(mask_path))
            if labels.ndim!=2 or labels.shape!=rgb.shape[:2]:raise ValueError('indexed annotation required')
            h,w=rgb.shape[:2];scale=192/max(w,h);rw,rh=max(16,round(w*scale)),max(16,round(h*scale))
            im=cv.resize(rgb,(rw,rh),interpolation=cv.INTER_AREA)
            truth=[];truth_masks=[]
            for v in np.unique(labels):
                if v==0:continue
                m=np.uint8(labels==v);x,y,bw,bh=cv.boundingRect(m);truth.append([x/w,y/h,bw/w,bh/h])
                truth_masks.append(cv.resize(m,(rw,rh),interpolation=cv.INTER_NEAREST)>0)
            raw=f'P6\n{rw} {rh}\n255\n'.encode()+im.tobytes();ppm.write_bytes(raw)
            digest=hashlib.sha256(raw).hexdigest()
            start=time.perf_counter();native=json.loads(subprocess.run([exe,'region-rank-ppm',str(ppm)],check=True,capture_output=True,text=True,timeout=60).stdout);native_ms=(time.perf_counter()-start)*1000
            start=time.perf_counter();masks,profile=sam_masks(im,checkpoint,'batched',model=model);sam_ms=(time.perf_counter()-start)*1000
            sam=dict(provider='sam2',grid=[rw,rh],input_a_sha256=digest,masks=masks)
            start=time.perf_counter();fused=fuse(native,sam);fusion_ms=(time.perf_counter()-start)*1000
            bboxes={'native':[q['bbox'] for q in native['ranked_regions']],'sam2':[[q['bbox_px'][0]/rw,q['bbox_px'][1]/rh,q['bbox_px'][2]/rw,q['bbox_px'][3]/rh] for q in masks],'fusion':[q['bbox'] for q in fused['regions']]}
            wide_ms=None;wide_masks=[];wide_fusion=None
            if wide:
                start=time.perf_counter();wide_masks,_=sam_masks(im,checkpoint,'coverage',model=model,max_masks=32);wide_ms=(time.perf_counter()-start)*1000
                wide_fusion=fuse_wide(native,dict(sam,masks=wide_masks))
                bboxes['sam2_wide']=[[q['bbox_px'][0]/rw,q['bbox_px'][1]/rh,q['bbox_px'][2]/rw,q['bbox_px'][3]/rh] for q in wide_masks]
                bboxes['fusion_wide']=[q['bbox'] for q in wide_fusion['regions']]
                layered=fuse_sandwich(native,sam,dict(sam,masks=wide_masks))
                bboxes['fusion_sandwich_wide']=[q['bbox'] for q in layered['regions']]
            high=cv.resize(rgb,(rw*2,rh*2),interpolation=cv.INTER_AREA)
            high_raw=f'P6\n{rw*2} {rh*2}\n255\n'.encode()+high.tobytes()
            high_ppm=Path(t)/'high.ppm';high_ppm.write_bytes(high_raw)
            compare=json.loads(subprocess.run([exe,'region-rank-sandwich-ppm',str(high_ppm)],check=True,capture_output=True,text=True,timeout=60).stdout)
            if compare['input_a_sha256']!=hashlib.sha256(high_raw).hexdigest():raise ValueError('paired raster identity')
            bboxes['composition_baseline']=[q['bbox'] for q in compare['baseline']]
            bboxes['composition_sandwich']=[q['bbox'] for q in compare['sandwich']]
            counts={}
            for name,b in bboxes.items():
                for k in ((1,2,4,8,16,32) if name.endswith('_wide') else (1,2,4,8)):
                    a=b[:k];tp=match(truth,a);counts[f'{name}_top{k}']=dict(tp=tp,fp=len(a)-tp,fn=len(truth)-tp,image_hit=int(tp>0))
            primary=[fused['primary']['bbox']] if fused['primary'] else [];tp=match(truth,primary);counts['fusion_consensus']=dict(tp=tp,fp=len(primary)-tp,fn=len(truth)-tp,image_hit=int(tp>0))
            pred_masks=[cv.imdecode(np.frombuffer(bytes.fromhex(m['mask_png_hex']),np.uint8),0)>0 for m in masks]
            best=[max((float(np.count_nonzero(a&b)/max(1,np.count_nonzero(a|b))) for b in pred_masks),default=0.) for a in truth_masks]
            wide_decoded=[cv.imdecode(np.frombuffer(bytes.fromhex(m['mask_png_hex']),np.uint8),0)>0 for m in wide_masks]
            wide_best=[max((float(np.count_nonzero(a&b)/max(1,np.count_nonzero(a|b))) for b in wide_decoded),default=0.) for a in truth_masks] if wide else []
            rows.append(dict(wide_ms=wide_ms,wide_mask_count=len(wide_masks),wide_mask_best_iou=wide_best,image=p.name,image_sha256=sha(p),annotation_sha256=sha(mask_path),grid=[rw,rh],truth_count=len(truth),counts=counts,mask_best_iou=best,native_ms=native_ms,sam_ms=sam_ms,fusion_ms=fusion_ms))
    metrics={}
    for key in rows[0]['counts']:
        d={k:sum(q['counts'][key][k] for q in rows) for k in ('tp','fp','fn','image_hit')};metrics[key]=dict(**d,image_hit_rate=d['image_hit']/len(rows),precision=d['tp']/max(1,d['tp']+d['fp']),recall=d['tp']/max(1,d['tp']+d['fn']))
    vals=[v for q in rows for v in q['mask_best_iou']]
    wide_vals=[v for q in rows for v in q['wide_mask_best_iou']]
    return dict(split=split,wide=wide,wide_mask_oracle_recall_05=float(np.mean(np.array(wide_vals)>=.5)) if wide_vals else None,median_wide_ms=float(np.median([q['wide_ms'] for q in rows])) if wide else None,scope='12 fixed Penn-Fudan photos, pedestrian-target annotations only, no tuning; box IoU .5 one-to-one; mask oracle is not instance accuracy',images=len(rows),objects=len(vals),metrics=metrics,mask_oracle_mean_iou=float(np.mean(vals)),mask_oracle_recall_05=float(np.mean(np.array(vals)>=.5)),model_load_ms=load_ms,median_native_ms=float(np.median([q['native_ms'] for q in rows])),median_sam_ms=float(np.median([q['sam_ms'] for q in rows])),median_fusion_ms=float(np.median([q['fusion_ms'] for q in rows])),rows=rows)
if __name__=='__main__':
    r=run(str(Path(sys.argv[1]).resolve()),Path(sys.argv[2]),Path(sys.argv[3]),sys.argv[4],wide='--wide' in sys.argv[6:],split='holdout' if '--holdout' in sys.argv[6:] else 'regression');Path(sys.argv[5]).write_text(json.dumps(r,indent=2));print(json.dumps({k:v for k,v in r.items() if k!='rows'}))
