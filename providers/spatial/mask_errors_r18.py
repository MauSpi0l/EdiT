"""R18 attribution on one-to-one matched masks. Labels ONLY used after inference.
Each missed target assigned a diagnostic stage; oracle counts are not deployable.
"""
from mask_cooperation_r18 import mask_iou,strict,choose
from small_regions import iou

def assign(truth,pred,metric,threshold=.5):
    # Max cardinality bipartite matching; prefer larger overlap for stable
    # diagnostics, but do not conflate it with maximum-weight assignment.
    edges=[[j for value,j in sorted(((metric(a,b),j) for j,b in enumerate(pred)),key=lambda v:(-v[0],v[1])) if value>=threshold] for a in truth]
    owner={}
    def add(i,seen):
        for j in edges[i]:
            if j in seen:continue
            seen.add(j)
            if j not in owner or add(owner[j],seen):owner[j]=i;return True
        return False
    for i in range(len(truth)):add(i,set())
    return {i:j for j,i in owner.items()}

def diagnose(boxes,truth,rows,selected):
    masks=[q['mask'] for q in selected]
    hits=assign(truth,masks,mask_iou);used=set(hits.values())
    reasons={};fp={}
    for i,m in enumerate(truth):
        if i in hits:continue
        eligible=[r for r in rows if iou(boxes[i],r['bbox'])>=.5]
        all_raw=[q for r in eligible for q in r['raw']+r['retry']]
        any_raw=[q for r in rows for q in r['raw']+r['retry']]
        valid=[q for q in all_raw if mask_iou(m,q['mask'])>=.5]
        if any(mask_iou(m,q['mask'])>=.5 for q in selected):
            reason='assignment_conflict'
        elif not eligible:
            reason='box_not_covered'
        elif not valid:
            reason='mask_wrong_extent_or_prompt' if any(mask_iou(m,q['mask'])>=.5 for q in any_raw) else 'no_correct_raw_mask'
        elif not any(strict(q) for q in valid):
            reason='strict_gate_or_recovery_selection'
        else:reason='ranking_or_duplicate_suppression'
        reasons[reason]=reasons.get(reason,0)+1
    for j,p in enumerate(masks):
        if j in used:continue
        best=max((mask_iou(m,p) for m in truth),default=0.)
        reason='duplicate_or_assignment_conflict' if best>=.5 else ('partial_or_wrong_extent' if best>=.1 else 'background_or_wrong_object')
        fp[reason]=fp.get(reason,0)+1
    tp=len(hits)
    assert sum(reasons.values())==len(truth)-tp and sum(fp.values())==len(masks)-tp
    return dict(tp=tp,fp=len(masks)-tp,fn=len(truth)-tp,fn_reasons=reasons,fp_reasons=fp)

def oracle(truth,rows,include_retry=False,filtered=False):
    pool=[q['mask'] for r in rows for q in (r['raw']+r['retry'] if include_retry else r['raw']) if not filtered or strict(q)]
    return len(assign(truth,pool,mask_iou))

def prompt_oracle(truth,rows,include_retry=False,filtered=False):
    """One output per prompt; distinct from unlimited raw-mask pool ceiling."""
    pools=[[q['mask'] for q in (r['raw']+r['retry'] if include_retry else r['raw']) if not filtered or strict(q)] for r in rows]
    return len(assign(truth,pools,lambda a,p:max((mask_iou(a,b) for b in p),default=0.)))
