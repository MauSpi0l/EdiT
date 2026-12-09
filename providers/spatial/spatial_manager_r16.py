"""R16 compatibility manager: exact pruning, global connectivity and tile halos.
No automatic edits. The cheap mask is only a preview candidate, never certified
semantic segmentation or alpha. Optional SAM fallback remains explicit.
"""
import hashlib
import numpy as np
from bounded_rank import bounded
from mser_recovery import mser_regions,proposals
from guided_local import refine_region
from semantic_sandwich import check
from small_regions import iou

def manage(rgb,native,classic,nano=None,tiny=None,intent=None,mask=False,budget=1024*1024):
    h,w=rgb.shape[:2]
    if rgb.dtype!=np.uint8 or rgb.shape!=(h,w,3) or not 16<=min(h,w) or max(h,w)>192:raise ValueError('raster')
    digest=hashlib.sha256(rgb.tobytes()).hexdigest()
    audit=[];semantic=[];components=[]
    q=bounded(native,classic,intent=intent);audit.append(dict(stage='geometry',search=q['search']))
    for det in (nano,tiny):
        if q['needs_recovery'] and det is not None:
            d=det.detect(rgb,digest);check(d,digest,[w,h]);semantic=d['regions']
            q=bounded(native,classic,semantic,intent=intent);audit.append(dict(stage=d['provider'],search=q['search']))
    # MSER is global and only invoked for uncertainty or explicit mask request.
    # It cannot be spatially pruned just because one tile has low salience.
    if q['needs_recovery'] or mask:
        components=mser_regions(rgb)
        audit.append(dict(stage='mser_global',components=len(components),tiles=False))
        if q['needs_recovery'] and (intent or {}).get('class_id') is None:
            q=bounded(native,classic,semantic,proposals(components),intent=intent)
            audit.append(dict(stage='recovery_rank',search=q['search']))
    refined=None
    if mask:
        refined=dict(state='needs_sam',reason='no_matching_component')
        if q['primary'] is not None and components:
            box=q['primary']['bbox']
            c=max(components,key=lambda p:iou(p['bbox'],box))
            if iou(c['bbox'],box)>=.5:
                refined=refine_region(rgb,c['mask'],box,budget)
                if 'mask' in refined:
                    import cv2 as cv
                    m=refined.pop('mask');ok,png=cv.imencode('.png',m*255)
                    if not ok:raise ValueError('mask encode')
                    refined.update(mask_png_hex=png.tobytes().hex(),mask_sha256=hashlib.sha256(png.tobytes()).hexdigest(),area=int(m.sum()))
        audit.append(dict(stage='guided',state=refined['state'],stats=refined.get('stats')))
    return dict(schema=1,provider='bounded_spatial_r16',grid=[w,h],pixel_sha256=digest,selection=q,mask=refined,audit=audit,applied=False)
