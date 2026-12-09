"""Experimental SANDWICH observation association; no GT, no fabricated boxes.
Public-method inspiration: OC-SORT ORU, BoostTrack similarity, sparse assignment.
Not a port of their code or a calibrated probability model.
"""
import math
import numpy as np
from scipy.optimize import linear_sum_assignment
from spatial_evidence_r2 import cues

def iou(a,b):
    a,b=np.asarray(a),np.asarray(b)
    z=np.maximum(0,np.minimum(a[:2]+a[2:],b[:2]+b[2:])-np.maximum(a[:2],b[:2]))
    v=float(np.prod(z))
    return v/max(1e-12,float(np.prod(a[2:])+np.prod(b[2:])-v))

def center(b):
    b=np.asarray(b);return b[:2]+b[2:]/2

def hist(a,b):
    if a is None or b is None:return None
    return float(np.minimum(a,b).sum())

def score(track,d,frame,cam,rich,spatial=False):
    t,b,old,offset=track[-1];dt=frame-t
    b=np.asarray(b);z=np.asarray(d['bbox'])
    v=np.zeros(2)
    if len(track)>1:
        u,c,_,prev=track[-2]
        v=(center(b)-center(c)-(offset-prev))/max(1,t-u)
    p=b.copy();p[:2]+=cam-offset+v*dt
    ov=iou(p,z);raw=iou(b,z)
    size=np.maximum(b[2:],.015)
    distance=float(np.linalg.norm((center(p)-center(z))/(size*(1+.25*(dt-1)))))
    if distance>2 or max(ov,raw)<.05:return None
    if not rich:return max(ov,.85*raw)
    shape=float(np.prod(np.minimum(p[2:],z[2:])/np.maximum(p[2:],z[2:])))**.5
    motion=math.exp(-.5*distance**2)
    parts=[(.38,max(ov,.85*raw)),(.22,motion),(.15,shape)]
    h=hist(old.get('appearance'),d.get('appearance'))
    if h is not None:parts.append((.15,h))
    regional=[hist(x,y) for x,y in zip(old.get('regions') or [],d.get('regions') or [])]
    if regional:parts.append((.10,float(np.mean(regional))))
    if spatial:parts.extend(cues(old.get('spatial'),d.get('spatial')))
    return sum(w*s for w,s in parts)/sum(w for w,s in parts)

def solve(edges,n,m,sparse):
    # Components over real admissible edges. Each row has a private dummy.
    if not edges:return [],0
    adj={}
    for i,j in edges:
        adj.setdefault(i,set()).add(n+j);adj.setdefault(n+j,set()).add(i)
    seen=set();groups=[]
    if sparse:
        for x in sorted(adj):
            if x in seen:continue
            todo=[x];seen.add(x);g=[]
            while todo:
                v=todo.pop();g.append(v)
                for y in sorted(adj[v]):
                    if y not in seen:seen.add(y);todo.append(y)
            groups.append(g)
    else:groups=[list(range(n+m))]
    out=[]
    for g in groups:
        a=sorted(x for x in g if x<n);b=sorted(x-n for x in g if x>=n)
        if not a or not b:continue
        c=np.full((len(a),len(b)+len(a)),1e6)
        for k,i in enumerate(a):
            c[k,len(b)+k]=0
            for l,j in enumerate(b):
                if (i,j) in edges:c[k,l]=-edges[i,j]
        rr,cc=linear_sum_assignment(c)
        out.extend((a[i],b[j]) for i,j in zip(rr,cc) if j<len(b) and c[i,j]<0)
    return sorted(out),len(groups)

def run(rows,rich=True,sparse=True,spatial=False,track_focused=False,staged=False):
    tracks={};next_id=1;output=[];cam=np.zeros(2)
    audit=dict(reobserved=0,components=0,edges=0,possible_edges=0,low_conf_matches=0,iterative_matches=0,birth_veto=0,spatial_scores=0,spatial_skipped=0,certified_singletons=0)
    for row in rows:
        f=row['frame'];ds=row['detections']
        if row.get('cut'):tracks.clear();cam=np.zeros(2)
        cam=cam+np.asarray(row.get('camera_shift') or [0.,0.])
        tracks={k:v for k,v in tracks.items() if 0<f-v[-1][0]<=12}
        ids=sorted(tracks);matched=set();obs=[]
        for weak in (False,True):
            ii=[i for i,k in enumerate(ids) if k not in matched]
            jj=[j for j,d in enumerate(ds) if j not in {o['detection_index'] for o in obs} and (.1<=d['confidence']<.5 if weak else d['confidence']>=.5)]
            edges={};audit['possible_edges']+=len(ii)*len(jj)
            for a,i in enumerate(ii):
                for b,j in enumerate(jj):
                    k=ids[i];d=ds[j]
                    if d['class_id']!=tracks[k][-1][2]['class_id']:continue
                    v=score(tracks[k],d,f,cam,rich,spatial and not staged)
                    if v is not None and v>=(.55 if weak else .35):edges[a,b]=v
            if staged and spatial:
                # Spatial comparison is a selective experimental refinement:
                # keep isolated, strong edges, enrich competing or borderline ones.
                rc={};cc={}
                for a,b in edges:rc[a]=rc.get(a,0)+1;cc[b]=cc.get(b,0)+1
                for (a,b),v in list(edges.items()):
                    if rc[a]==cc[b]==1 and v>=.75:
                        audit['spatial_skipped']+=1;continue
                    audit['spatial_scores']+=1
                    z=score(tracks[ids[ii[a]]],ds[jj[b]],f,cam,rich,True)
                    if z is None or z<(.55 if weak else .35):del edges[a,b]
                    else:edges[a,b]=z
            fixed=[]
            if staged:
                # Exact reduction of isolated positive edges for this objective.
                rc={};cc={}
                for a,b in edges:rc[a]=rc.get(a,0)+1;cc[b]=cc.get(b,0)+1
                fixed=[(a,b) for a,b in edges if rc[a]==cc[b]==1]
                for k in fixed:del edges[k]
                audit['certified_singletons']+=len(fixed)
            audit_fixed=len(fixed)
            if track_focused:
                # Unique mutually preferred matches with a margin, then solve remaining graph.
                while edges:
                    best=[]
                    for (a,b),v in sorted(edges.items()):
                        row_alt=max((z for (x,y),z in edges.items() if x==a and y!=b),default=0.)
                        col_alt=max((z for (x,y),z in edges.items() if y==b and x!=a),default=0.)
                        if v>=max(row_alt,col_alt)+.08:best.append((a,b))
                    if not best:break
                    fixed.extend(best);used_a={a for a,b in best};used_b={b for a,b in best}
                    edges={k:v for k,v in edges.items() if k[0] not in used_a and k[1] not in used_b}
                audit['iterative_matches']+=len(fixed)-(audit_fixed if staged else 0)
            pairs,groups=solve(edges,len(ii),len(jj),sparse)
            pairs=sorted(fixed+pairs)
            audit['components']+=groups;audit['edges']+=len(edges)
            for a,b in pairs:
                k=ids[ii[a]];j=jj[b];d=ds[j]
                if f-tracks[k][-1][0]>1:audit['reobserved']+=1
                # Observation-centric correction: replace extrapolation with the actual
                # measurement; subsequent velocity uses the two real endpoints.
                tracks[k]=(tracks[k]+[(f,d['bbox'],d,cam.copy())])[-2:]
                matched.add(k);audit['low_conf_matches']+=int(weak)
                obs.append(dict(id=k,bbox=d['bbox'],confidence=d['confidence'],detection_index=j))
        used={o['detection_index'] for o in obs}
        for j,d in enumerate(ds):
            if j in used or d['confidence']<.5:continue
            if track_focused and any(iou(d['bbox'],o['bbox'])>=.75 for o in obs):
                audit['birth_veto']+=1;continue
            k=next_id;next_id+=1
            tracks[k]=[(f,d['bbox'],d,cam.copy())]
            obs.append(dict(id=k,bbox=d['bbox'],confidence=d['confidence'],detection_index=j))
        output.append(dict(frame=f,observations=sorted(obs,key=lambda o:o['id'])))
    return dict(frames=output,audit=audit)

def selftest():
    e={(0,0):.8,(0,1):.6,(1,0):.7,(2,2):.9}
    a,_=solve(e,3,3,False);b,_=solve(e,3,3,True)
    assert a==b==[(0,1),(1,0),(2,2)]
    def d(x):return dict(bbox=[x,.2,.2,.4],class_id=0,confidence=.9)
    rows=[dict(frame=i,detections=v) for i,v in enumerate([[d(.1)],[d(.12)],[],[d(.16)],[d(.18)]],1)]
    r=run(rows)
    assert r['audit']['reobserved']==1 and not r['frames'][2]['observations']
    assert len({o['id'] for f in r['frames'] for o in f['observations']})==1
    staged=run(rows,spatial=True,staged=True)
    assert staged['frames']==r['frames'] and staged['audit']['certified_singletons']>0
    rows[-1]['cut']=True
    assert run(rows)['frames'][-1]['observations'][0]['id']==2
if __name__=='__main__':selftest();print('SANDWICH observation, sparse assignment and cut invariants passed')
