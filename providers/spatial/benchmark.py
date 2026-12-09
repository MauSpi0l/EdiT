"""Ten manually marked external sample images, ten deterministic perturbations each.
These are dependent derived frames, not 100 independently filmed scenes."""
import argparse, hashlib, json, time, statistics, math, subprocess
from pathlib import Path
import cv2 as cv
import numpy as np
from features import classify, projective, flow, gray, evaluate_pair
from regions import primary
ANNOTATIONS={
 'astronaut.png':[.12,.03,.58,.96], 'coffee.png':[.12,.02,.69,.97],
 'rocket.jpg':[.45,.29,.13,.67], 'chelsea.png':[.07,.02,.78,.96],
 'camera.png':[.01,.12,.70,.87], 'coins.png':[.07,.07,.87,.90],
 'horse.png':[.03,.04,.94,.92], 'clock_motion.png':[.34,.30,.36,.43],
 'motorcycle_left.png':[.06,.25,.88,.71], 'moon.png':[.14,.09,.16,.16]}
W,H=192,144
def iou(a,b):
    x=max(0,min(a[0]+a[2],b[0]+b[2])-max(a[0],b[0])); y=max(0,min(a[1]+a[3],b[1]+b[3])-max(a[1],b[1]));i=x*y
    return i/max(a[2]*a[3]+b[2]*b[3]-i,1e-9)
def bbox(p):
    lo=p.min(axis=0)/[W,H]; hi=p.max(axis=0)/[W,H];lo=lo.clip(0,1);hi=hi.clip(0,1)
    return [*lo.tolist(),*(hi-lo).tolist()]
def run(root,media=None):
    rows=[];recovery=[];neg=[];manifest=[]
    for name,box in ANNOTATIONS.items():
        path=root/name; image=cv.imread(str(path));assert image is not None,name
        a=cv.cvtColor(cv.resize(image,(W,H),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB)
        x,y,w,h=box; poly=np.float32([[x*W,y*H],[(x+w)*W,y*H],[(x+w)*W,(y+h)*H],[x*W,(y+h)*H]])
        sequence=[];targets=[]
        for i in range(10):
            angle=[0,0,8,-12,20,-20,0,5,0,12][i];scale=[1,.85,.83,.8,.72,.72,.9,.8,.86,.76][i]
            mat=np.vstack([cv.getRotationMatrix2D((W/2,H/2),angle,scale),[0,0,1]]);mat[0,2]+=[0,5,0,0,0,0,-5,0,5,0][i]
            if i in (7,9):mat[2,:2]=[.0003,-.0002]
            b=cv.warpPerspective(a,mat,(W,H),borderMode=cv.BORDER_CONSTANT,borderValue=(30,30,30))
            if i==8:b=cv.convertScaleAbs(b,alpha=.85,beta=20)
            truth=cv.perspectiveTransform(poly[:,None,:],mat)[:,0]; target=bbox(truth)
            sequence.append(b.tobytes());targets.append(target)
            t=time.perf_counter(); r=classify(b); ms=(time.perf_counter()-t)*1000
            pred=[v['bbox'] for v in r['regions']];best=max([iou(target,z) for z in pred],default=0)
            start=time.perf_counter(); ranked=primary(b); rank_ms=(time.perf_counter()-start)*1000
            top=ranked['region']; old_top=iou(target,pred[0]) if pred else 0
            rows.append(dict(source=name,sha256=hashlib.sha256(path.read_bytes()).hexdigest(),variant=i,truth=target,predictions=len(pred),best_iou=best,ms=ms,old_top_iou=old_top,top_iou=iou(target,top['bbox']) if top else 0,ranked_best_iou=max([iou(target,p['bbox']) for p in ranked['proposals']],default=0),rank_emitted=bool(top),rank_ms=rank_ms))
            if i:
                t=time.perf_counter();q=projective(gray(a),gray(b),poly);elapsed=(time.perf_counter()-t)*1000
                err=float(np.max(np.linalg.norm(np.array(q['polygon_px'])-truth,axis=1))) if q['polygon_px'] is not None else None
                recovery.append(dict(source=name,variant=i,state=q['state'],reason=q.get('reason'),max_corner_error_px=err,ms=elapsed))
        q=projective(gray(a),np.full((H,W),40,np.uint8),poly);neg.append(q['state']=='unresolved')
        if media is not None:
            file=media/(Path(name).stem+'.mp4')
            subprocess.run(['ffmpeg','-v','error','-f','rawvideo','-pixel_format','rgb24','-video_size',f'{W}x{H}','-framerate','30','-i','pipe:0','-c:v','libx264','-crf','8','-threads','1','-pix_fmt','yuv420p','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709',str(file)],input=b''.join(sequence),check=True,timeout=60)
            digest=hashlib.sha256(file.read_bytes()).hexdigest()
            manifest.extend(dict(id=f'{name}-{i}',source=file.name,sha256=digest,frame=i,regions=[target],split='test') for i,target in enumerate(targets))
    if media is not None:(media/'manifest.json').write_text(json.dumps(dict(cases=manifest),indent=2),encoding='utf-8')
    tp=sum(r['best_iou']>=.5 for r in rows);pred=sum(r['predictions'] for r in rows);accepted=[r for r in recovery if r['max_corner_error_px'] is not None];correct=[r for r in accepted if r['max_corner_error_px']<=5]
    def timing(rr):
        t=sorted(r['ms'] for r in rr);return dict(median_ms=statistics.median(t),p95_ms=t[math.ceil(.95*len(t))-1])
    top_tp=sum(r['top_iou']>=.5 for r in rows);emitted=sum(r['rank_emitted'] for r in rows);rank_times=sorted(r['rank_ms'] for r in rows)
    ranking=dict(scope='regression on previously viewed source images; top-one vs top-one',old_top_hits=sum(r['old_top_iou']>=.5 for r in rows),top_hits=top_tp,emitted=emitted,precision=top_tp/emitted if emitted else None,recall=top_tp/len(rows),top8_oracle_recall=sum(r['ranked_best_iou']>=.5 for r in rows)/len(rows),median_ms=statistics.median(rank_times),p95_ms=rank_times[math.ceil(.95*len(rank_times))-1])
    return dict(ranking=ranking,scope='external source photographs; manual coarse region boxes, deterministic transformations; not independent video frames or native Rust benchmark',opencv=cv.__version__,sources=len(ANNOTATIONS),frames=len(rows),region=dict(tp=tp,fp=pred-tp,fn=len(rows)-tp,precision=tp/pred if pred else None,recall=tp/len(rows),mean_best_iou=statistics.mean(r['best_iou'] for r in rows),**timing(rows)),recovery=dict(cases=len(recovery),accepted=len(accepted),correct_within_5px=len(correct),unresolved=len(recovery)-len(accepted),false_accept=len(accepted)-len(correct),negative_rejected=sum(neg),negative_cases=len(neg),**timing(recovery)),rows=rows,recovery_rows=recovery)
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('data',type=Path);p.add_argument('output',type=Path);p.add_argument('--media',type=Path);a=p.parse_args()
    if a.media:a.media.mkdir()
    r=run(a.data,a.media)
    with a.output.open('x',encoding='utf-8') as f:json.dump(r,f,indent=2,allow_nan=False)
    print(json.dumps({k:v for k,v in r.items() if not k.endswith('rows')},indent=2))
