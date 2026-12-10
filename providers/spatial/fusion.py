"""Identity-bound proposal fusion. Scores are heuristic, not calibrated probabilities."""
from small_regions import iou
import math
def valid_box(b):
    return len(b)==4 and all(math.isfinite(x) for x in b) and min(b[:2])>=0 and min(b[2:])>0 and b[0]+b[2]<=1.00001 and b[1]+b[3]<=1.00001
def fuse(native,sam):
    if native['provider']!='native_rank' or sam['provider']!='sam2' or native['grid']!=sam['grid'] or native['input_a_sha256']!=sam['input_a_sha256']:raise ValueError('evidence identity mismatch')
    w,h=native['grid'];n=native['ranked_regions'];m=sam['masks']
    if len(n)>8 or len(m)>8 or not 3<=min(w,h) or max(w,h)>192:raise ValueError('proposal budget')
    candidates=[]
    for j,q in enumerate(m):
        x,y,bw,bh=q['bbox_px'];b=[x/w,y/h,bw/w,bh/h]
        if not valid_box(b):raise ValueError('mask bounds')
        score=q['predicted_iou']*q['stability']
        if not math.isfinite(score) or not 0<=score<=1:raise ValueError('model score')
        agreement=max((iou(b,p['bbox']) for p in n),default=0.)
        # Require native geometry agreement to label consensus, not to erase
        # a neural-only proposal (small objects may not have native support).
        candidates.append(dict(bbox=b,score=.75*score+.25*agreement,agreement=agreement,state='consensus' if agreement>=.5 else 'neural_only',sam_index=j))
    for p in n:
        if not valid_box(p['bbox']) or not math.isfinite(p['score']):raise ValueError('native bounds')
        if all(iou(p['bbox'],q['bbox'])<.55 for q in candidates):
            candidates.append(dict(bbox=p['bbox'],score=.5*max(0.,min(1.,p['score'])),agreement=0.,state='native_only',sam_index=None))
    candidates.sort(key=lambda q:-q['score'])
    out=[]
    for q in candidates:
        if all(iou(q['bbox'],p['bbox'])<.75 for p in out):out.append(q)
        if len(out)==8:break
    return dict(schema=1,provider='fusion',input_a_sha256=native['input_a_sha256'],grid=native['grid'],regions=out,primary=out[0] if out and out[0]['state']=='consensus' else None,scope='class-agnostic ranked proposals; abstains from primary without cross-provider evidence; not calibrated')

def fuse_wide(native,sam,max_output=32):
    """Experimental coverage route. Preserve real masks through NMS; bbox agreement
    is only cross-provider evidence, not mask consensus or semantic classification."""
    import cv2 as cv
    import numpy as np
    if native['provider']!='native_rank' or sam['provider']!='sam2' or native['grid']!=sam['grid'] or native['input_a_sha256']!=sam['input_a_sha256']:
        raise ValueError('evidence identity mismatch')
    w,h=native['grid'];n=native['ranked_regions'];m=sam['masks']
    if not isinstance(max_output,int) or not 1<=max_output<=32 or len(n)>8 or len(m)>32 or not 3<=min(w,h) or max(w,h)>192:
        raise ValueError('proposal budget')
    for p in n:
        if not valid_box(p['bbox']) or not math.isfinite(p['score']):raise ValueError('native bounds')
    candidates=[]
    for j,q in enumerate(m):
        raw=q['mask_png_hex']
        if len(raw)>196608:raise ValueError('mask byte budget')
        # PNG header geometry is checked before decode to bound allocation.
        bts=bytes.fromhex(raw)
        if len(bts)<24 or bts[:8]!=b'\x89PNG\r\n\x1a\n' or int.from_bytes(bts[16:20],'big')!=w or int.from_bytes(bts[20:24],'big')!=h:raise ValueError('mask grid')
        decoded=cv.imdecode(np.frombuffer(bts,np.uint8),0)
        if decoded is None or decoded.shape!=(h,w) or not np.isin(decoded,[0,255]).all():raise ValueError('mask raster')
        mask=decoded>0;area=int(mask.sum())
        if not 0<area<w*h or area!=q['area']:raise ValueError('mask area')
        x,y,bw,bh=cv.boundingRect(mask.astype(np.uint8));b=[x/w,y/h,bw/w,bh/h]
        if len(q['bbox_px'])!=4 or any(not math.isfinite(v) or abs(v-k)>1.01 for v,k in zip(q['bbox_px'],(x,y,bw,bh))):raise ValueError('mask geometry mismatch')
        p,s=q['predicted_iou'],q['stability']
        if not all(math.isfinite(v) and 0<=v<=1 for v in (p,s)):raise ValueError('model score')
        agreement=max((iou(b,a['bbox']) for a in n),default=0.)
        score=.80*p*s+.20*agreement
        candidates.append((dict(bbox=b,score=score,agreement=agreement,state='consensus' if agreement>=.5 else 'neural_only',sam_index=j),mask))
    for p in n:
        if all(iou(p['bbox'],q['bbox'])<.55 for q,_ in candidates):
            candidates.append((dict(bbox=p['bbox'],score=.5*max(0.,min(1.,p['score'])),agreement=0.,state='native_only',sam_index=None),None))
    candidates.sort(key=lambda v:-v[0]['score'])
    out=[]
    def overlap(a,b):
        if a[1] is None or b[1] is None:return iou(a[0]['bbox'],b[0]['bbox'])
        return np.count_nonzero(a[1]&b[1])/max(1,np.count_nonzero(a[1]|b[1]))
    for item in candidates:
        if all(overlap(item,p)<.85 for p in out):out.append(item)
        if len(out)==max_output:break
    regions=[q for q,_ in out]
    return dict(schema=1,provider='fusion_wide',input_a_sha256=native['input_a_sha256'],grid=native['grid'],regions=regions,primary=regions[0] if regions and regions[0]['state']=='consensus' else None,scope='class-agnostic proposals; real-mask NMS; box-only cross-provider agreement')

def fuse_sandwich(native,fast,wide,max_output=32):
    """Preserve certified fast priority; use wide masks only for recovery coverage.
    No cross-provider score equivalence, no automatic journal application."""
    import cv2 as cv
    import numpy as np
    if not 8<=max_output<=32:raise ValueError('sandwich budget')
    # Both paths independently validate image/mask evidence before arbitration.
    fuse_wide(native,fast)
    w=fuse_wide(native,wide)
    baseline=fuse(native,fast)
    def wrap(q,source):
        q=dict(q,layer=source)
        masks=fast['masks'] if source=='fast' else wide['masks']
        idx=q['sam_index']
        m=None if idx is None else cv.imdecode(np.frombuffer(bytes.fromhex(masks[idx]['mask_png_hex']),np.uint8),0)>0
        return q,m
    kept=[wrap(q,'fast') for q in baseline['regions']]
    def duplicate(a,b):
        if a[1] is None or b[1] is None:return iou(a[0]['bbox'],b[0]['bbox'])>=.75
        return np.count_nonzero(a[1]&b[1])/max(1,np.count_nonzero(a[1]|b[1]))>=.85
    for q in w['regions']:
        if len(kept)>=max_output:break
        x=wrap(q,'wide')
        if not any(duplicate(x,p) for p in kept):kept.append(x)
    return dict(schema=1,provider='fusion_sandwich',grid=native['grid'],input_a_sha256=native['input_a_sha256'],regions=[q for q,_ in kept],primary=baseline['primary'],fast_count=len(baseline['regions']),scope='fast priority preserved; wide recovery only; no semantic target')
