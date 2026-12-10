"""Reproduce retrospective R15 rank consensus on R13 and R14 Tiny CI artifacts.
No new inference, training, or label-dependent gating."""
import json,zipfile,sys
from pathlib import Path
from intent_resolution import resolve,grouped_calibration
from small_regions import iou
def read(p,n):
    with zipfile.ZipFile(p) as z:return json.loads(z.read(n))
def run(r13,r14):
    n=read(r14,'sandwich-report.json')['rows']
    c={r['id']:r for r in read(r13,'paired-opencv-report.json')['rows']}
    d={r['id']:r for r in read(r14,'editorial-report.json')['rows']}
    rows=[]
    for x in n:
        k=x['id'];a,b=c[k],d[k]
        if x['analysis_raster_sha256']!=a['pixel_sha256'] or a['pixel_sha256']!=b['pixel_sha256']:raise ValueError('pixel mismatch '+k)
        native,classic,semantic=x['ranked'],a['proposals'],b['semantic_detections'];truth=x['truth'][0]
        g=resolve(native,classic);full=resolve(native,classic,semantic);adaptive=full if g['needs_recovery'] else g
        def stat(p):return dict(hit=bool(p and iou(p[0]['bbox'],truth)>=.5),top8=any(iou(q['bbox'],truth)>=.5 for q in p[:8]))
        rows.append(dict(id=k,group=k.rsplit('-',1)[0],pixel_sha256=x['analysis_raster_sha256'],r13=stat(native),opencv=stat(classic),geometry=stat(g['regions']),adaptive=stat(adaptive['regions']),full=stat(full['regions']),detector_called=g['needs_recovery'],margin=adaptive['margin']))
    totals={m:{'top1':sum(r[m]['hit'] for r in rows),'top8':sum(r[m]['top8'] for r in rows)} for m in ('r13','opencv','geometry','adaptive','full')}
    cal=grouped_calibration([dict(group=r['group'],hit=r['adaptive']['hit'],margin=r['margin']) for r in rows])
    # The held-out constant baseline is important: do not publish calibration
    # if the proposed margin bins have a worse Brier score.
    base=[]
    for r in rows:
        other=[q for q in rows if q['group']!=r['group']]
        p=(sum(q['adaptive']['hit'] for q in other)+1)/(len(other)+2)
        base.append((p-r['adaptive']['hit'])**2)
    cal['heldout_constant_brier']=sum(base)/len(base)
    cal['promotion_allowed']=cal['brier']<cal['heldout_constant_brier']
    return dict(scope='exact stored low-pixel evidence; no actual new inference or timing',cases=len(rows),totals=totals,detector_calls=sum(r['detector_called'] for r in rows),calibration=cal,rows=rows)
if __name__=='__main__':
    r=run(*sys.argv[1:3]);Path(sys.argv[3]).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps({k:v for k,v in r.items() if k not in ('rows','calibration')}))
