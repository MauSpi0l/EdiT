"""PR017 R2: evidence-only review ranking and protected aspect-ratio crop.
Uses R1 source/identity validation, R16 exact bounded rank and a TROJAN work
quota. No new inference or journal writes. Baseline rank remains untouched.
"""
import argparse,json,math,time
from scene_composition_r1 import run as correlate,require
from bounded_rank import bounded
from trojan_evidence import EvidenceScheduler
from small_regions import iou

def shelves(frame):
    native=[dict(bbox=b,source='native_rank',native_rank=i+1) for i,b in enumerate(frame['original_ranked_regions'])]
    # Mask shelf is complementary geometry, not an independent semantic vote.
    # Rank it by existing native support; area breaks ties only.
    support={o['id']:0. for o in frame['measured_objects']}
    for r in frame['region_correlations']:
        for m in r['matches']:
            support[m['id']]=max(support[m['id']],m['bbox_iou']/r['rank'])
    objects=sorted(frame['measured_objects'],key=lambda o:(-support[o['id']],-o['area_fraction'],o['id']))
    extra=[dict(bbox=o['bbox'],source='measured_surface',track_id=o['id']) for o in objects]
    return native,extra

def propose(native,extra):
    q=bounded(native,[],extra=extra,limit=8,memo={})
    # No rank score is represented as a probability.
    return dict(state=q['state'],regions=q['regions'],margin=q['margin'],needs_recovery=q['needs_recovery'],search=q['search'])

def crop(frame,w,h,ratio,protected,padding,previous=None):
    a,b=ratio;g=math.gcd(a,b);a//=g;b//=g
    k=min(w//a,h//b)
    if k<1:return dict(state='unsupported_aspect')
    cw,ch=k*a,k*b
    objects={o['id']:o for o in frame['measured_objects']}
    if any(i not in objects for i in protected):return dict(state='missing_protected_identity')
    # Each selected mask's enclosing pixel rectangle is sufficient to
    # guarantee 100% retention of its currently measured pixels.
    boxes=[objects[i]['bbox'] for i in protected]
    x0=min(round(v[0]*w) for v in boxes);x1=max(round((v[0]+v[2])*w) for v in boxes)
    y0=min(round(v[1]*h) for v in boxes);y1=max(round((v[1]+v[3])*h) for v in boxes)
    x0=max(0,x0-padding);x1=min(w,x1+padding);y0=max(0,y0-padding);y1=min(h,y1+padding)
    lx,hx=max(0,x1-cw),min(x0,w-cw);ly,hy=max(0,y1-ch),min(y0,h-ch)
    if lx>hx or ly>hy:return dict(state='protected_surfaces_do_not_fit')
    # Projection onto the feasible integer interval minimizes motion from
    # the previous accepted origin (only with explicitly allowed continuity).
    tx,ty=previous[:2] if previous is not None else (round((x0+x1-cw)/2),round((y0+y1-ch)/2))
    x,y=min(hx,max(lx,tx)),min(hy,max(ly,ty))
    return dict(state='protected_crop_review',rect_px=[x,y,cw,ch],protected_ids=protected,measured_retention=1.,feasible_origins=[lx,hx,ly,hy],movement_px=math.hypot(x-previous[0],y-previous[1]) if previous is not None else None)

def plan(report,budget=120,ratio=None,protected=(),padding=0,continuous=()):
    require(report['applied'] is False,'read-only report')
    require(len(report['frames'])<=120,'frame budget')
    protected=list(protected);continuous=set(continuous)
    require((ratio is None)==(not protected),'aspect and explicit protected identities required together')
    require(len(protected)<=32 and len(set(protected))==len(protected) and all(type(i)==int and i>0 for i in protected),'protected identities')
    require(type(padding)==int and 0<=padding<=32,'padding')
    if ratio is not None:require(len(ratio)==2 and all(type(v)==int and 1<=v<=192 for v in ratio),'aspect ratio')
    require(all(type(i)==int and 0<i<len(report['frames']) for i in continuous),'continuity index')
    w,h=report['grid'];scheduler=EvidenceScheduler(budget);frames=[];last_crop=None
    audit=dict(rank_iou_evaluations=0,exhaustive_rank_iou_evaluations=0,protected_crops=0,crop_abstentions=0,missing_objects=0,neural_calls=0)
    for i,f in enumerate(report['frames']):
        require(f['frame']==i,'frame order')
        native,extra=shelves(f)
        if extra:
            state,q=scheduler.stage('composition_rank','r16-mask-shelf-v1',dict(grid=[w,h],native=native,extra=extra),lambda:propose(native,extra))
            if state=='computed':
                for k in ('rank_iou_evaluations','exhaustive_rank_iou_evaluations'):audit[k]+=q['search'].get(k,0)
        else:state,q='no_measured_surfaces',None;audit['missing_objects']+=1
        c=None
        if ratio is not None:
            keep=i>0 and (i in continuous or f['raster_sha256']==report['frames'][i-1]['raster_sha256'])
            c=crop(f,w,h,ratio,protected,padding,last_crop if keep else None)
            last_crop=c.get('rect_px');audit['protected_crops']+=int(last_crop is not None);audit['crop_abstentions']+=int(last_crop is None)
        frames.append(dict(**f,review_rank_state=state,review_rank=q,protected_crop=c))
    return dict(report,frames=frames,composition_audit=dict(audit,scheduler=scheduler.audit,rank_budget=budget),scope='R1 verified descriptors, R16 review-only alternatives, protected crop proposals; no aesthetic probability or auto apply')

def main():
    p=argparse.ArgumentParser()
    for k in ('bundle','masks','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--depth');p.add_argument('--budget',type=int,default=120);p.add_argument('--ratio',type=int,nargs=2);p.add_argument('--protect',type=int,nargs='*',default=[]);p.add_argument('--padding',type=int,default=0);p.add_argument('--continuous',type=int,nargs='*',default=[])
    a=p.parse_args();t=time.perf_counter()
    r=plan(correlate(a.bundle,a.masks,a.depth),a.budget,a.ratio,a.protect,a.padding,a.continuous)
    r['composition_audit']['total_ms']=(time.perf_counter()-t)*1000
    with open(a.output,'x') as f:json.dump(r,f,allow_nan=False,indent=2)
    print(json.dumps(r['composition_audit'],allow_nan=False))
if __name__=='__main__':main()
