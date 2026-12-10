"""Consolidated 2D route: protected editorial selection, recall-first masks,
optional balanced verification and qualified R20 positive evidence.
No MSER, Guided Filter or cross-prompt mask dedup in this active route.
"""
import hashlib,time
import numpy as np
from selective_r19 import select
from semantic_masks_r19 import gather,choose,verify_masked
from mask_cooperation_r18 import encode
from positive_evidence_r20 import collect,classify,evidence
from semantic_sandwich import check

POLICIES=('editorial','coverage','balanced','adaptive','positive')
def qualification(report):
    """Preselected calibration winner only; no searching held-out results.
    Refuse promotion if any evaluation split loses TP or increases FP
    relative to R19 lazy, or aggregate precision/F1 falls below fixed R19 balanced.
    Scope is this benchmark only, not real-world certification."""
    winner=report['chosen'];variant=report.get('promotion_variant',winner);m=report['models'][winner];groups=report['results']
    if variant not in (winner,'positive_recovery'):raise ValueError('promotion variant')
    if variant=='positive_recovery' and m['profile'] not in ('geometry','scale'):raise ValueError('raw recovery features')
    reasons=[];totals={'candidate':[0,0,0],'balanced':[0,0,0]}
    for name in ('historical_additional','r19_holdout','new_holdout','final_holdout'):
        if name not in groups:reasons.append(name+':missing');continue
        g=groups[name];a=g[variant];raw=g['r19_lazy'];balanced=g['r19_masked']
        if a['tp']<raw['tp']:reasons.append(name+':lost_true_positive')
        if a['fp']>raw['fp']:reasons.append(name+':more_false_positive')
        for label,v in [('candidate',a),('balanced',balanced)]:
            for i,k in enumerate(('tp','fp','fn')):totals[label][i]+=v[k]
    def rates(v):
        tp,fp,fn=v;return tp/max(1,tp+fp),2*tp/max(1,2*tp+fp+fn)
    a,b=rates(totals['candidate']),rates(totals['balanced'])
    if a[0]<b[0] or a[1]<b[1]:reasons.append('aggregate_below_balanced')
    return dict(eligible=not reasons,profile=winner,variant=variant,route=m['route'],reasons=reasons,scope='fixed same-dataset evaluation only')

def partition(qs,policy,masked=None):
    if policy not in ('coverage','balanced','adaptive'):raise ValueError('mask policy')
    accepted=[];review=[]
    if masked is not None and len(masked)!=len(qs):raise ValueError('evidence count')
    for i,q in enumerate(qs):
        score=q['semantic_score'];ev=None if masked is None else masked[i]
        if policy=='coverage':ok=True;reason='coverage'
        elif policy=='balanced':ok=ev is not None and ev['semantic_score']>=.55;reason='masked_confirmation'
        else:
            # Fixed experimental cascade; no learned thresholds or labels.
            # Strong original evidence needs no extra detector call.
            ok=score>=.70 or (score>=.20 and ev is not None and ev['semantic_score']>=.55)
            reason='original_support' if score>=.70 else 'masked_confirmation'
        v=dict(q,verification=reason,masked_evidence=ev)
        (accepted if ok else review).append(v)
    return accepted,review

def recover_raw(candidates,alternatives,model):
    """Preserve accepted masks; only fill unconfirmed prompts from cached
    valid decoder alternatives. Geometry/scale models only; no union shortcut."""
    if model['profile'] not in ('geometry','scale'):raise ValueError('raw recovery requires geometry features')
    a,b=classify(candidates,model,model['threshold']);occupied={q['prompt'] for q in a}
    by={}
    for q in alternatives:
        if q['prompt'] in occupied:continue
        score=evidence(model,q['positive_features'])
        if score>=model['threshold'] and (q['prompt'] not in by or score>by[q['prompt']]['positive_score']):
            by[q['prompt']]=dict(q,positive_score=score,accept_reason='cached_raw_recovery')
    a.extend(by.values());a.sort(key=lambda q:q['prompt'])
    # Retain rejected original masks as alternative evidence, not new objects.
    b=[dict(q,review_reason='superseded_alternative' if q['prompt'] in by else 'unconfirmed') for q in b]
    return a,b

def process(rgb,native,classic,nano=None,tiny=None,intent=None,sam=None,policy='editorial',mask_scope='all',positive_model=None,high=None,decoder_batch=1):
    if policy not in POLICIES or mask_scope not in ('primary','all'):raise ValueError('policy or scope')
    target=(intent or {}).get('class_id')
    if policy!='editorial' and (type(target)!=int or not 0<=target<80 or sam is None or nano is None):raise ValueError('conditioned masks require explicit class, Nano and SAM')
    if policy=='positive' and (positive_model is None or positive_model['target_class']!=target):raise ValueError('positive model/class')
    # Explicit class is not a guess about the user's editorial preference.
    selected=select(rgb,native if target is None else [],classic if target is None else [],nano,tiny,intent)
    q=selected['selection'];result=dict(selection=q,calls=selected['calls'],rank_audit=selected['rank_audit'],pixel_sha256=selected['pixel_sha256'],grid=selected['grid'],accepted=[],review=[],stats={},applied=False)
    if policy=='editorial':return result
    if mask_scope=='primary':q=dict(q,regions=q['regions'][:1])
    detections=selected['semantic_detections'];t=time.perf_counter()
    if policy=='positive':
        # The classifier was fitted for all selected prompts and a union of
        # masks; primary-only has a different evidence distribution.
        if mask_scope!='all':raise ValueError('positive profile requires all scope')
        alts=[] if positive_model.get('recover_raw') else None
        candidates,stats=collect(rgb,high,q,detections,nano,sam,target,high_mode=positive_model['route']=='high',union_mode=positive_model['profile'] in ('union','all'),alternatives=alts)
        accepted,review=recover_raw(candidates,alts,positive_model) if alts is not None else classify(candidates,positive_model,positive_model['threshold'])
    else:
        rows,stats=gather(rgb,q,sam,'lazy',decoder_batch=decoder_batch)
        candidates,_=choose(rows,detections,target)
        masked=None;stats['masked_ms']=0.;stats['masked_calls']=0
        if policy=='balanced' or (policy=='adaptive' and any(.20<=p['semantic_score']<.70 for p in candidates)):
            masked,stats['masked_ms']=verify_masked(rgb,candidates,nano,target)
            stats['masked_calls']=int(bool(candidates))
        accepted,review=partition(candidates,policy,masked)
        stats['unresolved_prompts']=[r['prompt'] for r in rows if not any(p['prompt']==r['prompt'] for p in candidates)]
    stats['mask_pipeline_ms']=(time.perf_counter()-t)*1000
    result.update(accepted=[encode(p) for p in accepted],review=[encode(p) for p in review],stats=stats)
    return result
