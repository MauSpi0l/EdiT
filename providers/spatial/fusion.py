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
