"""Compare masks one-to-one; detailed is a reference, not ground truth."""
import json,sys,cv2 as cv,numpy as np
from pathlib import Path
def read(path):
    r=json.loads(Path(path).read_text())
    masks=[cv.imdecode(np.frombuffer(bytes.fromhex(m['mask_png_hex']),np.uint8),0)>0 for m in r['masks']]
    return r,masks
def compare(ref,cand):
    a,x=ref;b,y=cand
    if a['input_a_sha256']!=b['input_a_sha256'] or a['checkpoint_sha256']!=b['checkpoint_sha256']:raise ValueError('different inputs')
    iou=[[np.count_nonzero(p&q)/max(1,np.count_nonzero(p|q)) for q in y] for p in x]
    # DP over at most eight masks, maximum total overlap with distinct assignments.
    from functools import lru_cache
    @lru_cache(None)
    def best(i,used):
        if i==len(x):return 0.,()
        score,rest=best(i+1,used);result=(score,(0.,)+rest)
        for j in range(len(y)):
            if used&(1<<j):continue
            tail,assign=best(i+1,used|(1<<j));value=float(iou[i][j])+tail
            if value>result[0]:result=(value,(float(iou[i][j]),)+assign)
        return result
    _,values=best(0,0)
    return dict(profile=b['quality'],masks=len(y),elapsed_ms=b['elapsed_ms'],relative_speed=a['elapsed_ms']/max(b['elapsed_ms'],1e-6),matched_at_05=sum(v>=.5 for v in values),matched_at_095=sum(v>=.95 for v in values),min_iou=min(values,default=0.),mean_iou=float(np.mean(values)) if values else None,reference_count=len(x))
if __name__=='__main__':
    ref=read(sys.argv[1]);rows=[compare(ref,read(p)) for p in sys.argv[3:]]
    result=dict(scope='same-frame mask agreement vs detailed SAM2, not annotated accuracy',reference_elapsed_ms=ref[0]['elapsed_ms'],rows=rows)
    Path(sys.argv[2]).write_text(json.dumps(result,indent=2));print(json.dumps(result))
