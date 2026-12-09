"""COCO128 independent object-box regression, no training, no redistribution.
COCO classes are not exhaustive composition annotations. Same eight-proposal budget."""
import argparse,json,time,statistics,math,hashlib
from pathlib import Path
import cv2 as cv
from regions import primary
from small_regions import small_regions,iou
def match(truth,pred):
    edges=[[j for j,p in enumerate(pred) if iou(t,p)>=.5] for t in truth];owners={}
    def augment(i,seen):
        for j in edges[i]:
            if j in seen:continue
            seen.add(j)
            if j not in owners or augment(owners[j],seen):owners[j]=i;return True
        return False
    for i in sorted(range(len(truth)),key=lambda i:truth[i][2]*truth[i][3]):augment(i,set())
    return set(owners.values())
def run(root):
    rows=[];missing=[]
    images=sorted((root/'images/train2017').glob('*.jpg'))
    if len(images)!=128:raise ValueError(f'Expected 128 images, found {len(images)}')
    for path in images:
        lp=root/'labels/train2017'/(path.stem+'.txt')
        if not lp.is_file():missing.append(path.name);continue
        truth=[]
        for line in lp.read_text().splitlines():
            if not line.strip():continue
            cls,x,y,w,h=map(float,line.split());x0=max(0.,x-w/2);y0=max(0.,y-h/2);x1=min(1.,x+w/2);y1=min(1.,y+h/2)
            if not all(math.isfinite(v) for v in (cls,x,y,w,h)) or x1<=x0 or y1<=y0:raise ValueError('annotation')
            truth.append([x0,y0,x1-x0,y1-y0])
        im=cv.imread(str(path));assert im is not None
        h,w=im.shape[:2];scale=192/max(w,h);im=cv.cvtColor(cv.resize(im,(max(16,round(w*scale)),max(16,round(h*scale))),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB)
        start=time.perf_counter();base=primary(im)['proposals'];small=small_regions(im);ms=(time.perf_counter()-start)*1000
        # Reserve up to 3 slots for the small-region branch, without comparing uncalibrated scores.
        mix=[]
        for r in base[:5]+small[:3]+base[5:]+small[3:]:
            b=r['bbox']
            if all(iou(b,p)<.55 for p in mix):mix.append(b)
            if len(mix)==8:break
        small_ids={i for i,t in enumerate(truth) if t[2]*t[3]<=.02}
        counts={}
        for name,p in [('r7',[r['bbox'] for r in base]),('r8',mix)]:
            hits=match(truth,p);counts[name]=dict(tp=len(hits),fp=len(p)-len(hits),fn=len(truth)-len(hits),small_tp=len(hits&small_ids),small_total=len(small_ids))
        rows.append(dict(source=path.name,sha256=hashlib.sha256(path.read_bytes()).hexdigest(),counts=counts,ms=ms))
    metrics={}
    for name in ['r7','r8']:
        totals={k:sum(row['counts'][name][k] for row in rows) for k in ['tp','fp','fn','small_tp','small_total']}
        d=totals;metrics[name]=dict(**d,precision=d['tp']/max(1,d['tp']+d['fp']),recall=d['tp']/max(1,d['tp']+d['fn']),small_recall=d['small_tp']/max(1,d['small_total']))
    return dict(scope='independent external COCO128 object boxes, no semantic classifier, same eight proposals, no video or composition-gate claim',images=len(images),evaluated=len(rows),unannotated=missing,metrics=metrics,median_ms=statistics.median(r['ms'] for r in rows),rows=rows)
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('root',type=Path);p.add_argument('output',type=Path);a=p.parse_args();r=run(a.root);a.output.write_text(json.dumps(r,indent=2));print(json.dumps({k:v for k,v in r.items() if k!='rows'}))
