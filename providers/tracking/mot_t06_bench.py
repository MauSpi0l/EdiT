"""Independent MOT17 annotation evaluation. Fixed 240-frame training
sequence excerpts and public detections, NOT Nano output, no appearance.
TrackEval official MOT preprocessing is the oracle, Rust metrics compared
on the exact same preprocessed arrays. Research-only dataset, no media
or annotations redistributed. No thresholds fitted on annotations."""
import argparse,configparser,hashlib,json,math,subprocess,tempfile,time
from pathlib import Path
import numpy as np
import trackeval
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def read(path):return [[float(v) for v in l.strip().split(',')] for l in path.read_text().splitlines() if l.strip()]
def call(exe,cmd,args):
    return subprocess.run([exe,cmd,*map(str,args)],check=True,capture_output=True,text=True,timeout=120)
def prepare(path,w,h,count):
    rows=[dict(frame=i,detections=[]) for i in range(1,count+1)];dropped=clipped=outside=0
    for f,_,x,y,bw,bh,c,*_ in read(path):
        if int(f)!=f or not 1<=f<=count:continue
        if not all(math.isfinite(v) for v in [x,y,bw,bh,c]) or bw<=0 or bh<=0:raise ValueError('invalid detection')
        if c<.10:outside+=1;continue
        if c>1:raise ValueError('expected FRCNN probability range')
        a,b=max(0.,x),max(0.,y);d,e=min(w,x+bw),min(h,y+bh)
        if d<=a or e<=b:outside+=1;continue
        clipped+=int(a!=x or b!=y or d!=x+bw or e!=y+bh)
        rows[int(f)-1]['detections'].append(dict(bbox=[a/w,b/h,(d-a)/w,(e-b)/h],class_id=0,confidence=c))
    for r in rows:
        ds=r['detections'];ds.sort(key=lambda v:-v['confidence']);dropped+=max(0,len(ds)-32);r['detections']=ds[:32]
    return rows,dict(cap_dropped=dropped,clipped=clipped,below_threshold_or_outside=outside,provided=sum(len(r['detections']) for r in rows))
def export(report,w,h,path):
    with path.open('w') as f:
        for row in report['frames']:
            for p in row['observations']:
                if p['bbox'] is None:continue
                x,y,bw,bh=p['bbox']
                f.write(f"{row['frame']},{p['id']},{x*w:.12f},{y*h:.12f},{bw*w:.12f},{bh*h:.12f},{p['confidence']:.12f},-1,-1,-1\n")
def native_eval(exe,data,root,tag):
    rows=[]
    for i,(g,p,a,b) in enumerate(zip(data['gt_ids'],data['tracker_ids'],data['gt_dets'],data['tracker_dets']),1):
        rows.append(dict(frame=i,truth=[dict(id=int(k)+1,bbox=v.tolist()) for k,v in zip(g,a)],predicted=[dict(id=int(k)+1,bbox=v.tolist()) for k,v in zip(p,b)]))
    q=root/f'{tag}-metric-input.json';o=root/f'{tag}-metric-out.json';q.write_text(json.dumps(dict(frames=rows)))
    start=time.perf_counter();call(exe,'mot-metrics',[q,o]);ms=(time.perf_counter()-start)*1000
    r=json.loads(o.read_text());hota=trackeval.metrics.HOTA().eval_sequence(data);ids=trackeval.metrics.Identity({'THRESHOLD':.5,'PRINT_CONFIG':False}).eval_sequence(data)
    parity=all(np.allclose(r[k+'_by_alpha'],hota[v],rtol=0,atol=1e-9) for k,v in [('hota','HOTA'),('deta','DetA'),('assa','AssA')]) and abs(r['idf1']-ids['IDF1'])<1e-9 and all(r[k.lower()]==ids[k] for k in ['IDTP','IDFP','IDFN'])
    return dict(r,trackeval_parity=bool(parity),metric_process_ms=ms,oracle_hota=float(np.mean(hota['HOTA'])),oracle_idf1=float(ids['IDF1']))
def run(exe,root):
    result={}
    for name,default in [('MOT17-02-FRCNN',(1920,1080)),('MOT17-05-FRCNN',(640,480))]:
        seq=root/name;det=seq/'det'/'det.txt';gt=seq/'gt'/'gt.txt';count=240
        w,h=default;ini=seq/'seqinfo.ini'
        if ini.exists():
            cfg=configparser.ConfigParser();cfg.read(ini);s=cfg['Sequence'];w,h=int(s['imWidth']),int(s['imHeight']);count=min(count,int(s['seqLength']))
        rows,audit=prepare(det,w,h,count)
        with tempfile.TemporaryDirectory() as t:
            d=Path(t);results={};gtroot=d/'gt';predroot=d/'pred';gtdir=gtroot/name/'gt';gtdir.mkdir(parents=True)
            for mode in ('linear','adaptive'):
                q=d/(mode+'.json');o=d/(mode+'-out.json');q.write_text(json.dumps(dict(source_sha256=sha(det),frames=rows,directional=True,multidirectional=True,adaptive_motion=mode=='adaptive')))
                v=call(exe,'multi-track',[q,o]);p=predroot/mode/'data';p.mkdir(parents=True);export(json.loads(o.read_text()),w,h,p/(name+'.txt'));results[mode]=json.loads(v.stdout)
            # No annotation access until both trackers finish.
            with (gtdir/'gt.txt').open('w') as out:
                for l in gt.read_text().splitlines():
                    if l.strip() and 1<=int(float(l.split(',')[0]))<=count:out.write(l+'\n')
            ds=trackeval.datasets.MotChallenge2DBox(dict(GT_FOLDER=str(gtroot),TRACKERS_FOLDER=str(predroot),SKIP_SPLIT_FOL=True,SEQ_INFO={name:count},BENCHMARK='MOT17',SPLIT_TO_EVAL='train',TRACKERS_TO_EVAL=['linear','adaptive'],PRINT_CONFIG=False,DO_PREPROC=True))
            for mode in ('linear','adaptive'):
                data=ds.get_preprocessed_seq_data(ds.get_raw_seq_data(mode,name),'pedestrian')
                results[mode].update(native_eval(exe,data,d,mode))
                results[mode]['gt_observations']=int(data['num_gt_dets']);results[mode]['predicted_observations']=int(data['num_tracker_dets'])
            result[name]=dict(frames=count,width=w,height=h,det_sha256=sha(det),gt_sha256=sha(gt),input_audit=audit,profiles=results)
    return dict(scope='MOT17 public FRCNN detections; two fixed sequence excerpts; no image or Nano evaluation; TrackEval MOT preprocessing; not full challenge',sequences=result,metric_parity=all(v['trackeval_parity'] for r in result.values() for v in r['profiles'].values()))
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--exe',required=True);p.add_argument('--root',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    r=run(str(Path(a.exe).resolve()),a.root);a.output.write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r));assert r['metric_parity'],'native metric/oracle disagreement'
