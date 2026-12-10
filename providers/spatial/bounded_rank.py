"""R16 exact bounded rank search. Same R15 objective and stable tie order.
Only provable rank bounds used; no annotation, semantic probability or approximation.
"""
import heapq,math
from small_regions import iou
from fusion import valid_box
from intent_resolution import inside,resolve

def bounded(native,classic,semantic=(),extra=(),intent=None,limit=8,memo=None):
    intent={} if intent is None else intent
    if intent or not 1<=limit<=24:
        # Preserve strict R15 intent validation and class-first semantics.
        return dict(resolve(native,classic,semantic,extra,intent,limit),search=dict(mode='intent_fallback'))
    hits=misses=0
    def overlap(a,b):
        nonlocal hits,misses
        if memo is None:return iou(a,b)
        key=tuple(sorted((tuple(a),tuple(b))))
        if key in memo:hits+=1;return memo[key]
        misses+=1;value=iou(a,b)
        if len(memo)<16384:memo[key]=value
        return value
    groups=[list(native),list(classic),list(semantic),list(extra)]
    for g in groups:
        if len(g)>32 or any(not valid_box(p['bbox']) for p in g):raise ValueError('proposal geometry')
    if any(type(p.get('class_id'))!=int or not 0<=p['class_id']<80 or not math.isfinite(p.get('confidence',-1)) or not 0<=p['confidence']<=1 for p in groups[2]):raise ValueError('semantic evidence')
    candidates=[]
    for g in groups:
        for p in g:
            if not any(overlap(p['bbox'],q['bbox'])>=.95 for q in candidates):candidates.append(p)
    stats=dict(mode='exact_lazy_rank_bounds',candidates=len(candidates),rank_iou_evaluations=0,exhaustive_rank_iou_evaluations=len(candidates)*sum(map(len,groups)),completed_candidates=0)
    heap=[]
    # Rank-1 IoU is a lower bound. Every lower-ranked contribution is <=1/2.
    # For singleton/empty shelves the bound is exact.
    for idx,p in enumerate(candidates):
        supports=[];upper=[]
        for g in groups:
            s=overlap(p['bbox'],g[0]['bbox']) if g else 0.
            stats['rank_iou_evaluations']+=int(bool(g))
            supports.append(s);upper.append(max(s,.5) if len(g)>1 else s)
        bound=sum(upper[:3])+.25*upper[3]
        heapq.heappush(heap,(-bound,idx,False,supports))
    kept=[]
    while heap:
        neg,idx,done,s=heapq.heappop(heap);p=candidates[idx];b=p['bbox']
        if not done:
            for k,g in enumerate(groups):
                for j,q in enumerate(g[1:],2):
                    # IoU <=1; remaining ranks cannot beat current max.
                    if 1/j<=s[k]:break
                    stats['rank_iou_evaluations']+=1
                    s[k]=max(s[k],overlap(b,q['bbox'])/j)
            score=sum(s[:3])+.25*s[3];stats['completed_candidates']+=1
            heapq.heappush(heap,(-score,idx,True,s))
            continue
        if all(overlap(b,q['bbox'])<.85 for q in kept):
            kept.append(dict(p,evidence_score=-neg,rank_support=s))
        # Always compute top two retained candidates to reproduce the R15
        # margin for limit>=2. For limit=1 R15 compares against zero.
        if len(kept)==limit:break
    if memo is not None:stats.update(cache_hits=hits,unique_iou_evaluations=misses)
    stats['uncompleted_candidates']=len(candidates)-stats['completed_candidates']
    if not kept:return dict(state='unresolved',primary=None,regions=[],probability=None,margin=0.,needs_recovery=True,search=stats)
    margin=kept[0]['evidence_score']-(kept[1]['evidence_score'] if len(kept)>1 else 0.)
    return dict(state='rank_consensus',primary=kept[0],regions=kept,probability=None,margin=margin,needs_recovery=margin<.35 or sum(s>=.5 for s in kept[0]['rank_support'][:3])<2,search=stats)
