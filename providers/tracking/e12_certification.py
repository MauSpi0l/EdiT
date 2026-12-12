"""E12.3 evaluation harness only. All association, camera, masks and native metrics are Rust.
MOT17 research-only; no media/GT redistributed. Fixed frames and thresholds; no fitting.
"""
import argparse,configparser,hashlib,json,math,tempfile,time,statistics
from pathlib import Path
import numpy as np
from PIL import Image
import trackeval
from mot_t06_bench import prepare,sha,call,native_eval,export

HISTORICAL=['02','04','05','09','10','13']
HOLDOUT=['11']
COUNT=120

def digest(b):return hashlib.sha256(b).hexdigest()
def hist(rgb,b):
    h,w=rgb.shape[:2];x,y,bw,bh=b
    crop=rgb[max(0,int(y*h)):min(h,math.ceil((y+bh)*h)),max(0,int(x*w)):min(w,math.ceil((x+bw)*w))]
    if crop.size==0:return None
    c=crop.astype(np.int32)//64
    a=np.bincount((16*c[:,:,0]+4*c[:,:,1]+c[:,:,2]).ravel(),minlength=64).astype(float)
    return (a/a.sum()).tolist()
def measured(native,ids=None):
    result=[]
    for r in native['frames']:
        obs=[]
        for x in r['observations']:
            if x['bbox'] is None or x['detection_index'] is None:continue
            o=dict(x);o['id']=ids.get(o['id'],o['id']) if ids else o['id'];obs.append(o)
        assert len({o['id'] for o in obs})==len(obs)
        result.append(dict(frame=r['frame'],observations=obs))
    return dict(frames=result)
def iou(a,b):
    area=max(0,min(a[0]+a[2],b[0]+b[2])-max(a[0],b[0]))*max(0,min(a[1]+a[3],b[1]+b[3])-max(a[1],b[1]))
    return area/max(1e-12,a[2]*a[3]+b[2]*b[3]-area)
def endpoint(raw,gt,frame,id,w,h):
    o=[x for x in raw['frames'][frame-1]['observations'] if x['id']==id]
    if len(o)!=1:return None
    scores=sorted([(iou(o[0]['bbox'],b),k) for k,b in gt.get(frame,[])],reverse=True)
    return scores[0][1] if scores and scores[0][0]>=.5 and (len(scores)==1 or scores[0][0]-scores[1][0]>=.1) else None
def timed(exe,cmd,args):
    start=time.perf_counter();call(exe,cmd,args);return (time.perf_counter()-start)*1000

def run_sequence(exe,root,number):
    name=f'MOT17-{number}-FRCNN';seq=root/name;det=seq/'det'/'det.txt';gt=seq/'gt'/'gt.txt'
    # Dataset downloader may put shared images under a different detector variant.
    img=next((p for p in [seq/'img1',root/f'MOT17-{number}-DPM'/'img1',root/f'MOT17-{number}-SDP'/'img1',root/f'MOT17-{number}'/'img1'] if (p/'000001.jpg').exists()),None)
    if img is None:raise RuntimeError('missing real images: '+name)
    with Image.open(img/'000001.jpg') as im:w,h=im.size
    rows,audit=prepare(det,w,h,COUNT);rw=192 if w>=h else max(16,round(192*w/h));rh=192 if h>=w else max(16,round(192*h/w))
    frames=[];raster=[];image_hashes=[]
    for row in rows:
        p=img/f"{row['frame']:06d}.jpg";image_hashes.append(sha(p))
        with Image.open(p) as im:rgb=np.asarray(im.convert('RGB').resize((rw,rh),Image.Resampling.BILINEAR))
        for d in row['detections']:d['appearance']=hist(rgb,d['bbox'])
        raw=rgb.tobytes();frames.append(raw);raster.append(digest(raw))
    tracking=dict(source_sha256=digest((''.join(image_hashes)).encode()),frames=rows,directional=True,multidirectional=True,adaptive_motion=False)
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp);q=d/'spatial.json';packed=d/'rgb';o=d/'spatial-out.json';q.write_text(json.dumps(dict(tracking=tracking,width=rw,height=rh,raster_sha256=raster)));packed.write_bytes(b''.join(frames))
        timings=[timed(exe,'tracking',['spatial',q,packed,o])]
        rep=json.loads(o.read_text());assert not rep['applied']
        for n in range(2):timings.append(timed(exe,'tracking',['spatial',q,packed,d/f'repeat-{n}.json']))
        print(name, {key: rep['identity'][key] for key in ('anchored_tracklets','compared_pairs','viable_pairs','budget_exhausted','rejected')}, flush=True)
        raw=measured(rep['identity']['native']);ids={v['raw_id']:v['stable_id'] for v in rep['identity']['identities']};candidate=measured(rep['identity']['native'],ids)
        assert all([(x['bbox'],x['detection_index']) for x in a['observations']]==[(x['bbox'],x['detection_index']) for x in b['observations']] for a,b in zip(raw['frames'],candidate['frames']))
        # Freeze all engine output before reading labels. T08 on same detections and appearance, original camera-free input.
        base=d/'base.json';base.write_text(json.dumps(tracking));out=d/'t08.json'
        t08_ms=timed(exe,'multi-track-sandwich',[base,out,'t08'])
        t08=dict(frames=json.loads(out.read_text())['profiles']['t08']['frames'])
        profiles=dict(t08=t08,raw=raw,e12=candidate)
        gtroot=d/'gt';predroot=d/'pred';gtdir=gtroot/name/'gt';gtdir.mkdir(parents=True);truth={}
        with (gtdir/'gt.txt').open('w') as f:
            for l in gt.read_text().splitlines():
                if not l.strip():continue
                v=list(map(float,l.split(',')));n=int(v[0])
                if not 1<=n<=COUNT:continue
                f.write(l+'\n')
                if v[6]==1 and v[7]==1:truth.setdefault(n,[]).append((int(v[1]),[v[2]/w,v[3]/h,v[4]/w,v[5]/h]))
        for mode,p in profiles.items():
            folder=predroot/mode/'data';folder.mkdir(parents=True);export(p,w,h,folder/(name+'.txt'))
        ds=trackeval.datasets.MotChallenge2DBox(dict(GT_FOLDER=str(gtroot),TRACKERS_FOLDER=str(predroot),SKIP_SPLIT_FOL=True,SEQ_INFO={name:COUNT},BENCHMARK='MOT17',SPLIT_TO_EVAL='train',TRACKERS_TO_EVAL=list(profiles),PRINT_CONFIG=False,DO_PREPROC=True))
        metrics={}
        for mode in profiles:
            data=ds.get_preprocessed_seq_data(ds.get_raw_seq_data(mode,name),'pedestrian')
            m=native_eval(exe,data,d,mode)
            clear=trackeval.metrics.CLEAR({'THRESHOLD':.5,'PRINT_CONFIG':False}).eval_sequence(data)
            metrics[mode]={k:m[k] for k in ['hota','idf1','assa','deta','trackeval_parity']};metrics[mode]['idsw']=int(clear['IDSW'])
        links=[]
        for l in rep['identity']['links']:
            a=endpoint(raw,truth,l['last_frame'],l['from_raw'],w,h);b=endpoint(raw,truth,l['first_frame'],l['to_raw'],w,h)
            links.append(dict(link=l,truth_from=a,truth_to=b,correct=a is not None and a==b))
        return dict(sequence=name,split='holdout' if number in HOLDOUT else 'historical',frames=COUNT,det_sha256=sha(det),gt_sha256=sha(gt),raster_sha256=raster,input_audit=audit,metrics=metrics,links=links,spatial_process_ms=timings,spatial_process_max_ms=max(timings),t08_process_ms=t08_ms,camera_states={k:sum(v['state']==k for v in rep['camera']) for k in sorted({v['state'] for v in rep['camera']})})

def run(exe,root):
    seq=[run_sequence(exe,root,n) for n in HISTORICAL+HOLDOUT]
    held=[s for s in seq if s['split']=='holdout'];links=[l for s in held for l in s['links']]
    correct=sum(l['correct'] for l in links);baseline=sum(s['metrics']['t08']['idsw'] for s in held);candidate=sum(s['metrics']['e12']['idsw'] for s in held)
    parity=all(m['trackeval_parity'] for s in seq for m in s['metrics'].values())
    nonreg=all(s['metrics']['e12'][k]>=s['metrics']['t08'][k]-1e-9 for s in seq for k in ['hota','idf1','assa'])
    checks=dict(parity=parity,nonregression_all_sequences=nonreg,holdout_positive_recovery=bool(links) and correct>0,holdout_recovery_precision=bool(links) and correct/len(links)>=.95,holdout_idsw_reduction=baseline>0 and candidate<=.8*baseline,holdout_hota_gain=all(s['metrics']['e12']['hota']>s['metrics']['t08']['hota'] for s in held))
    return dict(scope='MOT17 public FRCNN frozen detections plus measured RGB histograms; fixed 120-frame excerpts, one held-out sequence relative to documented T13 protocol; research-only; no model training. Three process timings (not frame P99 or physical Windows).',sequences=seq,holdout_links=len(links),holdout_correct=correct,holdout_precision=correct/len(links) if links else None,holdout_idsw=[baseline,candidate],checks=checks,passed=all(checks.values()))

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--exe',required=True);p.add_argument('--root',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    r=run(str(Path(a.exe).resolve()),a.root);a.output.write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps({k:v for k,v in r.items() if k!='sequences'}));assert r['passed'],'E12 comparative qualification blocked'
