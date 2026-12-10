"""R17 conservative selection: exact R15 Nano path, optional MSER recovery
shelf. Recovery never changes the certified top-eight automatically."""
import hashlib
import numpy as np
from bounded_rank import bounded
from semantic_sandwich import check
from mser_recovery import mser_regions,proposals
from small_regions import iou

def select(rgb,native,classic,nano=None,tiny=None,intent=None,recovery=False):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(h,w) or max(h,w)>192:raise ValueError('raster')
    digest=hashlib.sha256(rgb.tobytes()).hexdigest();q=bounded(native,classic,intent=intent);audit=[q['search']];calls=[]
    target=(intent or {}).get('class_id')
    if q['needs_recovery'] and nano is not None:
        d=nano.detect(rgb,digest);check(d,digest,[w,h]);q=bounded(native,classic,d['regions'],intent=intent);audit.append(q['search']);calls.append(d['provider'])
    # Tiny is a fallback only when no explicit target is found, never a
    # replacement vote on a nonempty Nano result. For free composition use
    # Nano or Tiny (if Nano is not configured), not both by default.
    if tiny is not None and q['needs_recovery'] and (nano is None or (target is not None and q['primary'] is None)):
        d=tiny.detect(rgb,digest);check(d,digest,[w,h]);q=bounded(native,classic,d['regions'],intent=intent);audit.append(q['search']);calls.append(d['provider'])
    extra=[]
    if recovery and q['needs_recovery'] and target is None:
        for p in proposals(mser_regions(rgb)):
            if all(iou(p['bbox'],a['bbox'])<.65 for a in q['regions']):
                extra.append(p)
                if len(extra)==4:break
        calls.append('mser_global')
    return dict(selection=q,recovery_candidates=extra,calls=calls,rank_audit=audit,pixel_sha256=digest,grid=[w,h],applied=False)
