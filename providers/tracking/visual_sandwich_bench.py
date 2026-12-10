"""PR015 B visual audit: held-out-in-time MOT17 excerpts; no GT at inference.
Mask box quality is not independent pixel accuracy. Research-only corpus.
"""
import argparse,configparser,hashlib,json,tempfile,time
from pathlib import Path
import cv2 as cv
import numpy as np
import trackeval
from scipy.optimize import linear_sum_assignment
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,sam_model,sha,expand
from track_video_t01 import camera
from mot_t06_bench import call,native_eval,prepare
from mot_editor_bench import export,capacity,continuity
from sandwich_observation import run as associate,iou,selftest
from spatial_evidence_r2 import describe
from trackeval_lite import summarize

def resize(rgb,limit):
    h,w=rgb.shape[:2];s=min(1.,limit/max(h,w))
    return np.ascontiguousarray(cv.resize(rgb,(max(1,round(w*s)),max(1,round(h*s))),interpolation=cv.INTER_AREA))

def observations(det,rgb,tiles=False,base=None,cache=None):
    h,w=rgb.shape[:2]
    if base is None:base=[dict(d,source='global') for d in det.detect(resize(rgb,768),threshold=.1)['regions'] if d['class_id']==0]
    candidates=base.copy()
    if tiles:
        # Four overlapping tiles. Preserve actual measured boxes, not averages.
        tw,th=round(w*.65),round(h*.65)
        for y in (0,h-th):
            for x in (0,w-tw):
                for d in det.detect(resize(rgb[y:y+th,x:x+tw],768),threshold=.1)['regions']:
                    if d['class_id']!=0:continue
                    a,b,c,e=d['bbox']
                    if (x>0 and a<.02) or (y>0 and b<.02) or (x+tw<w and a+c>.98) or (y+th<h and b+e>.98):continue
                    box=[(x+a*tw)/w,(y+b*th)/h,c*tw/w,e*th/h]
                    if box[0]+box[2]>1.000001 or box[1]+box[3]>1.000001:continue
                    candidates.append(dict(d,bbox=box,source='tile'))
    kept=[]
    for d in sorted(candidates,key=lambda q:(-q['confidence'],q['source'])):
        if not any(iou(d['bbox'],z['bbox'])>=.55 for z in kept):kept.append(d)
    audit=dict(global_count=len(base),raw_candidates=len(candidates),retained=min(32,len(kept)),cap_dropped=max(0,len(kept)-32),suppressed=len(candidates)-len(kept),tile_retained=sum(d['source']=='tile' for d in kept[:32]),tile_only=sum(d['source']=='tile' and not any(iou(d['bbox'],z['bbox'])>=.5 for z in base) for d in kept[:32]))
    if cache is None:cache={}
    rows=[]
    for d in kept[:32]:
        key=tuple(d['bbox'])
        if key not in cache:cache[key]=dict(appearance=appearance(rgb,d['bbox']),regions=regional(rgb,d['bbox']),spatial=describe(rgb,d['bbox']))
        rows.append(dict(bbox=d['bbox'],class_id=0,confidence=d['confidence'],source=d['source'],**cache[key]))
    return rows,audit

def anchor_preserving_tiles(global_rows,multi_rows):
    """Offline visual R4. Retain global boxes and add repeatable tile-only evidence.
    Identical rules for every sequence; no labels, no replacing global geometry.
    """
    rows=[];audit=dict(kept_global=0,added=0,overlap_veto=0,temporal_veto=0,cap_veto=0)
    for i,(g,m) in enumerate(zip(global_rows,multi_rows)):
        assert g['frame']==m['frame']
        ds=list(g['detections']);audit['kept_global']+=len(ds)
        for d in m['detections']:
            if d['confidence']<.35:continue
            if any(iou(d['bbox'],v['bbox'])>=.35 for v in ds):
                audit['overlap_veto']+=1;continue
            support=0;possible=0
            for k in (i-1,i+1):
                if not 0<=k<len(multi_rows):continue
                if multi_rows[max(i,k)].get('cut'):continue
                possible+=1
                shift=multi_rows[max(i,k)].get('camera_shift') or [0.,0.]
                b=list(d['bbox']);sign=1 if k>i else -1
                b[0]+=sign*shift[0];b[1]+=sign*shift[1]
                if any(v['class_id']==d['class_id'] and v['confidence']>=.35 and iou(b,v['bbox'])>=.5 for v in multi_rows[k]['detections']):support+=1
            if not possible or support!=possible:
                audit['temporal_veto']+=1;continue
            if len(ds)>=32:audit['cap_veto']+=1;continue
            ds.append(d);audit['added']+=1
        rows.append(dict(g,detections=ds))
    return rows,audit

def pair_iou(a,b):
    """Vectorized pairwise normalized xywh IoU; empty matrices supported."""
    a=np.asarray(a,dtype=np.float64).reshape(-1,4);b=np.asarray(b,dtype=np.float64).reshape(-1,4)
    size=np.maximum(0.,np.minimum(a[:,None,:2]+a[:,None,2:],b[None,:,:2]+b[None,:,2:])-np.maximum(a[:,None,:2],b[None,:,:2]))
    inter=np.prod(size,axis=2)
    union=np.prod(a[:,2:],axis=1)[:,None]+np.prod(b[:,2:],axis=1)[None,:]-inter
    return inter/np.maximum(union,1e-12)

def reciprocal_witnesses(a,b,shift):
    """Each detection may support only one neighbor in either direction."""
    aa=np.array([d['bbox'] for d in a],dtype=float).reshape(-1,4)
    bb=np.array([d['bbox'] for d in b],dtype=float).reshape(-1,4)
    aa[:,:2]+=np.asarray(shift)
    scores=pair_iou(aa,bb)
    for i,d in enumerate(a):
        for j,e in enumerate(b):
            if d['class_id']!=e['class_id'] or min(d['confidence'],e['confidence'])<.35:scores[i,j]=0.
    result={}
    for i,row in enumerate(scores):
        if not row.size:continue
        j=int(np.argmax(row));v=row[j]
        if v<.50 or int(np.argmax(scores[:,j]))!=i:continue
        second_row=max(np.delete(row,j),default=0.)
        second_col=max(np.delete(scores[:,j],i),default=0.)
        if v-max(second_row,second_col)<.08:continue
        result[i]=(j,float(v))
    return result

def reciprocal_witnesses_fast(a,b,shift):
    """Same reciprocal proof as R5, vectorized class/score masks and runner-up."""
    if not a or not b:return {}
    aa=np.array([d['bbox'] for d in a],dtype=float);bb=np.array([d['bbox'] for d in b],dtype=float)
    aa[:,:2]+=np.asarray(shift)
    scores=pair_iou(aa,bb)
    ca=np.array([d['class_id'] for d in a]);cb=np.array([d['class_id'] for d in b])
    qa=np.array([d['confidence'] for d in a]);qb=np.array([d['confidence'] for d in b])
    scores=np.where((ca[:,None]==cb[None,:])&(qa[:,None]>=.35)&(qb[None,:]>=.35),scores,0.)
    j=np.argmax(scores,axis=1);i=np.arange(len(a));v=scores[i,j]
    col=np.argmax(scores,axis=0)
    sr=np.partition(scores,-2,axis=1)[:,-2] if len(b)>1 else np.zeros(len(a))
    sc=np.partition(scores,-2,axis=0)[-2,:] if len(a)>1 else np.zeros(len(b))
    ok=(v>=.50)&(col[j]==i)&(v-np.maximum(sr,sc[j])>=.08)
    return {int(k):(int(j[k]),float(v[k])) for k in i[ok]}

def r6_selftest():
    rng=np.random.default_rng(310)
    for n,m in [(0,0),(0,8),(8,0),(1,1),(1,7),(7,1),(32,32)]:
        for _ in range(25):
            def ds(n):
                return [dict(bbox=[float(x),float(y),.12,.2],class_id=int(c),confidence=float(q)) for x,y,c,q in zip(rng.uniform(0,.75,n),rng.uniform(0,.75,n),rng.integers(0,2,n),rng.choice([.2,.35,.9],n))]
            a,b=ds(n),ds(m)
            if a and b:b[0]=dict(a[0])
            assert reciprocal_witnesses(a,b,[0.,0.])==reciprocal_witnesses_fast(a,b,[0.,0.])
    d=dict(bbox=[.1,.2,.1,.2],class_id=0,confidence=.9)
    assert not reciprocal_witnesses_fast([d],[d,d],[0.,0.])
    assert not reciprocal_witnesses_fast([d,d],[d],[0.,0.])

def verified_tiles_r5(global_rows,multi_rows,witness_fn=reciprocal_witnesses,indexed=False):
    """Preserve measured global anchors; add regional candidates only with
    reciprocal temporal witnesses. Duplicate, ambiguity and cap reasons explicit.
    All comparisons before GT. The R4 route remains the independent baseline.
    """
    if len(global_rows)!=len(multi_rows):raise ValueError('row count')
    audit=dict(kept_global=0,added=0,duplicate=0,temporal_unresolved=0,overlap_unresolved=0,cap=0,nonregional=0,low_confidence=0,decisions=[])
    witnesses={}
    for i in range(len(multi_rows)-1):
        a,b=multi_rows[i],multi_rows[i+1]
        if b['frame']!=a['frame']+1 or b.get('cut'):continue
        pairs=witness_fn(a['detections'],b['detections'],b.get('camera_shift') or [0.,0.])
        for j,(k,score) in pairs.items():
            witnesses[i,j,1]=(k,score);witnesses[i+1,k,-1]=(j,score)
    rows=[]
    for i,(g,m) in enumerate(zip(global_rows,multi_rows)):
        if g['frame']!=m['frame']:raise ValueError('frame mismatch')
        ds=list(g['detections']);audit['kept_global']+=len(ds)
        # R7: compute same-frame overlap only for eligible regional proposals.
        # Preserve the sequential acceptance order and all original anchor boxes.
        if indexed:
            candidates=[j for j,d in enumerate(m['detections']) if d.get('source')=='tile' and d['confidence']>=.35]
            index={j:k for k,j in enumerate(candidates)}
            pool=ds+[m['detections'][j] for j in candidates]
            scores=pair_iou([m['detections'][j]['bbox'] for j in candidates],[d['bbox'] for d in pool])
            classes=np.array([m['detections'][j]['class_id'] for j in candidates])
            pc=np.array([d['class_id'] for d in pool])
            scores=np.where(classes[:,None]==pc[None,:],scores,0.)
            accepted=list(range(len(ds)));base_count=len(ds)
        directions=[k for k in (-1,1) if 0<=i+k<len(multi_rows) and not multi_rows[max(i,i+k)].get('cut') and abs(multi_rows[i+k]['frame']-m['frame'])==1]
        for j,d in enumerate(m['detections']):
            reason=None;proof=[]
            if d.get('source')!='tile':reason='nonregional'
            elif d['confidence']<.35:reason='low_confidence'
            else:
                overlap=float(scores[index[j],accepted].max(initial=0.)) if indexed else max((iou(d['bbox'],v['bbox']) for v in ds if v['class_id']==d['class_id']),default=0.)
                proof=[dict(direction=k,index=witnesses[i,j,k][0],iou=witnesses[i,j,k][1]) for k in directions if (i,j,k) in witnesses]
                if overlap>=.55:reason='duplicate'
                elif not directions or len(proof)!=len(directions):reason='temporal_unresolved'
                elif overlap>=.35 and (len(proof)<2 or min(v['iou'] for v in proof)<.65):reason='overlap_unresolved'
                elif len(ds)>=32:reason='cap'
                else:
                    reason='added';ds.append(d)
                    if indexed:accepted.append(base_count+index[j])
            audit[reason]+=1
            # Log every regional candidate; duplicates need an observed overlap.
            if reason!='nonregional':
                audit['decisions'].append(dict(frame=m['frame'],candidate=j,reason=reason,witnesses=proof,max_overlap=overlap if reason!='low_confidence' else None))
        assert ds[:len(g['detections'])]==g['detections']
        rows.append(dict(g,detections=ds))
    return rows,audit

def r5_selftest():
    def d(x,source='tile'):return dict(bbox=[x,.2,.1,.2],class_id=0,confidence=.9,source=source)
    g=[dict(frame=i,detections=[d(.1,'global')]) for i in range(1,4)]
    m=[dict(frame=i,detections=[d(.1),d(.6+i*.005)]) for i in range(1,4)]
    r,a=verified_tiles_r5(g,m)
    assert a['duplicate']==3 and a['added']==3 and all(len(f['detections'])==2 for f in r)
    assert verified_tiles_r5(g,m,reciprocal_witnesses_fast,indexed=True)==(r,a)
    m[1]['detections'].append(d(.61))
    r,a=verified_tiles_r5(g,m)
    assert a['temporal_unresolved']>0 and a['added']==0
    assert verified_tiles_r5(g,m,reciprocal_witnesses_fast,indexed=True)==(r,a)
    m[1]['cut']=True
    assert not reciprocal_witnesses([d(.6)],[d(.6),d(.6)],[0.,0.])

def recover_native_witnesses(verified,multi,native_profile,indexed=False):
    """R9: append actual rejected regional detections supported by the
    already-executed Rust HistoryLocal track. No new inference or synthetic boxes.
    Preserve every verified anchor, avoid cross-cut or ambiguous witnesses.
    """
    from collections import defaultdict
    if len(verified)!=len(multi) or len(multi)!=len(native_profile['frames']):raise ValueError('R9 frame count')
    by_track=defaultdict(list);owned={}
    rows=[dict(f,detections=list(f['detections'])) for f in verified]
    for i,(g,m,p) in enumerate(zip(verified,multi,native_profile['frames'])):
        if g['frame']!=m['frame'] or p['frame']!=m['frame']:raise ValueError('R9 frame identity')
        for o in p['observations']:
            j=o.get('detection_index')
            if j is None:continue
            if not 0<=j<len(m['detections']) or not np.allclose(o['bbox'],m['detections'][j]['bbox'],rtol=0,atol=1e-14):raise ValueError('R9 original detection identity')
            if (i,j) in owned:raise ValueError('duplicate reference measurement')
            owned[i,j]=o['id'];by_track[o['id']].append((i,j,m['detections'][j]))
    from bisect import bisect_left,bisect_right
    times={k:[p[0] for p in v] for k,v in by_track.items()} if indexed else {}
    def contiguous(a,b):
        l,h=sorted((a,b))
        return multi[h]['frame']-multi[l]['frame']==h-l and all(not multi[k].get('cut') and not multi[k].get('flow_supported') for k in range(l+1,h+1))
    def hist(a,b):
        x,y=a.get('appearance'),b.get('appearance')
        if x is None or y is None:return None
        return float(np.minimum(x,y).sum())
    def aligned(a,b,box):
        l,h=sorted((a,b));d=np.zeros(2)
        for k in range(l+1,h+1):d+=np.array(multi[k].get('camera_shift') or [0.,0.])
        v=list(box);v[0]+=float(d[0])*(1 if a<b else -1);v[1]+=float(d[1])*(1 if a<b else -1)
        return v
    audit=dict(considered=0,added=0,duplicate=0,confidence=0,continuity=0,appearance=0,geometry=0,overlap=0,cap=0,decisions=[],extra_detector_calls=0)
    for i,m in enumerate(multi):
        ds=rows[i]['detections']
        if indexed:
            proposals=m['detections'];original_count=len(ds)
            pool=ds+proposals
            matrix=pair_iou([d['bbox'] for d in proposals],[d['bbox'] for d in pool])
            pc=np.asarray([d['class_id'] for d in pool]);dc=np.asarray([d['class_id'] for d in proposals])
            matrix=np.where(dc[:,None]==pc[None,:],matrix,0.)
            accepted=list(range(original_count))
        # Highest confidence then original detector order; no label-based choices.
        for j,d in sorted(enumerate(m['detections']),key=lambda z:(-z[1]['confidence'],z[0])):
            if d.get('source')!='tile' or d in ds or (i,j) not in owned:continue
            audit['considered']+=1;ident=owned[i,j];proof=[];reason=None
            overlap=float(matrix[j,accepted].max(initial=0.)) if indexed else max((iou(d['bbox'],v['bbox']) for v in ds if v['class_id']==d['class_id']),default=0.)
            if overlap>=.55:reason='duplicate'
            elif d['confidence']<.18:reason='confidence'
            elif len(ds)>=32:reason='cap'
            else:
                track=by_track[ident]
                if indexed:track=track[bisect_left(times[ident],i-3):bisect_right(times[ident],i+3)]
                support=[(k,z,e) for k,z,e in track if 0<abs(k-i)<=3 and e['class_id']==d['class_id'] and e['confidence']>=.35 and contiguous(i,k)]
                # Two separate measured frames. At the excerpt boundary,
                # require three one-sided strong observations instead.
                left=any(k<i for k,z,e in support);right=any(k>i for k,z,e in support)
                boundary=i<=1 or i>=len(multi)-2
                if len(support)<2 or not(left and right) and not(boundary and len(support)>=3):reason='continuity'
                else:
                    for k,z,e in support:
                        a=hist(d,e);g=iou(aligned(k,i,e['bbox']),d['bbox'])
                        if a is not None and a>=.70 and g>=.45:proof.append(dict(frame=multi[k]['frame'],index=z,appearance=a,iou=g,direction=-1 if k<i else 1))
                    left=any(v['direction']<0 for v in proof);right=any(v['direction']>0 for v in proof)
                    if len(proof)<2:reason='appearance' if not proof else 'geometry'
                    elif not(left and right) and not(boundary and len(proof)>=3):reason='geometry'
                    elif overlap>=.35 and (overlap>=.45 or not(left and right) or min(v['iou'] for v in proof)<.60):reason='overlap'
                    else:
                        reason='added';ds.append(d)
                        if indexed:accepted.append(original_count+j)
            audit[reason]+=1
            audit['decisions'].append(dict(frame=m['frame'],index=j,native_id=ident,reason=reason,max_overlap=overlap,witnesses=proof))
        assert ds[:len(verified[i]['detections'])]==verified[i]['detections']
    return rows,audit

def r9_selftest():
    def d(x,confidence=.9,source='tile',appearance=None):
        return dict(bbox=[x,.2,.1,.2],class_id=0,confidence=confidence,source=source,appearance=[1.,0.] if appearance is None else appearance)
    multi=[dict(frame=i+1,detections=[d(.1,source='global'),d(.6+i*.001,.25 if i==2 else .9)]) for i in range(5)]
    verified=[dict(f,detections=list(f['detections'][:1] if i==2 else f['detections'])) for i,f in enumerate(multi)]
    native_profile=dict(frames=[dict(frame=f['frame'],observations=[dict(id=j+1,detection_index=j,bbox=v['bbox']) for j,v in enumerate(f['detections'])]) for f in multi])
    r,a=recover_native_witnesses(verified,multi,native_profile)
    assert a['added']==1 and r[2]['detections']==multi[2]['detections']
    assert recover_native_witnesses(verified,multi,native_profile,indexed=True)==(r,a)
    multi[2]['cut']=True
    assert recover_native_witnesses(verified,multi,native_profile)[1]['added']==0
    multi[2]['cut']=False;multi[2]['detections'][1]['appearance']=[0.,1.]
    assert recover_native_witnesses(verified,multi,native_profile)[1]['added']==0

def closure_r10(verified,multi,primary,reference,recovery):
    """Append-only recovery using reciprocal measured partition evidence.
    No re-tracking, new inference, synthetic measurement or change of anchor.
    A reference track may extend one primary track or introduce a clean
    three-frame track. Conflicting partitions remain in review.
    """
    from collections import defaultdict
    from bisect import bisect_left
    n=len(verified)
    if not n or any(len(x)!=n for x in (multi,recovery,primary['frames'],reference['frames'])):raise ValueError('R10 frame count')
    def key(d):return (d['class_id'],tuple(d['bbox']),d['confidence'])
    def overlap(a,b):return iou(a['bbox'],b['bbox'])
    def appearance(a,b):
        x,y=a.get('appearance'),b.get('appearance')
        return None if x is None or y is None else float(np.minimum(x,y).sum())
    def row_points(profile,rows):
        tracks=defaultdict(list);owners={}
        for i,(p,r) in enumerate(zip(profile['frames'],rows)):
            if p['frame']!=r['frame']:raise ValueError('R10 frame identity')
            for o in p['observations']:
                j=o.get('detection_index')
                if j is None:continue
                if not 0<=j<len(r['detections']):raise ValueError('R10 index')
                d=r['detections'][j]
                if not np.allclose(o['bbox'],d['bbox'],rtol=0,atol=1e-14):raise ValueError('R10 box identity')
                k=(i,key(d))
                if k in owners:raise ValueError('R10 duplicate observation')
                owners[k]=o['id'];tracks[o['id']].append((i,d,o))
        return tracks,owners
    p_tracks,p_owner=row_points(primary,verified)
    r_tracks,r_owner=row_points(reference,multi)
    rows=[dict(r,detections=list(r['detections'])) for r in verified]
    frames=[dict(f,observations=[dict(o) for o in f['observations']]) for f in primary['frames']]
    keys=[{key(d) for d in r['detections']} for r in rows]
    eligible=[{key(d) for d in r['detections']}-keys[i] for i,r in enumerate(recovery)]
    occupied=[{o['id'] for o in f['observations']} for f in frames]
    # Prefix camera displacement and discontinuity counts: O(1) per witness.
    motion=np.zeros((n,2));barriers=np.zeros(n,dtype=int)
    for i in range(1,n):
        motion[i]=motion[i-1]+np.asarray(multi[i].get('camera_shift') or [0.,0.])
        barriers[i]=barriers[i-1]+int(multi[i].get('cut',False) or multi[i].get('flow_supported',False) or multi[i]['frame']!=multi[i-1]['frame']+1)
    def contiguous(a,b):return barriers[a]==barriers[b]
    def aligned(d,a,b):
        v=dict(d,bbox=list(d['bbox']));v['bbox'][0]+=float(motion[b,0]-motion[a,0]);v['bbox'][1]+=float(motion[b,1]-motion[a,1]);return v
    r_links=defaultdict(set);p_links=defaultdict(set);shared=defaultdict(list)
    for k,rid in r_owner.items():
        pid=p_owner.get(k)
        if pid is not None:
            r_links[rid].add(pid);p_links[pid].add(rid);shared[rid].append(k[0])
    audit=dict(added=0,extended=0,new_track=0,ambiguous=0,duplicate=0,occupied=0,cap=0,unsupported=0,overlap=0,reference_tracks=len(r_tracks),extra_detector_calls=0,extra_association_calls=0,decisions=[])
    def reject(reason,i,rid,d):
        audit[reason]+=1;audit['decisions'].append(dict(frame=multi[i]['frame'],reference_id=rid,bbox=d['bbox'],reason=reason))
    def clean(i,d,pid):
        if key(d) in keys[i]:return 'duplicate'
        if pid in occupied[i]:return 'occupied'
        if len(rows[i]['detections'])>=32:return 'cap'
        if any(overlap(d,v)>=.55 for v in rows[i]['detections'] if v['class_id']==d['class_id']):return 'duplicate'
        return None
    def add(i,d,o,pid,rid,reason):
        j=len(rows[i]['detections']);rows[i]['detections'].append(d);keys[i].add(key(d));occupied[i].add(pid)
        frames[i]['observations'].append(dict(o,id=pid,detection_index=j,bbox=d['bbox'],state='partition_extension_measurement' if reason=='extended' else 'partition_new_measurement',evidence='native_partition_r10'))
        audit['added']+=1;audit[reason]+=1
        audit['decisions'].append(dict(frame=multi[i]['frame'],reference_id=rid,id=pid,bbox=d['bbox'],reason=reason))
    next_id=max((o['id'] for f in frames for o in f['observations']),default=0)+1
    for rid,points in sorted(r_tracks.items()):
        links=r_links[rid]
        missing=[(i,d,o) for i,d,o in points if d.get('source')=='tile' and key(d) not in keys[i]]
        if not missing:continue
        if len(links)>1 or any(len(p_links[pid])!=1 for pid in links):
            for i,d,o in missing:reject('ambiguous',i,rid,d)
            continue
        if links:
            pid=next(iter(links));anchors=[(i,d) for i,d,o in points if p_owner.get((i,key(d)))==pid]
            times=[i for i,d in anchors]
            for i,d,o in missing:
                reason=clean(i,d,pid)
                if reason:reject(reason,i,rid,d);continue
                k=bisect_left(times,i)
                # Stronger independent bracket uses shared primary observations,
                # not merely two observations from the same reference tracker.
                bracket=False
                if 0<k<len(anchors):
                    a,x=anchors[k-1];b,y=anchors[k]
                    if a<i<b and i-a<=3 and b-i<=3 and contiguous(a,b) and min(x['confidence'],y['confidence'])>=.35:
                        aa,bb=aligned(x,a,i),aligned(y,b,i)
                        t=(i-a)/(b-a);pred=dict(bbox=[u*(1-t)+v*t for u,v in zip(aa['bbox'],bb['bbox'])])
                        ax,ay=appearance(x,d),appearance(y,d)
                        bracket=d['confidence']>=.18 and ax is not None and ay is not None and min(ax,ay)>=.72 and overlap(pred,d)>=.50
                # The previous R9 evidence may suffice only with a nearby
                # measured anchor in the reciprocal primary partition.
                nearby=any(0<abs(i-a)<=3 and contiguous(i,a) for a,x in anchors[max(0,k-3):k+3])
                if len(anchors)<2 or not(bracket or (nearby and key(d) in eligible[i])):
                    reject('unsupported',i,rid,d);continue
                same=max((overlap(d,v) for v in rows[i]['detections'] if v['class_id']==d['class_id']),default=0.)
                if same>=.45 or same>=.35 and not bracket:reject('overlap',i,rid,d);continue
                add(i,d,o,pid,rid,'extended')
        else:
            # New identity only if the entire measured segment is independently
            # eligible, has no existing raw anchor and is clean and continuous.
            if len(points)<3 or len(missing)!=len(points) or any(key(d) not in eligible[i] or d['confidence']<.50 or clean(i,d,next_id) or any(overlap(d,v)>=.35 for v in rows[i]['detections'] if v['class_id']==d['class_id']) for i,d,o in points) or any(b-a>2 or not contiguous(a,b) or overlap(aligned(x,a,b),y)<.50 for (a,x,_),(b,y,_) in zip(points,points[1:])):
                for i,d,o in missing:reject('unsupported',i,rid,d)
                continue
            for i,d,o in points:add(i,d,o,next_id,rid,'new_track')
            next_id+=1
    for i,(r,f) in enumerate(zip(rows,frames)):
        assert r['detections'][:len(verified[i]['detections'])]==verified[i]['detections']
        before={o['id']:o for o in primary['frames'][i]['observations']}
        after={o['id']:o for o in f['observations']}
        assert len(after)==len(f['observations']) and all(after[k]==v for k,v in before.items())
        f['observations'].sort(key=lambda o:o['id'])
    return rows,dict(frames=frames,audit=audit),audit

def r10_selftest():
    def d(x,confidence=.9):return dict(bbox=[x,.2,.1,.2],class_id=0,confidence=confidence,source='tile',appearance=[1.,0.])
    multi=[dict(frame=i+1,detections=[d(.1),d(.6+i*.001,.25 if i==2 else .9)]) for i in range(5)]
    base=[dict(f,detections=list(f['detections'][:1] if i==2 else f['detections'])) for i,f in enumerate(multi)]
    def profile(rows):return dict(frames=[dict(frame=f['frame'],observations=[dict(id=j+1,detection_index=j,bbox=v['bbox'],confidence=v['confidence']) for j,v in enumerate(f['detections'])]) for f in rows])
    p,r=profile(base),profile(multi)
    out,tracked,a=closure_r10(base,multi,p,r,multi)
    assert a['added']==1 and a['extended']==1 and out[2]['detections']==multi[2]['detections']
    assert tracked['frames'][2]['observations'][1]['id']==2
    multi[2]['cut']=True
    out,tracked,a=closure_r10(base,multi,p,r,base)
    assert a['added']==0
    multi[2]['cut']=False
    r['frames'][3]['observations'][1]['id']=3
    assert closure_r10(base,multi,p,r,multi)[2]['added']==0

def identity_receipt(primary,candidate,base_rows,new_rows):
    """Audit common measured anchors before any possible editorial binding.
    Numeric ID renumbering is not a split/merge. Never mutate the original.
    A missing measurement or non-bijective mapping is a hard edit veto.
    """
    from collections import defaultdict
    def index(p,rows):
        out={}
        for f,r in zip(p['frames'],rows):
            assert f['frame']==r['frame']
            for o in f['observations']:
                j=o.get('detection_index')
                if j is None:continue
                d=r['detections'][j];k=(f['frame'],d['class_id'],tuple(d['bbox']),d['confidence'])
                if k in out:raise ValueError('duplicate measured anchor')
                out[k]=o['id']
        return out
    a,b=index(primary,base_rows),index(candidate,new_rows)
    forward=defaultdict(set);back=defaultdict(set)
    for k in a.keys()&b.keys():forward[a[k]].add(b[k]);back[b[k]].add(a[k])
    missing=len(a.keys()-b.keys());splits=sum(len(v)>1 for v in forward.values());merges=sum(len(v)>1 for v in back.values())
    return dict(common=len(a.keys()&b.keys()),missing=missing,splits=splits,merges=merges,original_unchanged=True,identity_partition_preserved=missing==splits==merges==0,editorial_auto_apply=False)

def raw(rows):
    return dict(frames=[dict(frame=r['frame'],observations=[dict(id=j+1,bbox=d['bbox'],confidence=d['confidence']) for j,d in enumerate(r['detections'])]) for r in rows])

def run_native(exe,identity,rows,root,tag):
    q=root/(tag+'.json');o=root/(tag+'-out.json')
    q.write_text(json.dumps(dict(source_sha256=identity,frames=rows,directional=True,multidirectional=True),allow_nan=False))
    call(exe,'multi-track-sandwich',[q,o,'history'])
    return json.loads(o.read_text())['profiles']['history']

def mask_profile(report,w,h):
    frames=[]
    for f in report['frames']:
        obs=[]
        for v in f['items']:
            m=expand(v,w,h)
            if m is None or not m.any():continue
            x,y,bw,bh=cv.boundingRect(m)
            obs.append(dict(id=v['id'],bbox=[x/w,y/h,bw/w,bh/h],confidence=None))
        frames.append(dict(frame=f['frame'],observations=obs))
    return dict(frames=frames)

def cooperative_fusion(report,w,h):
    # Keep all actual measured observations. Masks add ONLY missing identities;
    # never substitute measured extents with a smaller visible silhouette.
    frames=[];audit=dict(measured=0,mask_only=0,mask_conflict=0)
    masks=mask_profile(report,w,h)['frames']
    for measured,mask in zip(report['measured'],masks):
        assert measured['frame']==mask['frame']
        obs=[dict(v) for v in measured['observations'] if v.get('bbox') is not None]
        ids={v['id'] for v in obs};audit['measured']+=len(obs)
        for v in mask['observations']:
            if v['id'] in ids:continue
            if any(iou(v['bbox'],u['bbox'])>=.5 for u in obs):audit['mask_conflict']+=1;continue
            obs.append(v);ids.add(v['id']);audit['mask_only']+=1
        frames.append(dict(frame=measured['frame'],observations=sorted(obs,key=lambda v:v['id'])))
    return dict(frames=frames,audit=audit)

def run_sequence(a,seq,det,model,root):
    if not getattr(a,'recognition_only',False):
        import torch
        from sam2.sam2_image_predictor import SAM2ImagePredictor
    rows0=[];rows1=[];planes=[];aud=[];prev=None;prev_boxes=[];source_hash=hashlib.sha256();t=time.perf_counter()
    first=getattr(a,'first',241);count=24
    cfg=configparser.ConfigParser();cfg.read(seq/'seqinfo.ini')
    declared=cfg.getint('Sequence','seqLength',fallback=None)
    indices={int(p.stem) for p in (seq/'img1').glob('*.jpg') if p.stem.isdigit()}
    if not indices:raise ValueError('no source images')
    end=min(first+count-1,max(indices),declared if declared is not None else max(indices))
    count=end-first+1
    if count<1:raise ValueError('empty fixed excerpt')
    if any(i not in indices for i in range(first,end+1)):raise ValueError('interior missing source frame')
    excerpt_audit=dict(requested_last=264,actual_last=end,declared_length=declared,available_last=max(indices),truncated=count<24)
    for i in range(first,first+count):
        p=seq/'img1'/f'{i:06d}.jpg';data=p.read_bytes();source_hash.update(hashlib.sha256(data).digest())
        bgr=cv.imdecode(np.frombuffer(data,np.uint8),cv.IMREAD_COLOR)
        if bgr is None:raise ValueError('image decode')
        rgb=cv.cvtColor(bgr,cv.COLOR_BGR2RGB);h,w=rgb.shape[:2]
        low=resize(rgb,192);gray=cv.cvtColor(low,cv.COLOR_RGB2GRAY)
        shift,cam_audit=camera(prev,gray,prev_boxes) if prev is not None else (None,dict(state='reset'))
        base=[dict(d,source='global') for d in det.detect(resize(rgb,768),threshold=.1)['regions'] if d['class_id']==0];cache={}
        ds0,z0=observations(det,rgb,base=base,cache=cache);ds1,z1=observations(det,rgb,True,base=base,cache=cache)
        z1['shared_feature_entries']=len(cache);z1['global_inference_reused']=True
        frame=i-first+1
        for ds,rows in [(ds0,rows0),(ds1,rows1)]:rows.append(dict(frame=frame,detections=ds,camera_shift=shift,cut=False))
        planes.append((dict(frame=frame,analysis_raster_sha256=digest(low),ranked_regions=[dict(bbox=d['bbox']) for d in ds1]),low))
        aud.append(dict(frame=frame,global_=z0,multiscale=z1,camera=cam_audit))
        prev=gray;prev_boxes=[d['bbox'] for d in ds1]
    identity=source_hash.hexdigest();det_ms=(time.perf_counter()-t)*1000
    if getattr(a,'recognition_only',False):
        t=time.perf_counter();verified_rows,verified_audit=verified_tiles_r5(rows0,rows1,reciprocal_witnesses_fast,indexed=True);verified_audit['filter_ms']=(time.perf_counter()-t)*1000
        adaptive_rows,adaptive_audit=verified_rows,dict(skipped=True,reason='historical ablation not needed in recognition closure')
    else:
        t=time.perf_counter();adaptive_rows,adaptive_audit=anchor_preserving_tiles(rows0,rows1);adaptive_audit['filter_ms']=(time.perf_counter()-t)*1000
        t=time.perf_counter();verified_rows,verified_audit=verified_tiles_r5(rows0,rows1);verified_audit['filter_ms']=(time.perf_counter()-t)*1000
        import statistics
        timings={'r5':[],'r6':[],'r7':[]}
        for repeat in range(5):
            modes=[('r5',reciprocal_witnesses,False),('r6',reciprocal_witnesses_fast,False),('r7',reciprocal_witnesses_fast,True)]
            for label,fn,indexed in modes[repeat%3:]+modes[:repeat%3]:
                t=time.perf_counter();rr,aa=verified_tiles_r5(rows0,rows1,fn,indexed=indexed);timings[label].append((time.perf_counter()-t)*1000)
                assert rr==verified_rows and aa=={k:v for k,v in verified_audit.items() if k!='filter_ms'},'R6 changed decisions or anchors'
        verified_audit['r6_exact_parity']=True
        verified_audit['r7_exact_parity']=True
        verified_audit['r6_timing_ms']={k:dict(samples=v,median=statistics.median(v)) for k,v in timings.items()}
    profiles={};profiles['global_history']=run_native(a.exe,identity,rows0,root,'global')
    profiles['multiscale_history']=run_native(a.exe,identity,rows1,root,'multi')
    if not getattr(a,'recognition_only',False):profiles['adaptive_tiles_history']=run_native(a.exe,identity,adaptive_rows,root,'adaptive-tiles')
    profiles['verified_tiles_r5']=run_native(a.exe,identity,verified_rows,root,'verified-tiles')
    t=time.perf_counter();recovered_rows,recovery_audit=recover_native_witnesses(verified_rows,rows1,profiles['multiscale_history'],indexed=True);indexed_ms=(time.perf_counter()-t)*1000
    t=time.perf_counter();legacy_rows,legacy_audit=recover_native_witnesses(verified_rows,rows1,profiles['multiscale_history']);legacy_ms=(time.perf_counter()-t)*1000
    # Exact same policy, including the decisions and measured witness receipts.
    assert recovered_rows==legacy_rows and recovery_audit==legacy_audit,'indexed R9 changed decisions'
    recovery_audit.update(filter_ms=indexed_ms,reference_filter_ms=legacy_ms,indexed_exact_parity=True)
    profiles['native_recovery_r9']=profiles['verified_tiles_r5'] if recovered_rows==verified_rows else run_native(a.exe,identity,recovered_rows,root,'native-recovery')
    recovery_audit['extra_association_calls']=int(recovered_rows!=verified_rows)
    recovery_audit['identity_receipt']=identity_receipt(profiles['verified_tiles_r5'],profiles['native_recovery_r9'],verified_rows,recovered_rows)
    if getattr(a,'audit_rejected_r10',False):
        t=time.perf_counter();closure_rows,profiles['native_closure_r10'],closure_audit=closure_r10(verified_rows,rows1,profiles['verified_tiles_r5'],profiles['multiscale_history'],recovered_rows);closure_audit['filter_ms']=(time.perf_counter()-t)*1000;profiles['native_closure_r10']['wall_ms']=closure_audit['filter_ms']
    else:
        closure_rows=None;closure_audit=dict(skipped=True,reason='R10 rejected in run 48457267213; historical diagnostic only')
    if getattr(a,'recognition_only',False):
        sparse_exact=None;mask_ms=None;mask_audit=[];cooperative={'audit':{'skipped':'recognition-only, masks outside scope'}}
    else:
        t=time.perf_counter();profiles['adaptive_tiles_r4']=associate(adaptive_rows,True,True,spatial=True,staged=True);profiles['adaptive_tiles_r4']['wall_ms']=(time.perf_counter()-t)*1000
        for rich,sparse,tag in [(False,False,'observation'),(True,False,'multidimensional'),(True,True,'sparse')]:
            t=time.perf_counter();profiles[tag]=associate(rows1,rich,sparse);profiles[tag]['wall_ms']=(time.perf_counter()-t)*1000
        def observations_only(p):return [f['observations'] for f in p['frames']]
        # Sparse solver must attain same total optimum on selftest; frame-level ties
        # may yield different optimum IDs, report rather than hide differences.
        sparse_exact=observations_only(profiles['multidimensional'])==observations_only(profiles['sparse'])
        for focused,tag in [(False,'spatial_r2'),(True,'track_focused_r2')]:
            t=time.perf_counter();profiles[tag]=associate(rows1,True,True,spatial=True,track_focused=focused);profiles[tag]['wall_ms']=(time.perf_counter()-t)*1000
        t=time.perf_counter();profiles['staged_spatial_r3']=associate(rows1,True,True,spatial=True,staged=True);profiles['staged_spatial_r3']['wall_ms']=(time.perf_counter()-t)*1000
        pred=SAM2ImagePredictor(model);mask_audit=[]
        def provider(i,req):
            low=planes[i][1];hh,ww=low.shape[:2];result=[];t=time.perf_counter()
            with torch.inference_mode():
                pred.set_image(low)
                for v in req:
                    j=v['detection_index'];x,y,bw,bh=rows1[i]['detections'][j]['bbox']
                    box=np.array([x*ww,y*hh,min(ww-1,(x+bw)*ww),min(hh-1,(y+bh)*hh)],np.float32)
                    masks,scores,logits=pred.predict(box=box,multimask_output=True)
                    accepted=False
                    for k in np.argsort(-scores):
                        m=np.ascontiguousarray(masks[k],dtype=np.uint8);l=logits[k]
                        stability=float((l>1).sum()/max(1,(l>-1).sum()))
                        if scores[k]<.8 or stability<.9 or not m.any():continue
                        u,vv,dx,dy=cv.boundingRect(m)
                        if iou([x,y,bw,bh],[u/ww,vv/hh,dx/ww,dy/hh])<.5:continue
                        result.append((dict(detection_index=j,mask_sha256=digest(m)),m));accepted=True;break
                    mask_audit.append(dict(frame=i+1,index=j,accepted=accepted))
            mask_audit.append(dict(frame=i+1,provider_ms=(time.perf_counter()-t)*1000))
            return result
        cooperative,_,mask_ms=native(a.exe,identity,planes,rows1,provider,root,'mask',exact_reuse=True,exact_hold=True,association='history')
        hh,ww=planes[0][1].shape[:2];profiles['cooperative_mask_boxes']=mask_profile(cooperative,ww,hh)
        profiles['cooperative_fusion_r3']=cooperative_fusion(cooperative,ww,hh)
    assert any(f['observations'] for f in profiles['multiscale_history']['frames']), 'empty visual tracker'
    # Annotation access begins only here. Compare public detections on same excerpt.
    public,public_audit=prepare(seq/'det'/'det.txt',w,h,first+count-1)
    public=[dict(r,frame=i+1) for i,r in enumerate(public[first-1:first-1+count])]
    profiles['public_history']=run_native(a.exe,identity,public,root,'public')
    profiles['raw_global']=raw(rows0);profiles['raw_multiscale']=raw(rows1);profiles['raw_adaptive']=raw(adaptive_rows);profiles['raw_verified_r5']=raw(verified_rows);profiles['raw_recovery_r9']=raw(recovered_rows);profiles['raw_public']=raw(public)
    if closure_rows is not None:profiles['raw_closure_r10']=raw(closure_rows)
    name=seq.name;gtroot=root/'gt';predroot=root/'pred';gtdir=gtroot/name/'gt';gtdir.mkdir(parents=True)
    gt=seq/'gt'/'gt.txt';lines=[]
    for line in gt.read_text().splitlines():
        if not line.strip():continue
        fields=line.split(',');f=int(float(fields[0]))
        if first<=f<first+count:fields[0]=str(f-first+1);lines.append(','.join(fields))
    (gtdir/'gt.txt').write_text('\n'.join(lines)+'\n')
    for tag,p in profiles.items():
        dest=predroot/tag/'data';dest.mkdir(parents=True);export(p,w,h,dest/(name+'.txt'))
    dataset=trackeval.datasets.MotChallenge2DBox(dict(GT_FOLDER=str(gtroot),TRACKERS_FOLDER=str(predroot),SKIP_SPLIT_FOL=True,SEQ_INFO={name:count},BENCHMARK='MOT17',SPLIT_TO_EVAL='train',TRACKERS_TO_EVAL=list(profiles),PRINT_CONFIG=False,DO_PREPROC=True))
    metrics={};caps={};discrepancies={}
    for tag,p in profiles.items():
        data=dataset.get_preprocessed_seq_data(dataset.get_raw_seq_data(tag,name),'pedestrian')
        if tag.startswith('raw_'):
            caps[tag]=capacity(data);missing=[]
            for i,(g,sim) in enumerate(zip(data['gt_ids'],data['similarity_scores'])):
                rr,cc=linear_sum_assignment(-(sim>=.5).astype(float))
                matched={int(r) for r,c in zip(rr,cc) if sim[r,c]>=.5}
                missing.append(dict(frame=first+i,unmatched_gt_ids=[int(x) for j,x in enumerate(g) if j not in matched],missed=len(g)-len(matched)))
            discrepancies[tag]=missing;continue
        metrics[tag]=dict(native_eval(a.exe,data,root,tag),continuity=continuity(data),audit=p.get('audit',{}),wall_ms=p.get('wall_ms',p.get('audit',{}).get('ms')))
    assert all(v['trackeval_parity'] for v in metrics.values())
    evaluation=summarize(metrics,'multiscale_history')
    base,candidate=caps['raw_verified_r5'],caps['raw_recovery_r9'];old,new=metrics['verified_tiles_r5'],metrics['native_recovery_r9']
    recovery_gate=dict(coverage_delta=candidate['tp_max_iou50']-base['tp_max_iou50'],precision_delta=candidate['precision_if_all_iou50']-base['precision_if_all_iou50'],hota_delta=new['hota']-old['hota'],idf1_delta=new['idf1']-old['idf1'])
    recovery_gate['pass']=recovery_gate['coverage_delta']>=0 and recovery_gate['precision_delta']>=-.01 and recovery_gate['hota_delta']>=-1e-12 and recovery_gate['idf1_delta']>=-1e-12
    closure_gate=None
    if closure_rows is not None:
        c=caps['raw_closure_r10'];m=metrics['native_closure_r10']
        closure_gate=dict(coverage_delta=c['tp_max_iou50']-base['tp_max_iou50'],precision_delta=c['precision_if_all_iou50']-base['precision_if_all_iou50'],hota_delta=m['hota']-old['hota'],idf1_delta=m['idf1']-old['idf1'])
        closure_gate['pass']=closure_gate['coverage_delta']>=0 and closure_gate['precision_delta']>=-.01 and closure_gate['hota_delta']>=-1e-12 and closure_gate['idf1_delta']>=-1e-12
    return dict(closure_gate=closure_gate,closure_audit=closure_audit,first=first,frames=count,excerpt_audit=excerpt_audit,source_sha256=identity,gt_sha256=sha(gt),metrics=metrics,custom_evaluation=evaluation,capacity=caps,discrepancies=discrepancies,detection_audit=aud,adaptive_tiles_audit=adaptive_audit,verified_tiles_audit=verified_audit,native_recovery_audit=recovery_audit,recovery_gate=recovery_gate,public_audit=public_audit,combined_detector_wall_ms=det_ms,mask_wall_ms=mask_ms,mask_audit=mask_audit,native_mask_audit=cooperative['audit'],sparse_frame_parity=sparse_exact,mask_pixel_ground_truth=False)

def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--sam');p.add_argument('--sam-sha');p.add_argument('--recognition-only',action='store_true');p.add_argument('--audit-rejected-r10',action='store_true')
    a=p.parse_args();a.exe=str(Path(a.exe).resolve());selftest();r5_selftest();r6_selftest();r9_selftest();r10_selftest()
    det=OrtDetector(a.model,a.sha,threads=2)
    if not a.recognition_only and (not a.sam or not a.sam_sha or sha(a.sam)!=a.sam_sha):raise ValueError('SAM checkpoint identity')
    model=None if a.recognition_only else sam_model(a.sam);out=dict(scope='MOT17 fixed excerpts; box GT only; research-only historical and additional visual checks, not production certification',sequences={})
    with tempfile.TemporaryDirectory() as td:
        cases=[('MOT17-04-FRCNN',241),('MOT17-09-FRCNN',241)]
        if a.recognition_only:cases.extend([('MOT17-02-FRCNN',1),('MOT17-05-FRCNN',1)])
        for name,first in cases:
            a.first=first
            root=Path(td)/name;root.mkdir();out['sequences'][name]=run_sequence(a,Path(a.root)/name,det,model,root)
            Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False))
            print(json.dumps(dict(sequence=name,capacity=out['sequences'][name]['capacity'],adaptive_tiles_audit=out['sequences'][name]['adaptive_tiles_audit'],verified_tiles_audit={k:v for k,v in out['sequences'][name]['verified_tiles_audit'].items() if k!='decisions'},native_recovery_audit={k:v for k,v in out['sequences'][name]['native_recovery_audit'].items() if k!='decisions'},recovery_gate=out['sequences'][name]['recovery_gate'],closure_gate=out['sequences'][name]['closure_gate'],closure_audit={k:v for k,v in out['sequences'][name]['closure_audit'].items() if k!='decisions'},metrics={k:{m:v[m] for m in ('hota','idf1','deta','assa','wall_ms','audit')} for k,v in out['sequences'][name]['metrics'].items()})))
    gates=[v['recovery_gate'] for v in out['sequences'].values()]
    out['r9_recovery_qualified']=all(g['pass'] for g in gates) and any(g['coverage_delta']>0 for g in gates)
    cg=[v['closure_gate'] for v in out['sequences'].values() if v['closure_gate'] is not None]
    out['r10_closure_qualified']=bool(cg) and all(g['pass'] for g in cg) and any(g['coverage_delta']>0 for g in cg[:2])
    out['additional_visual_cases']=max(0,len(gates)-2)
    out['recommended_historical_profile']='native_recovery_r9' if out['r9_recovery_qualified'] else 'verified_tiles_r5'
    out['editorial_auto_apply']=False
    out['closure_decision']='R9 selected from observed four-case evaluation; independent future holdout not claimed; R10 archived'
    Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False))
    print(json.dumps(dict(r9_recovery_qualified=out['r9_recovery_qualified'],r9_gates=gates,r10_closure_qualified=out['r10_closure_qualified'],r10_gates=cg,recommended_historical_profile=out['recommended_historical_profile'])))
    assert out['r9_recovery_qualified'],'R9 coverage gate failed; retain R8'
if __name__=='__main__':main()
