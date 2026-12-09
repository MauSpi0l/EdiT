"""R19 protected free ranking, explicit class path, no MSER."""
import hashlib
import numpy as np
from bounded_rank import bounded
from semantic_sandwich import check

def select(rgb,native,classic,nano=None,tiny=None,intent=None):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(h,w) or max(h,w)>192:raise ValueError('raster')
    digest=hashlib.sha256(memoryview(np.ascontiguousarray(rgb))).hexdigest()
    memo={};target=(intent or {}).get('class_id');calls=[];dets=[]
    q=bounded(native,classic,intent=intent,memo=memo);audit=[q['search']]
    for d in (nano,tiny):
        if d is None or not q['needs_recovery']:continue
        if calls and (target is None or q['primary'] is not None):break
        x=d.detect(rgb,digest);check(x,digest,[w,h]);dets=x['regions'];calls.append(x['provider'])
        q=bounded(native,classic,dets,intent=intent,memo=memo);audit.append(q['search'])
    return dict(selection=q,calls=calls,rank_audit=audit,semantic_detections=dets,pixel_sha256=digest,grid=[w,h],applied=False)
