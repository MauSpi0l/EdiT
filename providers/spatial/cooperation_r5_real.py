"""R5 real-model integration on four fixed DAVIS frames.
One combined tracking/mask dispatch, one depth dispatch, no additional neural
inference in the reference calculation. Labels opened only after review.
"""
import argparse,hashlib,json,subprocess,tempfile,time,sys
from pathlib import Path
import cv2 as cv
import numpy as np
from PIL import Image
from scene_composition_r1 import run as correlate
from scene_composition_r3 import validate_intent
from trojan_dispatch_r4 import run,filehash
from trojan_provider_contract import ORDER
from trojan_evidence import evidence_key
from small_regions import iou

def paired_tracking(a,root,frames,hashes,ranks,w,h):
    """Real model paired test. Two distinct real frames, repeated after a cut.
    Same temporal input and thresholds in both modes; compare full native rows."""
    b=root/'repeat-bundle';b.mkdir();order=[0,1,0,1]
    raw=b''.join(frames[i] for i in order)
    (b/'frames.rgb').write_bytes(raw)
    (b/'manifest.json').write_text(json.dumps(dict(source_sha256=hashlib.sha256(raw).hexdigest(),width=w,height=h,raster_sha256=[hashes[i] for i in order],ranked_regions=[ranks[i] for i in order])))
    script=Path(__file__).resolve().parents[1]/'tracking'/'timeline_track.py'
    args=[sys.executable,str(script),'--exe',str(Path(a.exe).resolve()),'--bundle',str(b),'--model',str(Path(a.model).resolve()),'--sha',a.sha,'--sam',str(Path(a.sam).resolve()),'--sam-sha',a.sam_sha,'--association','partition_parallel','--provider','context_safe','--cuts','2']
    reports={};times={}
    for name in ('uncached','cached'):
        p=root/(name+'.json');t=time.perf_counter()
        subprocess.run(args+(['--no-measurement-cache'] if name=='uncached' else [])+['--output',str(p)],check=True,timeout=180)
        times[name]=(time.perf_counter()-t)*1000;reports[name]=json.loads(p.read_text())
    x,y=reports['uncached'],reports['cached'];ax=x['provider_audit']['measurement'];ay=y['provider_audit']['measurement']
    assert x['frames']==y['frames'] and x['measured']==y['measured']
    assert ax['detector_calls']==4 and ay['detector_calls']==2 and ay['exact_reuses']==2
    assert ax['descriptor_sets']==2*ay['descriptor_sets'] and ay['descriptor_sets']>0
    assert y['provider_audit']['explicit_cuts']==[2]
    before={o['id'] for f in y['measured'][:2] for o in f['observations']}
    after={o['id'] for f in y['measured'][2:] for o in f['observations']}
    assert before and after and not before&after
    assert all(x['anchor_frame']>=2 for f in y['frames'][2:] for x in f['items'] if x['mask_runs'] is not None)
    return dict(exact_tracking_and_mask_parity=True,cut_identity_reset=True,uncached=ax,cached=ay,wall_ms=times,scope='same two real rasters repeated across explicit cut; exact reuse only; single paired wall timing')

def main():
    p=argparse.ArgumentParser()
    for k in ('exe','root','model','sha','sam','sam-sha','depth-repo','depth-revision','depth-weights','depth-sha','output'):
        p.add_argument('--'+k,required=True)
    a=p.parse_args();exe=Path(a.exe).resolve();base=Path(a.root);scene='dance-twirl'
    paths=sorted((base/'JPEGImages'/'480p'/scene).glob('*.jpg'))[:4]
    if len(paths)!=4:raise ValueError('missing fixed real frames')
    with tempfile.TemporaryDirectory() as td:
        root=Path(td);b=root/'bundle';b.mkdir();frames=[];hashes=[];ranks=[];source=hashlib.sha256()
        for path in paths:
            data=path.read_bytes();source.update(len(data).to_bytes(8,'little'));source.update(data)
            image=cv.imread(str(path),cv.IMREAD_COLOR)
            if image is None:raise ValueError('decode')
            h,w=image.shape[:2];scale=192/max(h,w);w,h=round(w*scale),round(h*scale)
            rgb=cv.cvtColor(cv.resize(image,(w,h),interpolation=cv.INTER_AREA),cv.COLOR_BGR2RGB).tobytes()
            frames.append(rgb);hashes.append(hashlib.sha256(rgb).hexdigest())
            ppm=root/'rank.ppm';ppm.write_bytes(f'P6\n{w} {h}\n255\n'.encode()+rgb)
            r=json.loads(subprocess.run([str(exe),'region-rank-ppm',str(ppm)],check=True,capture_output=True,text=True,timeout=60).stdout)
            assert r['grid']==[w,h] and r['input_a_sha256']==filehash(ppm)
            ranks.append([x['bbox'] for x in r['ranked_regions']])
        (b/'frames.rgb').write_bytes(b''.join(frames))
        (b/'manifest.json').write_text(json.dumps(dict(source_sha256=source.hexdigest(),width=w,height=h,raster_sha256=hashes,ranked_regions=ranks)))
        intent=dict(roles=[dict(id=1,role='primary',protect=True)],ratio=[1,1],padding=0,focus_anchor='center',continuous=[1,2,3],cuts=[],move_weight=4,focus_weight=1,rank_budget=4,provider_budget=0,demand=['depth'],provider_configs={s:evidence_key(s,'r5-fixture',{}) for s in ORDER})
        cfg=dict(exe=str(exe),authorize=['recognition_masks','depth'],sequence_budget=2,association='partition_parallel',imports={},tracking=dict(model=a.model,sha=a.sha,sam=a.sam,sam_sha=a.sam_sha,class_id=0,provider='context_safe'),depth=dict(repo=a.depth_repo,revision=a.depth_revision,weights=a.depth_weights,sha=a.depth_sha),geometry=None,av=None)
        out=root/'run';receipt=run(b,intent,cfg,out)
        r=json.loads((out/'review.json').read_text());m=json.loads((out/'recognition_masks.json').read_text());d=json.loads((out/'depth.json').read_text())
        t=time.perf_counter();ref=correlate(b,out/'recognition_masks.json',out/'depth.json');full_ms=(time.perf_counter()-t)*1000
        keys=('frame','raster_sha256','original_ranked_regions','region_correlations','measured_objects','relative_depth_relations','unassigned_pixel_fraction')
        assert [{k:f[k] for k in keys} for f in r['frames']]==ref['frames']
        assert receipt['sequence_executions']==2 and [x['state'] for x in receipt['dispatch']]==['executed','executed','not_requested']
        assert r['audit']['depth_attachment_new_descriptor_computations']==0 and r['audit']['depth_attachment_reused_surfaces']>0
        assert d['audit']['maps']>0 and r['focus_audit']['observed']>0 and not receipt['applied']
        # independent label check, not used to select the primary or tune policies
        hits=0;eligible=0;per=[]
        for path,f in zip(paths,r['frames']):
            g=np.asarray(Image.open(base/'Annotations'/'480p'/scene/(path.stem+'.png')))
            y,x=np.nonzero(g==1)
            if len(x):
                eligible+=1;gh,gw=g.shape;gt=[int(x.min())/gw,int(y.min())/gh,int(x.max()-x.min()+1)/gw,int(y.max()-y.min()+1)/gh]
                q=f['focus_rank']['primary'];score=iou(q['bbox'],gt) if q is not None else 0.
                hits+=int(score>=.5);per.append(dict(frame=f['frame'],iou=score))
        result=dict(scene=scene,frames=4,sequence_executions=receipt['sequence_executions'],dispatch=receipt['dispatch'],native_mask_audit=m['audit'],native_depth_audit=d['audit'],composition_audit=r['audit'],full_reference_ms=full_ms,exact_frame_parity=True,primary_observed=r['focus_audit']['observed'],independent_target_top1_hits=hits,independent_target_eligible=eligible,per_frame=per,scope='four real frames; actual local recognition/masks/depth; rank ID 1 fixed before labels; no geometry or metric depth certification')
        result['paired_tracking']=paired_tracking(a,root,frames,hashes,ranks,w,h)
        Path(a.output).write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result),flush=True)
if __name__=='__main__':main()
