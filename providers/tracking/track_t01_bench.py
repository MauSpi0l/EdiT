"""T01 controlled synthetic MOT scenarios; oracle detections, not real-video accuracy.
Paired identical inputs, geometry-only vs full association. ID switches defined
on consecutive matched observations (including gaps); identity score is local
benchmark proxy, not official TrackEval IDF1/HOTA."""
import itertools,json,subprocess,sys,tempfile,time
from pathlib import Path
from spatial_bootstrap import spatial_path
spatial_path()
from small_regions import iou

def obj(x,y,k,c=.90,w=.12,h=.20):
    a=[0.]*64;a[k]=1.
    return dict(bbox=[x,y,w,h],class_id=0,confidence=c,appearance=a)

def corpus():
    out={}
    for name in ('crossing','occlusion','weak','pan','scale','ambiguous'):
        rows=[];truth=[]
        for f in range(30):
            x=.10+.022*f;y=.30
            a=obj(x,y,4);b=obj(.78-.022*f,y if name in ('crossing','ambiguous') else .57,4 if name=='ambiguous' else 42)
            if name=='scale':a=obj(x,y,4,w=.12+.002*f,h=.20+.002*f)
            if name=='weak' and 6<=f<=16:a['confidence']=.20
            ds=[a,b];visible=[(1,a['bbox']),(2,b['bbox'])]
            if name=='occlusion' and 10<=f<=15:ds=[b];visible=visible[1:]
            if name=='weak':ds.append(obj(.02,.02,63,.17,w=.06,h=.06))
            shift=None
            if name=='pan':
                dx=.04 if 8<=f<=10 else 0.;acc=.04*min(3,max(0,f-7))
                # Camera moves the scene, not the underlying object velocity.
                ds=[dict(d,bbox=[d['bbox'][0]+acc,*d['bbox'][1:]]) for d in ds]
                visible=[(i,d['bbox']) for i,d in zip((1,2),ds)];shift=[dx,0.]
            if f%2:ds.reverse()
            rows.append(dict(frame=f,detections=ds,camera_shift=shift));truth.append(visible)
        out[name]=(rows,truth)
    return out

def best_pairs(truth,pred):
    best=(-1,-1.,[])
    # At most 2 GT and 32 predictions in this synthetic set.
    for n in range(min(len(truth),len(pred))+1):
        for a in itertools.combinations(range(len(truth)),n):
            for b in itertools.permutations(range(len(pred)),n):
                pairs=list(zip(a,b));scores=[iou(truth[i][1],pred[j]['bbox']) for i,j in pairs]
                if all(s>=.5 for s in scores) and (n,sum(scores))>best[:2]:best=(n,sum(scores),pairs)
    return best[2]
def measure(report,truth):
    tp=fp=fn=switches=0;previous={};pairs={};gt_total=pred_total=0
    for row,gt in zip(report['frames'],truth):
        pred=[q for q in row['observations'] if q['bbox'] is not None]
        indices=[q['detection_index'] for q in pred]
        assert len(indices)==len(set(indices))
        assert all(q['detection_index'] is None and not q['appearance_updated'] for q in row['observations'] if q['bbox'] is None)
        match=best_pairs(gt,pred);tp+=len(match);fp+=len(pred)-len(match);fn+=len(gt)-len(match);gt_total+=len(gt);pred_total+=len(pred)
        for i,j in match:
            a,b=gt[i][0],pred[j]['id'];switches+=int(a in previous and previous[a]!=b);previous[a]=b;pairs[a,b]=pairs.get((a,b),0)+1
    ids=sorted(set(b for a,b in pairs));ids+= [-1,-2]
    correct=max((pairs.get((1,i),0)+pairs.get((2,j),0) for i,j in itertools.permutations(ids,2)),default=0)
    return dict(tp=tp,fp=fp,fn=fn,id_switches=switches,identity_f1_proxy=2*correct/max(1,gt_total+pred_total),recall=tp/max(1,gt_total),precision=tp/max(1,pred_total),weak_matches=sum(x['weak_matches'] for x in report['frames']),ambiguous=sum(x['ambiguous'] for x in report['frames']),edges=sum(x['edges_evaluated'] for x in report['frames']),pruned=sum(x['edges_pruned'] for x in report['frames']))
def run(exe):
    result={}
    with tempfile.TemporaryDirectory() as td:
        p=Path(td)
        for name,(rows,truth) in corpus().items():
            result[name]={}
            for mode in ('geometry','full'):
                q=p/(name+mode+'.json');o=p/(name+mode+'-out.json');q.write_text(json.dumps(dict(source_sha256='a'*64,frames=rows,geometry_only=mode=='geometry')))
                v=subprocess.run([exe,'multi-track',str(q),str(o)],check=True,capture_output=True,text=True,timeout=30)
                r=json.loads(o.read_text());assert not r['applied']
                result[name][mode]=dict(measure(r,truth),**json.loads(v.stdout))
        assert result['weak']['full']['weak_matches']>0
        assert result['weak']['full']['tp']>result['weak']['geometry']['tp']
        assert result['crossing']['full']['id_switches']==0
        assert result['occlusion']['full']['id_switches']==0
    return dict(scope='six deterministic 30-frame detection streams; identical oracle boxes/confidence, synthetic appearance; no official HOTA/IDF1 or detector accuracy claim',cases=result)
if __name__=='__main__':
    r=run(sys.argv[1]);Path(sys.argv[2]).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
