"""Paired T01/T02 directional-occlusion ablation.
The synthetic detector supplies visible boxes; latent extent is separately
scored against full-object geometry. Not an official MOT evaluation."""
import json,sys,tempfile,subprocess
from pathlib import Path
from track_t01_bench import corpus as original,measure,obj
from small_regions import iou

def scenarios():
    for axis in ('left','right','top','bottom'):
        rows=[];truth=[];full=[]
        for f in range(30):
            x=.18+.006*f;y=.24+.002*f;w=.16;h=.22
            a=obj(x,y,4,w=w,h=h);extent=a['bbox'][:];ds=[a];visible=[(1,a['bbox'])]
            if 7<=f<=18:
                frac=.25
                if axis=='left':a['bbox']=[x+w*(1-frac),y,w*frac,h];b=obj(x,y,42,w=w*(1-frac),h=h)
                elif axis=='right':a['bbox']=[x,y,w*frac,h];b=obj(x+w*frac,y,42,w=w*(1-frac),h=h)
                elif axis=='top':a['bbox']=[x,y+h*(1-frac),w,h*frac];b=obj(x,y,42,w=w,h=h*(1-frac))
                else:a['bbox']=[x,y,w,h*frac];b=obj(x,y+h*frac,42,w=w,h=h*(1-frac))
                if f%3==0:a['confidence']=.22
                ds.append(b);visible=[(1,a['bbox']),(2,b['bbox'])]
            if f%2:ds.reverse()
            rows.append(dict(frame=f,detections=ds));truth.append(visible);full.append(extent if 7<=f<=18 else None)
        yield axis,rows,truth,full
    # Actual contraction with no explaining occluder; never invent a full box.
    rows=[];truth=[];full=[]
    for f in range(30):
        scale=1.-.018*f
        a=obj(.2+.004*f,.3,4,w=.18*scale,h=.24*scale)
        rows.append(dict(frame=f,detections=[a]));truth.append([(1,a['bbox'])]);full.append(None)
    yield 'true_scale',rows,truth,full

def run(exe):
    cases={}
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        all_cases=[(n,r,t,[None]*len(r)) for n,(r,t) in original().items()]+list(scenarios())
        for name,frames,truth,full in all_cases:
            cases[name]={}
            for directional in (False,True):
                label='t02' if directional else 't01';q=root/f'{name}-{label}.json';o=root/f'{name}-{label}-out.json'
                q.write_text(json.dumps(dict(source_sha256='a'*64,frames=frames,directional=directional)))
                r=subprocess.run([exe,'multi-track',str(q),str(o)],check=True,capture_output=True,text=True,timeout=30)
                report=json.loads(o.read_text());metric=measure(report,truth);est=[];wrong=0
                for row,gt in zip(report['frames'],full):
                    for v in row['observations']:
                        if v.get('extent_estimate') is None:continue
                        assert v['bbox'] is not None and not v['appearance_updated']
                        if gt is not None and v['id']==1:est.append(iou(v['extent_estimate'],gt))
                        else:wrong+=1
                metric.update(partial_matches=sum(v['partial_matches'] for v in report['frames']),extent_hits=sum(x>=.75 for x in est),extent_count=len(est),wrong_extent=wrong,**json.loads(r.stdout))
                cases[name][label]=metric
            a,b=cases[name]['t01'],cases[name]['t02']
            if name in original():
                assert all(a[k]==b[k] for k in ('tp','fp','fn','id_switches','identity_f1_proxy')),name
            if name=='true_scale':assert b['partial_matches']==0
            if name in ('left','right','top','bottom'):
                assert b['extent_hits']>=10 and b['wrong_extent']==0,name
                assert b['id_switches']<=a['id_switches'] and b['tp']>=a['tp'],name
    return dict(scope='11 synthetic scenarios, same visible detections; directional full extent estimate scored separately; no official MOT metrics',cases=cases)
if __name__=='__main__':
    r=run(sys.argv[1]);Path(sys.argv[2]).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
