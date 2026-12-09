"""Independent release evidence audit. Stdlib only. Never tune a model or
change a threshold using evaluation labels. Compare future reports to a
frozen same-protocol report, not to unrelated corpus totals."""
import argparse,collections,hashlib,json,math,re
from pathlib import Path
DEV=('fit','calibration')
EVAL=('historical_additional','r19_holdout','new_holdout','final_holdout')
HEX=re.compile(r'^[0-9a-f]{64}$')
def read(path):
    with Path(path).open('rb') as f:raw=f.read(8*1024*1024+1)
    if len(raw)>8*1024*1024:raise ValueError('report budget')
    return json.loads(raw),hashlib.sha256(raw).hexdigest()
def counts(v):
    x=tuple(v[k] for k in ('tp','fp','fn'))
    if any(type(i)!=int or i<0 for i in x):raise ValueError('invalid counts')
    return x
def rates(x):
    t,p,n=x
    return dict(tp=t,fp=p,fn=n,precision=t/max(1,t+p),recall=t/max(1,t+n),f1=2*t/max(1,2*t+p+n))
def total(gs,k):
    return rates(tuple(sum(counts(g[k])[i] for g in gs) for i in range(3)))
def audit(r):
    if set(r['results'])!=set(DEV+EVAL):raise ValueError('split contract')
    groups=r['results'];rows=collections.defaultdict(list);names=set()
    for a in r['rows']:
        if a['image'] in names or a['split'] not in groups:raise ValueError('duplicate image or unknown split')
        names.add(a['image']);rows[a['split']].append(a)
        for k in ('pixel_sha256','annotation_sha256'):
            if not HEX.fullmatch(a[k]):raise ValueError('digest')
        if type(a['objects'])!=int or a['objects']<0:raise ValueError('object count')
        if counts(a['metrics'])[0]+counts(a['metrics'])[2]!=a['objects']:raise ValueError('row objects')
        if a['matched']!=a['metrics']['tp']:raise ValueError('matching count')
    winner=r['chosen'];variant=r.get('promotion_variant',winner)
    if variant not in (winner,'positive_recovery'):raise ValueError('variant')
    m=r['models'][winner]
    if variant=='positive_recovery' and m['profile'] not in ('geometry','scale'):raise ValueError('variant features')
    # Verify calibration winner from recorded calibration metrics only.
    expected=max(r['models'],key=lambda k:(r['models'][k]['calibration']['precision'],r['models'][k]['calibration']['recall'],k.startswith('low'),-len(r['models'][k]['features'])))
    if expected!=winner:raise ValueError('calibration winner')
    reasons=[];summary={}
    for name in DEV+EVAL:
        rr=rows[name];g=groups[name]
        if len(rr)!=12:raise ValueError('split size')
        n=sum(a['objects'] for a in rr)
        for k,v in g.items():
            if isinstance(v,dict) and 'tp' in v:
                x=counts(v)
                if x[0]+x[2]!=n:raise ValueError('profile object count')
                for f,s in rates(x).items():
                    if f in ('precision','recall','f1') and not math.isclose(v[f],s,abs_tol=1e-9):raise ValueError('metric arithmetic')
        for k in ('box_tp','high_box_tp','low_raw_oracle','high_raw_oracle'):
            if g[k]!=sum(a[k] for a in rr) or not 0<=g[k]<=n:raise ValueError('coverage accounting')
        a=counts(g[variant]);raw=counts(g['r19_lazy'])
        if a!=tuple(sum(counts(q['metrics'])[i] for q in rr) for i in range(3)):raise ValueError('row/aggregate mismatch')
        if name in EVAL:
            if a[0]<raw[0]:reasons.append(name+':lost_true_positive')
            if a[1]>raw[1]:reasons.append(name+':more_false_positive')
        summary[name]=dict(objects=n,candidate=rates(a),coverage=rates(raw),balanced=rates(counts(g['r19_masked'])))
    gs=[groups[k] for k in EVAL]
    a=total(gs,variant);b=total(gs,'r19_masked')
    if a['precision']<b['precision'] or a['f1']<b['f1']:reasons.append('aggregate_below_balanced')
    gate=dict(eligible=not reasons,profile=winner,variant=variant,route=m['route'],reasons=reasons)
    if any(r['qualification'][k]!=v for k,v in gate.items()):raise ValueError('reported gate mismatch')
    return dict(gate=gate,photos=len(names),evaluation_photos=48,evaluation_objects=a['tp']+a['fn'],profiles={k:total(gs,k) for k in ('r19_lazy','r19_masked','adaptive',winner,variant)},iou75=total([g['iou75'] for g in gs],variant),splits=summary,architecture='frozen',scope='same dataset; not general video or export alpha')
def compare(old,new):
    # Only paired identical images, pixels, annotation and split protocol.
    def identity(r):return {(a['split'],a['image'],a['pixel_sha256'],a['annotation_sha256']) for a in r['rows']}
    if identity(old)!=identity(new):raise ValueError('unpaired evidence; compare separately')
    a=audit(old);b=audit(new)
    k=a['gate']['variant'];j=b['gate']['variant']
    if k!=j or old['models'][a['gate']['profile']]!=new['models'][b['gate']['profile']]:raise ValueError('classifier changed; separate qualification required')
    p=a['profiles'][k];q=b['profiles'][j]
    return dict(pass_regression=all(b['splits'][s]['candidate']['tp']>=a['splits'][s]['candidate']['tp'] and b['splits'][s]['candidate']['fp']<=a['splits'][s]['candidate']['fp'] for s in EVAL) and q['f1']>=p['f1'],baseline=p,current=q)
def main():
    p=argparse.ArgumentParser();p.add_argument('report',type=Path);p.add_argument('--baseline',type=Path);p.add_argument('--output',type=Path);p.add_argument('--require-promotion',action='store_true');a=p.parse_args()
    r,d=read(a.report);out=audit(r);out['report_sha256']=d
    if a.baseline:
        old,h=read(a.baseline);out['regression']=compare(old,r);out['baseline_sha256']=h
    if a.output:
        with a.output.open('x') as f:json.dump(out,f,indent=2,allow_nan=False)
    print(json.dumps(out,indent=2,allow_nan=False))
    if a.require_promotion and not out['gate']['eligible']:raise SystemExit(2)
    if 'regression' in out and not out['regression']['pass_regression']:raise SystemExit(3)
if __name__=='__main__':main()
