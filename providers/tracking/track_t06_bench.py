"""Native temporal workload. No ground truth supplied to tracker except
explicit first/refreshed mask seeds; future labels used only after inference."""
import json,sys,hashlib,tempfile,subprocess,time
from pathlib import Path
import numpy as np
import cv2 as cv
from track_t03_bench import synthetic
from track_t01_bench import obj,measure
def call(exe,cmd,args):
    return subprocess.run([exe,cmd,*map(str,args)],check=True,capture_output=True,text=True,timeout=120)
def sha(a):return hashlib.sha256(a.tobytes()).hexdigest()
def unpack(runs,w,h):
    a=np.zeros(w*h,np.uint8)
    for s,n in runs:a[s:s+n]=1
    return a.reshape(h,w)
def overlap(a,b):
    u=np.logical_or(a,b).sum();return float(np.logical_and(a,b).sum()/max(1,u))
def surface(exe,root):
    rng=np.random.default_rng(6);w,h=192,144
    gray=rng.integers(0,24,(h,w),np.uint8);masks=[]
    for (x0,x1) in [(8,80),(112,184)]:
        m=np.zeros_like(gray);m[12:132,x0:x1]=1;gray[m>0]=rng.integers(32,256,int(m.sum()),np.uint8);masks.append(m)
    cases={}
    for kind in ('translation','rotation_scale','cut','texture_loss'):
        path=root/f'{kind}.raw';manifest=root/f'{kind}.json';out=root/f'{kind}-out.json';rows=[];truth=[]
        with path.open('wb') as file:
            for i in range(5):
                if kind=='rotation_scale':M=cv.getRotationMatrix2D((w/2,h/2),i*0.7,1.+i*.005);M[0,2]+=i
                else:M=np.float64([[1,0,i*2],[0,1,i]])
                image=cv.warpAffine(gray,M,(w,h),flags=cv.INTER_NEAREST);gt=[cv.warpAffine(m,M,(w,h),flags=cv.INTER_NEAREST) for m in masks]
                if kind=='texture_loss' and i>=2:image[:]=0
                file.write(image.tobytes());seeds=[]
                if i==0:
                    for j,m in enumerate(gt,1):seeds.append(dict(id=j,sha256=sha(m)));file.write(m.tobytes())
                rows.append(dict(frame=i,sha256=sha(image),cut=kind=='cut' and i==2,seeds=seeds));truth.append(gt)
        manifest.write_text(json.dumps(dict(source_sha256='a'*64,width=w,height=h,radius=12,max_age=4,frames=rows)))
        t=call(exe,'surface-track',[manifest,path,out]);report=json.loads(out.read_text());scores=[];missing=0;tests=0;wrong=0
        for f,gt in zip(report['frames'][1:],truth[1:]):
            for item in f['items']:
                if item['surface']:tests+=item['surface']['tested_patches']
                if item['mask_runs'] is None:missing+=1;continue
                scores.append(overlap(unpack(item['mask_runs'],w,h),gt[item['id']-1]))
                if (kind=='texture_loss' and f['frame']>=2) or (kind=='cut' and f['frame']>=2):wrong+=1
        cases[kind]=dict(accepted=len(scores),mean_iou=float(np.mean(scores)) if scores else 0.,iou75=sum(x>=.75 for x in scores),refresh_required=missing,wrong=wrong,patch_tests=tests,**json.loads(t.stdout))
        if kind=='translation':assert len(scores)==8 and min(scores)>=.99
        if kind in ('cut','texture_loss'):assert wrong==0
    return cases

def adaptive(exe,root):
    cases={}
    for kind in ('constant','acceleration','turn','reversal'):
        rows=[];truth=[]
        for f in range(18):
            x=.08+.025*f;y=.30
            if kind=='acceleration':x=.08+.003*f+.002*f*f
            if kind=='turn':x=.10+.025*min(f,8);y=.18+.025*max(0,f-8)
            if kind=='reversal':x=.15+.025*(f if f<=8 else 16-f)
            a=obj(x,y,4,w=.08,h=.12);b=obj(.65-.006*f,.60,42,w=.10,h=.14)
            ds=[a,b];gt=[(1,a['bbox']),(2,b['bbox'])]
            if 8<=f<=10:ds=[b];gt=gt[1:]
            if f%2:ds.reverse()
            rows.append(dict(frame=f,detections=ds));truth.append(gt)
        cases[kind]={}
        for mode in (False,True):
            p=root/f'{kind}-{mode}.json';o=root/f'{kind}-{mode}-out.json'
            p.write_text(json.dumps(dict(source_sha256='a'*64,frames=rows,directional=True,multidirectional=True,adaptive_motion=mode)))
            v=call(exe,'multi-track',[p,o]);r=json.loads(o.read_text());cases[kind]['adaptive' if mode else 'linear']=dict(measure(r,truth),**json.loads(v.stdout))
    return cases
def run(exe):
    with tempfile.TemporaryDirectory() as d:
        return dict(scope='controlled synthetic image/motion tests; independent GT benchmark separate',surface=surface(exe,Path(d)),motion=adaptive(exe,Path(d)),historical_regression=synthetic(exe))
if __name__=='__main__':
    r=run(str(Path(sys.argv[1]).resolve()));Path(sys.argv[2]).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(dict(r,historical_regression='15 scenarios passed')))
