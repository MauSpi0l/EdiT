"""T03 paired detector backends and temporal cascade. Detector agreement is
not ground truth. Real-video workload plus directional synthetic regression."""
import argparse,json,hashlib,subprocess,tempfile,time
from pathlib import Path
import numpy as np
import cv2 as cv
from track_video_t01 import load_shared,Detector
from ort_detector import OrtDetector
from temporal_sandwich_t03 import schedule
from track_t02_bench import scenarios,original
from track_t01_bench import measure,obj
from small_regions import iou

def native(exe,rows,identity,mode):
    with tempfile.TemporaryDirectory() as d:
        p=Path(d);q=p/'in.json';o=p/'out.json';q.write_text(json.dumps(dict(source_sha256=identity,frames=rows,directional=mode!='t01',multidirectional=mode=='t03'),allow_nan=False))
        v=subprocess.run([exe,'multi-track',str(q),str(o)],check=True,capture_output=True,text=True,timeout=120)
        return json.loads(o.read_text()),json.loads(v.stdout)
def diagonal():
    for sx,sy in ((0,0),(0,1),(1,0),(1,1)):
        rows=[];truth=[];ext=[]
        for f in range(30):
            x=.18+.006*f;y=.24+.002*f;w=.16;h=.22
            a=obj(x,y,4,w=w,h=h);p=a['bbox'][:];ds=[a];gt=[(1,p)]
            if 7<=f<=18:
                a['bbox']=[x+sx*w/2,y+sy*h/2,w/2,h/2]
                b=obj(x+(1-sx)*w/2,y,42,w=w/2,h=h)
                c=obj(x+sx*w/2,y+(1-sy)*h/2,15,w=w/2,h=h/2)
                ds.extend([b,c]);gt=[(i+1,d['bbox']) for i,d in enumerate(ds)]
            if f%2:ds.reverse()
            rows.append(dict(frame=f,detections=ds));truth.append(gt);ext.append(p if 7<=f<=18 else None)
        yield f'diagonal_{sx}_{sy}',rows,truth,ext

def greedy_pairs(a,b,threshold=.5):
    edges=sorted([(iou(x['bbox'],y['bbox']),i,j) for i,x in enumerate(a) for j,y in enumerate(b) if x.get('class_id')==y.get('class_id')],reverse=True)
    used=set();other=set();out=[]
    for v,i,j in edges:
        if v<threshold:break
        if i not in used and j not in other:used.add(i);other.add(j);out.append((v,i,j))
    return out
def synthetic(exe):
    out={}
    # All original and cardinal scenarios have at most two objects and use
    # original proxy. Diagonal scenarios use explicit target id and extent.
    for name,rows,truth,extent in [(n,r,t,[None]*len(r)) for n,(r,t) in original().items()]+list(scenarios())+list(diagonal()):
        out[name]={}
        for mode in ('t02','t03'):
            r,t=native(exe,rows,'a'*64,mode);hits=wrong=target=0;partial=0;last=None;sw=0
            for row,gt,p in zip(r['frames'],truth,extent):
                obs=[q for q in row['observations'] if q['bbox'] is not None]
                assert len({q['detection_index'] for q in obs})==len(obs)
                a=sorted([(iou(gt[0][1],q['bbox']),q['id']) for q in obs],reverse=True)
                if a and a[0][0]>=.5:
                    target+=1;sw+=int(last is not None and last!=a[0][1]);last=a[0][1]
                for q in obs:
                    if q.get('extent_estimate') is not None:
                        partial+=1;assert not q['appearance_updated']
                        if p is not None and q['id']==1 and iou(q['extent_estimate'],p)>=.75:hits+=1
                        else:wrong+=1
            z=dict(target_matches=target,target_switches=sw,extent_hits=hits,wrong_extent=wrong,partial=partial,association_ms=t['association_ms'])
            if not name.startswith('diagonal'):z.update(measure(r,truth))
            out[name][mode]=z
        a,b=out[name]['t02'],out[name]['t03']
        if name.startswith('diagonal'):assert b['extent_hits']==12 and b['wrong_extent']==0 and b['target_switches']==0,name
        else:assert all(a[k]==b[k] for k in ('tp','fp','fn','id_switches','identity_f1_proxy')),name
    return out

def load(exe,source,count):
    if not 1<=count<=600:raise ValueError('frame budget')
    planes=[];identity=None;ms=0.
    for off in range(0,count,32):
        r,p,t=load_shared(Path(exe),Path(source),list(range(off,min(count,off+32))),True)
        if identity is not None and r['source_sha256']!=identity:raise ValueError('source changed')
        identity=r['source_sha256'];planes.extend(p);ms+=t
    return planes,identity,ms
def agreement(ref,test,threshold=.50):
    total=emitted=matched=0;overlaps=[]
    for a,b in zip(ref,test):
        assert a['frame']==b['frame']
        # High confidence reference only; weak observations reported separately.
        x=[q for q in a['detections'] if q['confidence']>=threshold];y=[q for q in b['detections'] if q['confidence']>=threshold]
        m=greedy_pairs(x,y);total+=len(x);emitted+=len(y);matched+=len(m);overlaps.extend(v for v,_,_ in m)
    return dict(reference=total,emitted=emitted,matched=matched,reference_recall=matched/max(1,total),reference_precision=matched/max(1,emitted),mean_iou=float(np.mean(overlaps)) if overlaps else 0.)
def run(exe,source,model,digest,count):
    planes,identity,input_ms=load(exe,source,count);backends={};results={}
    detectors={'opencv_1':Detector(model,digest,'nano')}
    for n in (1,2,4):detectors[f'ort_{n}']=OrtDetector(model,digest,threads=n)
    # Paired identical inputs. Warm all sessions on same first image.
    for d in detectors.values():d.detect(planes[0][1],threshold=.10)
    for name,d in detectors.items():
        cv.setNumThreads(1)
        rows,stats=schedule(planes,d,0,0);backends[name]=(rows,stats)
    for n in (2,4):
        cv.setNumThreads(n);rows,stats=schedule(planes,detectors['opencv_1'],0,0);backends[f'opencv_{n}']=(rows,stats);detectors[f'opencv_{n}']=detectors['opencv_1']
    cv.setNumThreads(1)
    base=backends['opencv_1'][0]
    for name,(rows,stats) in backends.items():
        z=agreement(base,rows);weak=agreement(base,rows,.10);results[name]=dict(z,all_candidate_agreement=weak,**{k:v for k,v in stats.items() if k!='audit'})
    # Choose fastest only if high-confidence detector parity is exact in count
    # and matched boxes, with mean IoU >= .999. No semantic GT claim.
    eligible=[k for k,v in results.items() if v['reference_recall']==v['reference_precision']==1. and v['mean_iou']>=.999 and v['all_candidate_agreement']['reference_recall']==v['all_candidate_agreement']['reference_precision']==1. and v['all_candidate_agreement']['mean_iou']>=.999]
    winner=min(eligible,key=lambda k:results[k]['detector_ms']) if eligible else 'opencv_1'
    schedules={}
    cv.setNumThreads(int(winner.rsplit('_',1)[1]) if winner.startswith('opencv') else 1)
    for n in (0,1,2,4):
        rows,stats=schedule(planes,detectors[winner],0,n)
        r,t=native(exe,rows,identity,'t03')
        for f in r['frames']:
            if rows[f['frame']]['flow_supported']:
                assert all(q['bbox'] is None and q['detection_index'] is None and not q['appearance_updated'] for q in f['observations'])
        schedules[str(n)]=dict(agreement(base,rows),**stats,native=t,flow_matches=sum(q['flow_matches'] for q in r['frames']),observations=sum(v['bbox'] is not None for f in r['frames'] for v in f['observations']))
    return dict(scope='same verified video rasters; detector agreement not annotated accuracy; timings include backend preprocessing/postprocessing; no physical real-time claim',input_ms=input_ms,source_sha256=identity,backends=results,winner=winner,schedules=schedules,synthetic=synthetic(exe))
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for k in ('exe','source','model','sha','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--count',type=int,default=60);a=p.parse_args()
    r=run(str(Path(a.exe).resolve()),a.source,a.model,a.sha,a.count)
    Path(a.output).write_text(json.dumps(r,indent=2,allow_nan=False))
    print(json.dumps(dict(r, schedules={k:{x:y for x,y in v.items() if x!='audit'} for k,v in r['schedules'].items()})))
