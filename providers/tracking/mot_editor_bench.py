"""T13 fixed ablation on six independent MOT17 excerpts.
Public FRCNN boxes only, no Nano inference or appearance. First four
sequences are historical, next two are new to this development protocol.
Labels read only after all profiles finish; no threshold fitting.
"""
import argparse,configparser,json,time,tempfile,statistics
from pathlib import Path
import numpy as np
import trackeval
from scipy.optimize import linear_sum_assignment
from mot_t06_bench import prepare,sha,call,native_eval
from trackers import ByteTrackTracker
import supervision as sv
def external(rows,w,h):
    t=ByteTrackTracker(lost_track_buffer=12,frame_rate=30,track_activation_threshold=.50,high_conf_det_threshold=.50,minimum_consecutive_frames=2,minimum_iou_threshold=.10)
    frames=[];start=time.perf_counter()
    for row in rows:
        ds=row['detections'];xywh=np.array([d['bbox'] for d in ds],dtype=np.float32).reshape(-1,4)
        xyxy=xywh.copy();xyxy[:,2:]+=xyxy[:,:2];xyxy*=np.array([w,h,w,h],np.float32)
        inp=sv.Detections(xyxy=xyxy,confidence=np.array([d['confidence'] for d in ds],np.float32),class_id=np.zeros(len(ds),np.int32))
        out=t.update(inp);obs=[]
        for k,b in enumerate(out.xyxy):
            if out.tracker_id is None or out.tracker_id[k]<0:continue
            x,y,z,v=b/np.array([w,h,w,h]);obs.append(dict(id=int(out.tracker_id[k])+1,bbox=[float(x),float(y),float(z-x),float(v-y)],confidence=float(out.confidence[k])))
        frames.append(dict(frame=row['frame'],observations=obs))
    return dict(frames=frames), (time.perf_counter()-start)*1000
def export(p,w,h,path):
    with path.open('w') as f:
        for row in p['frames']:
            for o in row['observations']:
                x,y,bw,bh=o['bbox'];c=o.get('confidence')
                f.write(f"{row['frame']},{o['id']},{x*w:.12f},{y*h:.12f},{bw*w:.12f},{bh*h:.12f},{c if c is not None else 1.0},-1,-1,-1\n")
def capacity(data):
    n=0
    for sim in data['similarity_scores']:
        if sim.size:
            r,c=linear_sum_assignment(-(sim>=.5).astype(float));n+=int(np.count_nonzero(sim[r,c]>=.5))
    gt=int(data['num_gt_dets']);pred=int(data['num_tracker_dets'])
    return dict(tp_max_iou50=n,gt=gt,input=pred,recall_ceiling_iou50=n/max(gt,1),precision_if_all_iou50=n/max(pred,1))
def continuity(data):
    # Diagnostic association via one-to-one per-frame IoU>=.50;
    # not CLEAR MOT IDSW or official HOTA matching.
    state={};miss=0;hits=0;changes=0;resumed=0;longest=0
    for g,p,sim in zip(data['gt_ids'],data['tracker_ids'],data['similarity_scores']):
        pairs={}
        if sim.size:
            r,c=linear_sum_assignment(-np.where(sim>=.5,1.+sim/(max(sim.shape)+1),0.))
            pairs={int(g[i]):int(p[j]) for i,j in zip(r,c) if sim[i,j]>=.5}
        present=set(map(int,g))
        for k in list(state):
            if k not in present:state[k]=(state[k][0],0)
        for k in present:
            prev,gap=state.get(k,(None,0))
            if k not in pairs:
                miss+=1;gap+=1;longest=max(longest,gap);state[k]=(prev,gap)
            else:
                v=pairs[k];hits+=1;changes+=int(prev is not None and v!=prev);resumed+=int(prev is not None and gap>0);state[k]=(v,0)
    return dict(matched_iou50=hits,missed_iou50=miss,matched_id_changes=changes,resumed_after_miss=resumed,longest_visible_miss=longest)
def disagreement(primary,reference):
    """Annotation-free structural diagnostic, bounded examples; original indices."""
    left={};right={};mapping={};reverse={};left_frame={};right_frame={}
    for row in primary['frames']:
        for o in row['observations']:
            left[row['frame'],o['detection_index']]=o;left_frame.setdefault(row['frame'],[]).append(o)
    for row in reference['frames']:
        for o in row['observations']:
            right[row['frame'],o['detection_index']]=o;right_frame.setdefault(row['frame'],[]).append(o)
    shared=left.keys()&right.keys()
    for k in shared:
        a,b=left[k]['id'],right[k]['id']
        mapping.setdefault(a,set()).add(b);reverse.setdefault(b,set()).add(a)
    def describe(keys,src,other,links,back):
        out=[]
        for k in sorted(keys):
            o=src[k];ids=links.get(o['id'],set())
            alt=[v for v in other.get(k[0],[]) if v['id'] in ids]
            out.append(dict(frame=k[0],detection_index=k[1],id=o['id'],confidence=o['confidence'],bbox=o['bbox'],mapped_ids=sorted(ids),reciprocal=bool(len(ids)==1 and len(back.get(next(iter(ids)),set()))==1),occupied=[v['detection_index'] for v in alt]))
        return out
    a=describe(left.keys()-right.keys(),left,right_frame,mapping,reverse)
    b=describe(right.keys()-left.keys(),right,left_frame,reverse,mapping)
    return dict(shared=len(shared),primary_only=len(a),reference_only=len(b),primary_split=sum(len(x)>1 for x in mapping.values()),reference_split=sum(len(x)>1 for x in reverse.values()),primary_examples=a[:20],reference_examples=b[:20])
def selected_parity(exe,q,root,reference):
    modes={'serial':'partition_panel_unbuffered','parallel':'partition_parallel_unbuffered','buffered':'partition_parallel'}
    samples={k:[] for k in modes};wall={k:[] for k in modes};phases={k:[] for k in modes}
    for i in range(3):
        tags=list(modes);tags=tags[i:]+tags[:i]
        for tag in tags:
            out=root/f'selected-{tag}-{i}.json';t=time.perf_counter()
            p=call(exe,'multi-track-sandwich',[q,out,modes[tag]])
            wall[tag].append((time.perf_counter()-t)*1000)
            j=json.loads(out.read_text());assert list(j['profiles'])==['partition_panel']
            assert j['profiles']['partition_panel']['frames']==reference['frames'],'selected runtime changed certified R4 frames'
            timing=json.loads(p.stdout);samples[tag].append(timing['total_compute_ms'])
            phases[tag].append({k:timing[k] for k in ('read_ms','write_publish_ms','command_ms')})
    return dict(frame_parity=True,compute_ms_median=statistics.median(samples['serial']),compute_ms_samples=samples['serial'],process_wall_ms_median=statistics.median(wall['serial']),parallel_frame_parity=True,parallel_compute_ms_median=statistics.median(samples['parallel']),parallel_compute_ms_samples=samples['parallel'],parallel_process_wall_ms_median=statistics.median(wall['parallel']),buffered_frame_parity=True,buffered_compute_ms_median=statistics.median(samples['buffered']),buffered_process_wall_ms_median=statistics.median(wall['buffered']),phase_medians={tag:{k:statistics.median([p[k] for p in data]) for k in data[0]} for tag,data in phases.items()})
def depth_summary(exe,q,root):
    report={}
    for mode in ('history','t08'):
        out=root/f'depth-{mode}.json'
        p=call(exe,'multi-track-depth',[q,out,mode])
        rows=json.loads(out.read_text())['frames']
        aggregate={k:(max(row['depth'][k] for row in rows) if k.startswith('max_') else sum(row['depth'][k] for row in rows)) for k in rows[0]['depth']}
        aggregate.update({k:sum(row.get(k,0) for row in rows) for k in ('edges_evaluated','edges_pruned','certified_passes','dual_certified','dual_attempts','dual_rounds')})
        assert aggregate['feasible_edges']<=aggregate['edges_evaluated']
        assert aggregate['single_row_components']+aggregate['component_certificates']+aggregate['hungarian_components']==aggregate['components']
        report[mode]=dict(aggregate,association_ms=json.loads(p.stdout)['association_ms'])
    return report

def stress(exe):
    # 600 frames x 32 distinct observed boxes, deterministic stress, not MOT quality.
    rows=[]
    for i in range(600):
        ds=[dict(bbox=[.02+(k%8)*.12+(i%20)*.0001,.03+(k//8)*.23,.06,.12],class_id=0,confidence=.9) for k in range(32)]
        rows.append(dict(frame=i+1,detections=ds))
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp);q=d/'stress.json';o=d/'audit.json';q.write_text(json.dumps(dict(source_sha256='a'*64,frames=rows,directional=True,multidirectional=True)))
        timing=json.loads(call(exe,'multi-track-editor-audit',[q,o]).stdout)
        p=json.loads(o.read_text())['profiles']['partition_panel']
        assert len(p['frames'])==600 and sum(len(f['observations']) for f in p['frames'])==19200
        selected=selected_parity(exe,q,d,p)
        depth=depth_summary(exe,q,d)
        return dict(depth=depth,frames=600,observations=19200,full_audit_ms=timing['total_compute_ms'],selected=selected,scope='synthetic separated tracks; not annotated accuracy or worst-case crowd')

def run(exe,root):
    result={}
    for name,default,split in [('MOT17-02-FRCNN',(1920,1080),'historical'),('MOT17-05-FRCNN',(640,480),'historical'),('MOT17-09-FRCNN',(1920,1080),'historical'),('MOT17-10-FRCNN',(1920,1080),'historical'),('MOT17-04-FRCNN',(1920,1080),'historical'),('MOT17-13-FRCNN',(1920,1080),'historical')]:
        seq=root/name;det=seq/'det'/'det.txt';gt=seq/'gt'/'gt.txt';count=240;w,h=default
        if (seq/'seqinfo.ini').exists():
            cfg=configparser.ConfigParser();cfg.read(seq/'seqinfo.ini');s=cfg['Sequence'];w,h=int(s['imWidth']),int(s['imHeight']);count=min(count,int(s['seqLength']))
        rows,audit=prepare(det,w,h,count)
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp);q=d/'input.json';o=d/'report.json';q.write_text(json.dumps(dict(source_sha256=sha(det),frames=rows,directional=True,multidirectional=True,adaptive_motion=False)))
            timing=json.loads(call(exe,'multi-track-editor-audit',[q,o]).stdout);r=json.loads(o.read_text());profiles=r['profiles'];assert r['source_sha256']==sha(det)
            selected=selected_parity(exe,q,d,profiles['partition_panel'])
            depth=depth_summary(exe,q,d)
            # Verify identical online baseline and immutable detector indices.
            out=d/'online.json';call(exe,'multi-track',[q,out]);old=json.loads(out.read_text())
            for i,(a,b) in enumerate(zip(old['frames'],profiles['baseline']['frames'])):
                x=[(v['id'],v['bbox'],v['detection_index']) for v in a['observations'] if v['bbox'] is not None]
                y=[(v['id'],v['bbox'],v['detection_index']) for v in b['observations']]
                assert x==y
            max_serialization_delta=0.
            for mode in ('t08','local','dual_local','history','conflict','history_consensus','spatial_panel','witness_panel','partition_panel'):
                for i,row in enumerate(profiles[mode]['frames']):
                    for p in row['observations']:
                        j=p['detection_index']
                        if j is None:raise AssertionError('unmeasured output')
                        else:
                            delta=max(abs(x-y) for x,y in zip(p['bbox'],rows[i]['detections'][j]['bbox']))
                            max_serialization_delta=max(max_serialization_delta,delta)
                            assert delta<=1e-14,(name,mode,i,j,delta)
            structural=disagreement(profiles['witness_panel'],profiles['t08'])
            # External baseline uses same supplied measurements; no annotations.
            bt,bt_ms=external(rows,w,h);profiles['bytetrack']=bt
            raw=dict(frames=[dict(frame=v['frame'],observations=[dict(id=j+1,bbox=x['bbox'],confidence=x['confidence']) for j,x in enumerate(v['detections'])]) for v in rows])
            profiles['raw_capacity']=raw
            gtroot=d/'gt';predroot=d/'pred';gtdir=gtroot/name/'gt';gtdir.mkdir(parents=True)
            for mode,p in profiles.items():
                path=predroot/mode/'data';path.mkdir(parents=True);export(p,w,h,path/(name+'.txt'))
            with (gtdir/'gt.txt').open('w') as out:
                for l in gt.read_text().splitlines():
                    if l.strip() and 1<=int(float(l.split(',')[0]))<=count:out.write(l+'\n')
            ds=trackeval.datasets.MotChallenge2DBox(dict(GT_FOLDER=str(gtroot),TRACKERS_FOLDER=str(predroot),SKIP_SPLIT_FOL=True,SEQ_INFO={name:count},BENCHMARK='MOT17',SPLIT_TO_EVAL='train',TRACKERS_TO_EVAL=list(profiles),PRINT_CONFIG=False,DO_PREPROC=True))
            metrics={}
            for mode,p in profiles.items():
                data=ds.get_preprocessed_seq_data(ds.get_raw_seq_data(mode,name),'pedestrian')
                if mode=='raw_capacity':cap=capacity(data);continue
                a=native_eval(exe,data,d,mode);a['gt_observations']=int(data['num_gt_dets']);a['predicted_observations']=int(data['num_tracker_dets'])
                a['audit']=p.get('audit',{});a['compute_ms']=bt_ms if mode=='bytetrack' else p['audit']['ms'];a['continuity']=continuity(data);assert all(a['temporal'][k]==a['continuity'][k] for k in ('matched_iou50','missed_iou50'))
                metrics[mode]=a
            result[name]=dict(split=split,frames=count,det_sha256=sha(det),gt_sha256=sha(gt),input_audit=audit,max_serialization_delta=max_serialization_delta,capacity=cap,structural_disagreement=structural,selected_r5=selected,association_depth=depth,profiles=metrics,shared_baseline_ms=r['baseline_ms'],total_ablation_ms=timing['total_compute_ms'])
    parity=all(v['trackeval_parity'] for r in result.values() for v in r['profiles'].values())
    # Report comparison against baseline; do not select per-sequence winners.
    gates={mode:all(r['profiles'][mode]['hota']>=r['profiles']['baseline']['hota']-1e-9 and r['profiles'][mode]['idf1']>=r['profiles']['baseline']['idf1']-1e-9 for r in result.values()) for mode in ('t08','local','dual_local','history','conflict','history_consensus','spatial_panel','witness_panel','partition_panel')}
    floors={'MOT17-02-FRCNN':(.4574697271855771,.5016393442622951),'MOT17-05-FRCNN':(.4276448854790137,.5230110595790225),'MOT17-04-FRCNN':(.6128988293070696,.6758760534820354),'MOT17-10-FRCNN':(.4565136277886441,.524929685502429),'MOT17-13-FRCNN':(.4521627472562474,.506082235850005),'MOT17-09-FRCNN':(.5140970063646209,.610453364135143)}
    qualification={}
    spatial_qualification={}
    witness_qualification={}
    partition_qualification={}
    for name,(h,i) in floors.items():
        p=result[name]['profiles']['history_consensus'];strict=name=='MOT17-09-FRCNN'
        qualification[name]=dict(hota=p['hota'],idf1=p['idf1'],pass_=(p['hota']>=h-1e-9 and p['idf1']>=i-1e-9 and (not strict or (p['hota']>.5074 and p['idf1']>.6017))))
        c=result[name]['profiles']['spatial_panel']
        spatial_qualification[name]=dict(hota=c['hota'],idf1=c['idf1'],pass_=(c['hota']>=h-1e-9 and c['idf1']>=i-1e-9 and (not strict or (c['hota']>.5074 and c['idf1']>.6017))))
        z=result[name]['profiles']['witness_panel']
        witness_qualification[name]=dict(hota=z['hota'],idf1=z['idf1'],pass_=(z['hota']>=h-1e-9 and z['idf1']>=i-1e-9 and (not strict or (z['hota']>.5074 and z['idf1']>.6017))))
        z=result[name]['profiles']['partition_panel']
        partition_qualification[name]=dict(hota=z['hota'],idf1=z['idf1'],pass_=(z['hota']>=h-1e-9 and z['idf1']>=i-1e-9 and (not strict or (z['hota']>.5074 and z['idf1']>.6017))))
    # Frozen R4 measured scores, stricter than historical floors for exact optimizations.
    frozen={'MOT17-02-FRCNN':(.45790806424999697,.5047546179910373),'MOT17-04-FRCNN':(.6128988293070696,.6758760534820354),'MOT17-05-FRCNN':(.4276448854790137,.5230110595790225),'MOT17-09-FRCNN':(.5140970063646209,.610453364135143),'MOT17-10-FRCNN':(.4664822506765219,.5292758089368259),'MOT17-13-FRCNN':(.45606193069539924,.5137633316404266)}
    frozen_parity=all(abs(result[k]['profiles']['partition_panel']['hota']-v[0])<1e-12 and abs(result[k]['profiles']['partition_panel']['idf1']-v[1])<1e-12 for k,v in frozen.items())
    return dict(frozen_r4_metric_parity=frozen_parity,stress_r5=stress(exe),partition_qualification=partition_qualification,partition_global_pass=parity and all(x['pass_'] for x in partition_qualification.values()),witness_qualification=witness_qualification,witness_global_pass=parity and all(x['pass_'] for x in witness_qualification.values()),qualification=qualification,global_pass=parity and all(x['pass_'] for x in qualification.values()),spatial_qualification=spatial_qualification,spatial_global_pass=parity and all(x['pass_'] for x in spatial_qualification.values()),scope='six 240-frame MOT17 training excerpts, same public FRCNN detections; offline profiles vs online baseline; independent annotation preprocessing TrackEval; not full challenge or Nano pipeline',sequences=result,metric_parity=parity,nonregression=gates)
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--exe',required=True);p.add_argument('--root',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    r=run(str(Path(a.exe).resolve()),a.root);a.output.write_text(json.dumps(r,indent=2,allow_nan=False))
    print(json.dumps(dict(r,sequences={k:dict(v,profiles={n:{x:y for x,y in p.items() if x not in ('alpha','hota_by_alpha','deta_by_alpha','assa_by_alpha','temporal')} for n,p in v['profiles'].items()}) for k,v in r['sequences'].items()})))
    assert r['metric_parity']
    assert r['frozen_r4_metric_parity'], 'R8 exact optimization changed certified R4 metrics'
    assert r['partition_global_pass'], 'R4 partition association qualification not met; do not promote PR015 B'
