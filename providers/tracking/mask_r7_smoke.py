"""Real SAM2 preflight before dataset downloads. CPU trace is diagnostic only."""
import argparse,json,time
from pathlib import Path
import numpy as np
from mask_t10_bench import sam_model,sha
from semantic_masks_r19 import gather
from learned_provider import torch_cpu

def main():
    p=argparse.ArgumentParser()
    p.add_argument('--sam',required=True);p.add_argument('--sha',required=True);p.add_argument('--output',required=True);p.add_argument('--trace')
    a=p.parse_args()
    if sha(a.sam)!=a.sha:raise ValueError('checkpoint identity')
    torch=torch_cpu();t=time.perf_counter();model=sam_model(a.sam);load_ms=(time.perf_counter()-t)*1000
    from sam2.sam2_image_predictor import SAM2ImagePredictor
    rgb=np.random.default_rng(314).integers(0,70,(96,96,3),dtype=np.uint8)
    rgb[8:40,8:40]=[220,45,30];rgb[48:88,48:88]=[35,200,70]
    boxes=np.float32([[8,8,40,40],[48,48,88,88]])
    pred=SAM2ImagePredictor(model)
    with torch.inference_mode():
        pred.set_image(rgb)
        single=[pred.predict(box=b,multimask_output=True) for b in boxes]
        grouped=pred.predict(box=boxes,multimask_output=True)
    for v in single:
        assert v[0].shape==(3,96,96) and v[1].shape==(3,) and v[2].ndim==3
    assert grouped[0].shape==(2,3,96,96) and grouped[1].shape==(2,3) and grouped[2].ndim==4
    assert all(np.isfinite(x).all() for v in single+[grouped] for x in v)
    def iou(x,y):
        x=np.asarray(x,bool);y=np.asarray(y,bool);u=np.count_nonzero(x|y)
        return float(np.count_nonzero(x&y)/u) if u else 1.
    scores=[iou(x,y) for i,v in enumerate(single) for x,y in zip(v[0],grouped[0][i])]
    sel={'regions':[{'bbox':[float(x/96),float(y/96),float((xx-x)/96),float((yy-y)/96)]} for x,y,xx,yy in boxes]}
    one,stats=gather(rgb,{'regions':sel['regions'][:1]},model,decoder_batch=1)
    both,batch=gather(rgb,sel,model,decoder_batch=4)
    assert [x['prompt'] for x in one]==[0] and [x['prompt'] for x in both]==[0,1]
    assert stats['image_embeddings']==batch['image_embeddings']==1
    result=dict(model_sha256=a.sha,backend='torch_cpu',torch_version=torch.__version__,precision='fp32_default',model_load_ms=load_ms,queries=2,raw_mask_iou=scores,exact_raw_masks=all(np.array_equal(v[0],grouped[0][i]) for i,v in enumerate(single)),adapter_smoke=True,scope='synthetic real-model execution, not independent quality or performance certification')
    Path(a.output).write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result),flush=True)
    if a.trace:
        with torch.inference_mode(),torch.profiler.profile(activities=[torch.profiler.ProfilerActivity.CPU],record_shapes=True) as prof:
            pred.predict(box=boxes[0],multimask_output=True)
        prof.export_chrome_trace(a.trace)
if __name__=='__main__':main()
