"""Synthetic RGB translation fixture, independent analytic reprojection truth."""
import json,sys,tempfile
from pathlib import Path
import numpy as np
import cv2 as cv
from scene_projective_r3 import run,sha
def main():
    output=Path(sys.argv[1]).resolve();w=h=192
    rng=np.random.default_rng(314);g=rng.integers(0,256,(h,w),dtype=np.uint8)
    g=cv.GaussianBlur(g,(3,3),.6);rgb=cv.cvtColor(g,cv.COLOR_GRAY2RGB)
    shifted=cv.warpAffine(rgb,np.float32([[1,0,4],[0,1,3]]),(w,h))
    frames=[rgb,shifted,rgb,rgb];hashes=[sha(a.tobytes()) for a in frames]
    poly=np.float32([[24,24],[166,24],[166,166],[24,166]])
    rows=[]
    for i in range(4):
        x,y=(4,3) if i==1 else (0,0)
        rs=[[j*w+16+x,160] for j in range(16+y,176+y)]
        rows.append(dict(frame=i,items=[dict(id=1,state='semantic_anchor',uncertainty=0.,measured_index=0,mask_runs=rs)]))
    with tempfile.TemporaryDirectory() as td:
        p=Path(td);m=dict(source_sha256='a'*64,width=w,height=h,raster_sha256=hashes)
        (p/'manifest.json').write_text(json.dumps(m));(p/'frames.rgb').write_bytes(b''.join(a.tobytes() for a in frames))
        r=dict(m,association='partition_parallel',applied=False,frames=rows,measured=[dict(frame=i,observations=[dict(id=1,detection_index=0)]) for i in range(4)])
        (p/'report.json').write_text(json.dumps(r));v=run(p,p/'report.json',1,0,poly,{3})
        states=[f['state'] for f in v['frames']]
        assert states==['explicit_anchor','projective_review_candidate','exact_reuse','unresolved'],states
        got=np.asarray(v['frames'][1]['polygon_px']);err=np.linalg.norm(got-poly-[4,3],axis=1)
        assert float(err.max())<=1.,err
        assert v['feature_calls']==2 and v['exact_reuse']==1
        result=dict(report=v,max_corner_error_px=float(err.max()),rmse_corner_error_px=float(np.sqrt(np.mean(err**2))),scope='synthetic textured planar translation, not real scene performance')
        output.write_text(json.dumps(result,indent=2));print(output.read_text())
if __name__=='__main__':main()
