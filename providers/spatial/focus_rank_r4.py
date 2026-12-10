"""R4 intent-conditioned alternatives. Baseline is immutable. Explicit identity
is a constraint, not a new independent vote. No probabilities or auto apply."""
from small_regions import iou
from scene_composition_r1 import require

def focus_rank(frame,primary):
    require(type(primary)==int and primary>0,'primary identity')
    matches=[o for o in frame['measured_objects'] if o['id']==primary]
    require(len(matches)<=1,'duplicate primary')
    base=frame['review_rank']['regions'] if frame.get('review_rank') is not None else [dict(bbox=b,source='native_rank') for b in frame['original_ranked_regions']]
    if not matches:return dict(state='unresolved_primary',primary=None,regions=[],reference=base)
    o=matches[0]
    # Keep the measured identity even when a near-identical native proposal
    # would otherwise suppress it during the consensus search.
    first=dict(bbox=o['bbox'],source='explicit_primary_surface',track_id=primary,mask_sha256=o['mask_sha256'])
    alt=[first]+[p for p in base if iou(p['bbox'],first['bbox'])<.95][:7]
    return dict(state='explicit_identity_review',primary=first,regions=alt,reference=base)

def compare(report,primary):
    out=[]
    for f in report['frames']:
        q=focus_rank(f,primary)
        out.append(dict(**f,focus_rank=q))
    return dict(report,frames=out,focus_audit=dict(observed=sum(f['focus_rank']['primary'] is not None for f in out),abstained=sum(f['focus_rank']['primary'] is None for f in out),new_inferences=0,baseline_unchanged=True))
