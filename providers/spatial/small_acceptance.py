import cv2 as cv,numpy as np,json,statistics,time,sys
from pathlib import Path
from small_regions import small_regions,iou
from regions import primary
def run():
    rng=np.random.default_rng(801);rows=[]
    for j in range(60):
        h,w=144,192; rgb=np.clip(np.ones((h,w,3))*rng.integers(35,170,3)+rng.normal(0,2,(h,w,3)),0,255).astype(np.uint8)
        x=int(rng.integers(20,w-20));y=int(rng.integers(20,h-20));r=int(rng.integers(3,13));truth=np.zeros((h,w),np.uint8)
        if j%2:cv.circle(truth,(x,y),r,1,-1)
        else:cv.rectangle(truth,(x-r,y-r),(x+r,y+r),1,-1)
        color=np.clip(np.array(rgb[y,x],int)+np.array([65,-35,50]),0,255);rgb[truth>0]=color
        bx,by,bw,bh=cv.boundingRect(truth);box=[bx/w,by/h,bw/w,bh/h]
        old=primary(rgb)['proposals'];t=time.perf_counter();q=small_regions(rgb);ms=(time.perf_counter()-t)*1000
        rows.append(dict(case=j,old=max([iou(v['bbox'],box) for v in old],default=0),small=max([iou(v['bbox'],box) for v in q],default=0),top=iou(q[0]['bbox'],box) if q else 0,proposals=len(q),ms=ms))
    neg=[]
    for j in range(20):
        a=np.clip(np.ones((144,192,3))*rng.integers(35,170,3)+rng.normal(0,2,(144,192,3)),0,255).astype(np.uint8);neg.append(len(small_regions(a)))
    return dict(scope='synthetic scale/location randomized small targets and noise-only negatives, not external video',n=len(rows),old_any=sum(int(r['old']>=.5) for r in rows),small_any=sum(int(r['small']>=.5) for r in rows),top=sum(int(r['top']>=.5) for r in rows),negative_rejected=sum(n==0 for n in neg),negative_cases=len(neg),median_ms=statistics.median(r['ms'] for r in rows),rows=rows)
if __name__=='__main__':
    r=run();Path(sys.argv[1]).write_text(json.dumps(r,indent=2));print(json.dumps({k:v for k,v in r.items() if k!='rows'}));assert r['top']>=54 and r['negative_rejected']==20
