"""Compare exact same encoded source bytes and preserve error causes by source."""
import json,sys,collections
from pathlib import Path
def run(base,new,provider):
    a={r['id']:r for r in base['rows']};b={r['id']:r for r in new['rows']}
    if a.keys()!=b.keys():raise ValueError('case set mismatch')
    prior={r['source']+'-'+str(r['variant']):r for r in provider['rows']}
    groups=collections.defaultdict(collections.Counter);rows=[]
    for k,x in a.items():
        y=b[k]
        if 'counts' not in x or 'counts' not in y:raise ValueError('failed frame')
        if x['sha256']!=y['sha256'] or x['frame']!=y['frame'] or x['truth']!=y['truth']:raise ValueError('source identity mismatch')
        if len(x['truth'])!=1:raise ValueError('single editorial target protocol')
        def state(r):
            return 'hit' if r['counts']['ranked_top1']['tp'] else 'ranking' if r['counts']['ranked_top8']['tp'] else 'coverage'
        s,t=state(x),state(y);g=groups[k.rsplit('-',1)[0]];g[s+'->'+t]+=1
        if k in prior:g['opencv_preencode_hit']+=int(prior[k]['top_iou']>=.5)
        rows.append(dict(id=k,sha256=x['sha256'],before=s,after=t,truth=x['truth'],baseline_regions=x['ranked'],candidate_regions=y['ranked']))
    transitions=collections.Counter(r['before']+'->'+r['after'] for r in rows)
    return dict(scope='same encoded video hashes; OpenCV pre-encode is contextual, not paired pixel comparator; no training or oracle in inference',cases=len(rows),transitions=dict(transitions),groups={k:dict(v) for k,v in groups.items()},rows=rows)
if __name__=='__main__':
    result=run(*[json.loads(Path(p).read_text()) for p in sys.argv[1:4]])
    Path(sys.argv[4]).write_text(json.dumps(result,indent=2,allow_nan=False))
    print(json.dumps({k:v for k,v in result.items() if k!='rows'}))
