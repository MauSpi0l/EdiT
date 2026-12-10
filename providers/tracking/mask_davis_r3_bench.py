"""Fixed DAVIS-2017 validation excerpts, no annotations in inference.
Target ID 1, COCO person; one association using frame zero AFTER all inference.
Not official leaderboard protocol, not a full validation split.
"""
import argparse,json,tempfile,time,math,hashlib
from pathlib import Path
import numpy as np
import cv2 as cv
from PIL import Image
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,sam_model,sha,ContextSafeProvider,expand

def metrics(truth,pred,valid):
    a=truth&valid;b=pred&valid
    inter=int((a&b).sum());union=int((a|b).sum())
    j=inter/union if union else 1.
    dice=2*inter/max(1,int(a.sum()+b.sum())) if union else 1.
    # Inner morphological boundaries, Euclidean distance tolerance 0.8%
    # of diagonal. Ignore the void neighborhood, not a source of contours.
    kernel=np.ones((3,3),np.uint8)
    def boundary(m):
        u=m.astype(np.uint8);return (u!=cv.erode(u,kernel,borderType=cv.BORDER_CONSTANT,borderValue=0))&valid
    e,f=boundary(a),boundary(b)
    tol=math.ceil(.008*math.hypot(*a.shape))
    good=cv.erode(valid.astype(np.uint8),np.ones((2*tol+1,2*tol+1),np.uint8),borderType=cv.BORDER_REPLICATE).astype(bool)
    e&=good;f&=good
    if not e.any() or not f.any():bf=float(not e.any() and not f.any())
    else:
        da=cv.distanceTransform((~e).astype(np.uint8),cv.DIST_L2,cv.DIST_MASK_PRECISE)
        db=cv.distanceTransform((~f).astype(np.uint8),cv.DIST_L2,cv.DIST_MASK_PRECISE)
        p=float((da[f]<=tol).mean());r=float((db[e]<=tol).mean());bf=2*p*r/(p+r) if p+r else 0.
    return dict(j=j,dice=dice,boundary_f=bf)

def run_case(a,root,name,det,model):
    base=Path(a.root);images=sorted((base/'JPEGImages'/'480p'/name).glob('*.jpg'))[:12]
    if len(images)!=12:raise ValueError('fixed excerpt missing '+name)
    planes=[];rows=[];reports=[];identity=hashlib.sha256()
    for i,p in enumerate(images):
        identity.update(p.read_bytes());im=cv.imread(str(p),cv.IMREAD_COLOR)
        if im is None:raise ValueError('decode')
        h,w=im.shape[:2];scale=192/max(h,w);w1,h1=round(w*scale),round(h*scale)
        rgb=cv.cvtColor(cv.resize(im,(w1,h1),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB)
        d=digest(rgb);raw=det.detect(rgb,d,threshold=.10);reports.append(raw)
        rows.append(dict(frame=i,detections=[dict(v,appearance=appearance(rgb,v['bbox']),regions=regional(rgb,v['bbox'])) for v in raw['regions'] if v['class_id']==0]))
        planes.append((dict(frame=i,analysis_raster_sha256=d,ranked_regions=[]),rgb))
    source=identity.hexdigest();results={}
    for mode in ('binary','quality'):
        provider=ContextSafeProvider(det,model,0)
        def masks(i,req):return provider.get(planes[i][1],req,rows[i]['detections'],reports[i])[0]
        r,_,ms=native(a.exe,source,planes,rows,masks,root,name+'-'+mode,exact_reuse=True,exact_hold=True,association='partition_parallel',quality=mode=='quality')
        results[mode]=(r,ms)
    assert results['binary'][0]['measured']==results['quality'][0]['measured']
    # Read independent masks only after inference is complete.
    gt=[]
    for p in images:
        v=np.asarray(Image.open(base/'Annotations'/'480p'/name/(p.stem+'.png')))
        if v.ndim!=2:raise ValueError('expected palette indices')
        gt.append(v)
    if not (gt[0]==1).any():raise ValueError('target ID 1 not present at first frame')
    h,w=planes[0][1].shape[:2]
    def resize(m,g):return cv.resize(m.astype(np.uint8),(g.shape[1],g.shape[0]),interpolation=cv.INTER_NEAREST).astype(bool)
    # Fixed ID from first frame only; never remap on later ground truth.
    base_r=results['binary'][0];scores=[]
    for x in base_r['frames'][0]['items']:
        m=expand(x,w,h)
        if m is not None:scores.append((metrics(gt[0]==1,resize(m,gt[0]),gt[0]!=255)['j'],x['id']))
    best=max(scores,default=(0.,None),key=lambda x:(x[0],-x[1] if x[1] is not None else 0))
    track=best[1] if best[0]>=.10 else None
    out={}
    for mode,(r,ms) in results.items():
        scores=[];alpha_scores=[];missing=0;others=0;alpha={(x['frame'],x['id']):x for x in (r.get('quality') or {}).get('alpha',[])}
        for i,(f,g) in enumerate(zip(r['frames'],gt)):
            item=next((x for x in f['items'] if x['id']==track),None)
            m=expand(item,w,h)
            if m is None:missing+=1;m=np.zeros((h,w),np.uint8)
            others+=sum(x['id']!=track and x['mask_runs'] is not None for x in f['items'])
            if i==0:continue # association frame is not part of quality score
            sc=metrics(g==1,resize(m,g),g!=255);scores.append(sc)
            if (i,track) in alpha:
                z=np.asarray(alpha[i,track]['alpha16'],dtype=np.uint16).reshape(h,w)
                alpha_scores.append(dict(frame=i,alpha=metrics(g==1,resize(z>=32768,g),g!=255),binary=sc))
        out[mode]=dict(wall_ms=ms,missing_including_mapping_frame=missing,unmatched_mask_instances=others,means={k:float(np.mean([v[k] for v in scores])) for k in ('j','dice','boundary_f')},per_frame=scores,alpha_threshold_subset=alpha_scores,alpha_available=len(alpha_scores),scored_coverage=sum(x['j']>0 for x in scores)/len(scores))
    p,q=out['binary'],out['quality'];alpha=q['alpha_threshold_subset']
    gate=dict(mapped=track is not None,coverage=q['scored_coverage'],region_nonregression=q['means']['j']>=p['means']['j']-1e-12,contour_nonregression=q['means']['boundary_f']>=p['means']['boundary_f']-1e-12,alpha_available=bool(alpha),alpha_region_delta=float(np.mean([x['alpha']['j']-x['binary']['j'] for x in alpha])) if alpha else None,alpha_contour_delta=float(np.mean([x['alpha']['boundary_f']-x['binary']['boundary_f'] for x in alpha])) if alpha else None)
    gate['binary_qualified']=gate['mapped'] and gate['coverage']>=.90 and gate['region_nonregression'] and gate['contour_nonregression']
    gate['alpha_qualified']=gate['binary_qualified'] and gate['alpha_available'] and gate['alpha_region_delta']>=-1e-12 and gate['alpha_contour_delta']>=-1e-12
    return dict(gate=gate,sequence=name,source_sha256=source,annotation_sha256=[hashlib.sha256(v.tobytes()).hexdigest() for v in gt],target_id=1,track=track,first_frame_mapping_iou=best[0],scored_frames=11,analysis_shape=[h,w],results=out)

def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
    a=p.parse_args();a.exe=str(Path(a.exe).resolve())
    t=np.zeros((32,32),bool);t[8:24,8:24]=True
    assert metrics(t,t,np.ones_like(t))==dict(j=1.,dice=1.,boundary_f=1.)
    assert metrics(t,np.zeros_like(t),np.ones_like(t))==dict(j=0.,dice=0.,boundary_f=0.)
    if sha(a.sam)!=a.sam_sha:raise ValueError('SAM hash')
    det=OrtDetector(a.model,a.sha,threads=2);model=sam_model(a.sam)
    with tempfile.TemporaryDirectory() as td:
        out=dict(scope='DAVIS 2017 val fixed two person-target excerpts, post-inference first-frame identity mapping, 480p region and inner-boundary F, not official leaderboard, alpha threshold is not continuous-alpha GT',cases=[])
        for name in ('dance-twirl','parkour'):
            out['cases'].append(run_case(a,Path(td),name,det,model))
            Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps(out['cases'][-1]),flush=True)
        out['binary_qualified']=all(c['gate']['binary_qualified'] for c in out['cases'])
        out['alpha_threshold_qualified']=all(c['gate']['alpha_qualified'] for c in out['cases'])
        out['continuous_alpha_qualified']=False
        Path(a.output).write_text(json.dumps(out,indent=2,allow_nan=False));print(json.dumps({k:v for k,v in out.items() if k!='cases'}),flush=True)
        assert out['binary_qualified'] and out['alpha_threshold_qualified'],'independent qualification gate failed; keep historical masks and explicit alpha review'
if __name__=='__main__':main()
