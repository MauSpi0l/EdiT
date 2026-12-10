"""PR017 R3: explicit editorial intent, exact segment-wide crop optimization,
narrative roles and source-bound audiovisual review. No auto edits.
"""
import argparse,math,json,time
from pathlib import Path
from scene_composition_r1 import run as correlate,read,require,digest
from scene_composition_r2 import plan,crop
from trojan_evidence import evidence_key
from trojan_provider_contract import ProviderPlan,ORDER

def axis_path(intervals,targets,move_weight,focus_weight):
    """Exact integer minimizer of sum focus L1 + temporal L1; O(T*D).
    Prefix/suffix distance transform avoids all-pairs transitions.
    """
    if not intervals:return [],0
    D=max(hi for lo,hi in intervals)+1;inf=10**12
    dp=[focus_weight*abs(x-targets[0]) if intervals[0][0]<=x<=intervals[0][1] else inf for x in range(D)]
    back=[]
    for (lo,hi),target in zip(intervals[1:],targets[1:]):
        left=[(inf,0)]*D;right=[(inf,0)]*D
        for x in range(D):
            left[x]=min((dp[x],x),(left[x-1][0]+move_weight,left[x-1][1])) if x else (dp[x],x)
        for x in range(D-1,-1,-1):
            right[x]=min((dp[x],x),(right[x+1][0]+move_weight,right[x+1][1])) if x+1<D else (dp[x],x)
        best=[min(a,b) for a,b in zip(left,right)]
        dp=[best[x][0]+focus_weight*abs(x-target) if lo<=x<=hi else inf for x in range(D)]
        back.append([v[1] for v in best])
    cost,x=min((v,i) for i,v in enumerate(dp));path=[x]
    for row in reversed(back):x=row[x];path.append(x)
    return path[::-1],cost

def validate_intent(v,n):
    require(isinstance(v,dict) and set(v)=={'roles','ratio','padding','focus_anchor','continuous','cuts','move_weight','focus_weight','rank_budget','provider_budget','demand','provider_configs'},'intent schema')
    roles=v['roles'];require(isinstance(roles,list) and 1<=len(roles)<=32,'roles')
    require(all(set(r)=={'id','role','protect'} and type(r['id'])==int and r['id']>0 and r['role'] in ('primary','support','context') and type(r['protect'])==bool for r in roles),'role contract')
    require(len({r['id'] for r in roles})==len(roles) and sum(r['role']=='primary' for r in roles)==1 and all(r['protect'] for r in roles if r['role']=='primary'),'one protected primary required')
    require(len(v['ratio'])==2 and all(type(x)==int and 1<=x<=192 for x in v['ratio']),'ratio')
    require(v['focus_anchor'] in ('center','left_third','right_third'),'focus anchor')
    for k in ('continuous','cuts'):
        require(len(set(v[k]))==len(v[k]) and all(type(i)==int and 0<i<n for i in v[k]),'continuity')
    require(not set(v['continuous'])&set(v['cuts']),'conflicting continuity')
    for k,lo,hi in [('move_weight',1,32),('focus_weight',1,32),('padding',0,32),('rank_budget',0,120),('provider_budget',0,480)]:
        require(type(v[k])==int and lo<=v[k]<=hi,'intent budget')
    require(len(set(v['demand']))==len(v['demand']) and set(v['demand'])<=set(ORDER),'provider demand')

def smooth(frames,intent,grid):
    w,h=grid;roles=intent['roles'];primary=next(x['id'] for x in roles if x['role']=='primary');protected=[x['id'] for x in roles if x['protect']]
    continuity=set(intent['continuous']);cuts=set(intent['cuts']);anchor={'center':.5,'left_third':1/3,'right_third':2/3}[intent['focus_anchor']]
    segments=[];segment=[];out=[]
    for i,f in enumerate(frames):
        # Continuity is caller-authorized only. Explicit cuts always dominate.
        if i not in continuity or i in cuts:
            if segment:segments.append(segment);segment=[]
        c=crop(f,w,h,intent['ratio'],protected,intent['padding'])
        out.append(c)
        if 'rect_px' not in c:
            if segment:segments.append(segment);segment=[]
            continue
        obj=next(o for o in f['measured_objects'] if o['id']==primary)
        _,_,cw,ch=c['rect_px'];cx,cy=obj['centroid']
        segment.append((i,c['feasible_origins'],[round(cx*w-anchor*cw),round(cy*h-.5*ch)]))
    if segment:segments.append(segment)
    cost=0;greedy_cost=0;movement=0;greedy_movement=0;focus_cost=0
    for segment in segments:
        xs,cx=axis_path([(v[1][0],v[1][1]) for v in segment],[v[2][0] for v in segment],intent['move_weight'],intent['focus_weight'])
        ys,cy=axis_path([(v[1][2],v[1][3]) for v in segment],[v[2][1] for v in segment],intent['move_weight'],intent['focus_weight']);cost+=cx+cy
        prev=None;greedy=None
        for (i,b,target),x,y in zip(segment,xs,ys):
            c=out[i];_,_,cw,ch=c['rect_px']
            # Reference: online nearest feasible position to the previous
            # origin, with same first-frame preferred position and constraints.
            tx,ty=target if greedy is None else greedy;gx,gy=min(b[1],max(b[0],tx)),min(b[3],max(b[2],ty))
            gm=0 if greedy is None else abs(gx-greedy[0])+abs(gy-greedy[1])
            mm=0 if prev is None else abs(x-prev[0])+abs(y-prev[1])
            focus=abs(x-target[0])+abs(y-target[1]);gf=abs(gx-target[0])+abs(gy-target[1])
            greedy_cost+=intent['focus_weight']*gf+intent['move_weight']*gm
            movement+=mm;greedy_movement+=gm;focus_cost+=focus
            require(b[0]<=x<=b[1] and b[2]<=y<=b[3],'crop feasibility')
            c.update(rect_px=[x,y,cw,ch],movement_px_l1=mm,focus_error_px_l1=focus,online_reference_rect_px=[gx,gy,cw,ch],state='protected_segment_crop_review')
            prev=(x,y);greedy=(gx,gy)
    require(cost<=greedy_cost,'global objective regression')
    return out,dict(segments=len(segments),feasible=sum('rect_px' in c for c in out),abstained=sum('rect_px' not in c for c in out),objective=cost,online_objective=greedy_cost,movement_px_l1=movement,online_movement_px_l1=greedy_movement,focus_error_px_l1=focus_cost)

def geometry_rows(g,r,cuts=()):
    if g is None:return {}
    require(g['applied'] is False and g['source_sha256']==r['source_sha256'] and g['association']==r['association'] and g['grid']==r['grid'] and g['mask_report_sha256']==r['mask_report_sha256'],'geometry binding')
    out={};require(type(g['track'])==int and g['track']>0 and len(g['frames'])<=len(r['frames']),'geometry track')
    anchor=g.get('anchor_frame');require(type(anchor)==int and 0<=anchor<len(r['frames']),'geometry anchor frame')
    require(bool(g['frames']) and g['frames'][0]['frame']==anchor and g['frames'][0]['state']=='explicit_anchor','geometry explicit anchor')
    anchor_row=g['frames'][0];anchor_object=next((o for o in r['frames'][anchor]['measured_objects'] if o['id']==g['track']),None)
    require(anchor_object is not None,'geometry anchor identity')
    barrier=min((c for c in cuts if c>anchor),default=len(r['frames']))
    for row in g['frames']:
        i=row['frame'];require(type(i)==int and 0<=i<len(r['frames']) and i not in out and row['raster_sha256']==r['frames'][i]['raster_sha256'],'geometry raster')
        obj=next((o for o in r['frames'][i]['measured_objects'] if o['id']==g['track']),None)
        ok=row['state'] in ('explicit_anchor','exact_reuse','projective_review_candidate')
        if ok:
            require(obj is not None and anchor<=i<barrier,'geometry identity or cut barrier')
            require((row['state']=='explicit_anchor')==(i==anchor),'geometry anchor state')
            if row['state']=='exact_reuse':
                require(row['raster_sha256']==anchor_row['raster_sha256'] and row['polygon_px']==anchor_row['polygon_px'] and obj['mask_sha256']==anchor_object['mask_sha256'],'geometry exact reuse mismatch')
        if ok:
            poly=row['polygon_px'];w,h=r['grid'];require(len(poly)==4 and all(len(p)==2 and all(type(z) in (float,int) and math.isfinite(z) for z in p) and 0<=p[0]<w and 0<=p[1]<h for p in poly),'geometry polygon')
            if row['state']=='projective_review_candidate':require(0<=row['validation_rmse_px']<=2 and 0<=row['validation_p90_px']<=2.5 and row['validation_samples']>=4,'geometry heldout')
        out[i]=dict(track=g['track'],candidate=ok,state=row['state'])
    return out

def av_rows(a,r):
    if a is None:return {}
    require(a['applied'] is False and a['source_sha256']==r['source_sha256'] and a['manifest_sha256']==r['manifest_sha256'] and digest(a['pcm_sha256']) and a['sample_rate']==48000 and len(a['frames'])==len(r['frames']),'AV binding')
    num,den=a['fps'];require(type(num)==type(den)==int and num>0 and den>0 and 4<=num/den<=120,'AV timebase')
    require(a['duration_samples']==len(r['frames'])*48000*den//num,'AV duration')
    out={}
    for i,f in enumerate(a['frames']):
        start=i*48000*den//num;end=(i+1)*48000*den//num
        require(f['frame']==i and f['raster_sha256']==r['frames'][i]['raster_sha256'] and f['sample']==start and f['end_sample']==end,'AV frame clock')
        require(f['protection'] in ('clear','unknown','locked','protected') and f['action'] in ('hold','cut','dissolve','slide','color_pulse','graphic_accent') and (f['protection']=='clear' or f['action']=='hold'),'AV protection')
        beat=f['beat_sample'];err=f['beat_error_samples']
        require((beat is None and err is None) or (type(beat)==type(err)==int and 0<=beat<a['duration_samples'] and err==beat-start and abs(err)<=min((end-start)//2,1920)),'AV beat alignment')
        out[i]=f
    return out

def develop(bundle,masks,intent,depth=None,geometry=None,av=None):
    start=time.perf_counter();r=correlate(bundle,masks,depth)
    return develop_prepared(r,masks,intent,depth,geometry,av,start)

def develop_prepared(r,masks,intent,depth=None,geometry=None,av=None,start=None):
    # Internal reuse of the already validated in-memory R1 report.
    start=time.perf_counter() if start is None else start;validate_intent(intent,len(r['frames']))
    raw,mh=read(masks);require(mh==r['mask_report_sha256'],'mask report changed')
    d,dh=read(depth) if depth else (None,None);require(dh==r['depth_report_sha256'],'depth report changed')
    g,gh=read(geometry) if geometry else (None,None);a,ah=read(av) if av else (None,None)
    geo=geometry_rows(g,r,intent['cuts']);audio=av_rows(a,r)
    q=plan(r,budget=intent['rank_budget']);crops,crop_audit=smooth(q['frames'],intent,r['grid'])
    scheduler=ProviderPlan(r['source_sha256'],r['grid'],r['association'],intent['provider_budget'],intent['provider_configs'])
    primary=next(x['id'] for x in intent['roles'] if x['role']=='primary')
    out=[];previous=None
    for i,f in enumerate(q['frames']):
        available_ids={o['id'] for o in f['measured_objects']}
        roles=[dict(x,observed=x['id'] in available_ids) for x in intent['roles']]
        focus=primary in available_ids
        now={x['id'] for x in roles if x['observed']}
        connected=i in intent['continuous'] and i not in intent['cuts']
        changes=dict(newly_observed=sorted(now-previous),not_observed=sorted(previous-now)) if previous is not None and connected else None
        previous=now
        context=evidence_key('measured_partition','v1',raw['measured'][i])
        available={'recognition':dict(report_sha256=mh,kind='associated_observations_not_raw_detector',count=len(raw['measured'][i]['observations'])),'masks':dict(report_sha256=mh,count=len(available_ids),unresolved=len(raw['frames'][i]['items'])-len(available_ids))}
        if d is not None and digest(d['frames'][i]['map_sha256']):available['depth']=dict(report_sha256=dh,count=len(f['relative_depth_relations']))
        if i in geo:available['geometry']=dict(report_sha256=gh,**geo[i])
        provider=scheduler.frame(i,f['raster_sha256'],available,intent['demand'],context)
        cue=audio.get(i);review=None
        if cue is not None:
            reason='native_cygnus_review'
            action=cue['action']
            if not focus or 'rect_px' not in crops[i]:action='hold';reason='protected_focus_or_crop_unresolved'
            review=dict(sample=cue['sample'],beat_error_samples=cue['beat_error_samples'],native_action=cue['action'],review_action=action,reason=reason,protection=cue['protection'])
        out.append(dict(**f,narrative_roles=roles,primary_observed=focus,observation_changes=changes,segment_crop=crops[i],provider_plan=provider,audiovisual_review=review))
    return dict(q,frames=out,intent=intent,geometry_report_sha256=gh,av_report_sha256=ah,narrative_audit=dict(primary_observed=sum(f['primary_observed'] for f in out),crop=crop_audit,provider_requests=scheduler.used,provider_budget=scheduler.budget,provider_inferences_executed=0,audiovisual_frames=len(audio),elapsed_ms=(time.perf_counter()-start)*1000),scope='explicit intent and review-only narrative roles, optimal constrained crop, imported provider plan and caller-aligned native AV cues; no semantic story inference or automatic edit')

def main():
    p=argparse.ArgumentParser()
    for k in ('bundle','masks','intent','output'):p.add_argument('--'+k,required=True)
    for k in ('depth','geometry','av'):p.add_argument('--'+k)
    a=p.parse_args();intent,_=read(a.intent,65536);out=develop(a.bundle,a.masks,intent,a.depth,a.geometry,a.av)
    with open(a.output,'x') as f:json.dump(out,f,allow_nan=False,indent=2)
    print(json.dumps(out['narrative_audit'],allow_nan=False))
if __name__=='__main__':main()
