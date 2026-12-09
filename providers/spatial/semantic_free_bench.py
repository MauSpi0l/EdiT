"""Editorial free composition: identical decoded low raster, no target class.
Native R13 report is generated from the same manifest before running this.
"""
import collections,hashlib,json,subprocess,sys,time
from pathlib import Path
import numpy as np
from yolox_provider import Detector
from semantic_sandwich import choose,check
from small_regions import small_regions,iou
from regions import primary

def run(manifest,report,det):
    root=manifest.resolve().parent;cases=json.loads(manifest.read_text())['cases'];refs={x['id']:x for x in report['rows']}
    rows=[];groups=collections.defaultdict(collections.Counter)
    for c in cases:
        x=refs[c['id']];w,h=x['grid'];rw,rh=2*w,2*h
        path=(root/c['source']).resolve()
        if not path.is_relative_to(root):raise ValueError('source outside corpus')
        with path.open('rb') as f:
            if hashlib.file_digest(f,'sha256').hexdigest()!=c['sha256']:raise ValueError('source identity')
        filt=f"fps=30,select=eq(n\\,{c['frame']}),scale={rw}:{rh}:flags=area,format=rgb24"
        raw=subprocess.run(['ffmpeg','-v','error','-noautorotate','-i',str(path),'-map','0:v:0','-an','-sn','-dn','-vf',filt,'-fps_mode','passthrough','-frames:v','1','-threads','1','-f','rawvideo','pipe:1'],check=True,capture_output=True,timeout=60).stdout
        high=np.frombuffer(raw,np.uint8).reshape(rh,rw,3);low=((high.reshape(h,2,w,2,3).sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8)
        digest=hashlib.sha256(low.tobytes()).hexdigest()
        if digest!=x['analysis_raster_sha256']:raise ValueError('raster identity')
        t=time.perf_counter();classic=primary(low)['proposals'];small=small_regions(low);d=det.detect(low,digest);check(d,digest,[w,h]);hd=hashlib.sha256(high.tobytes()).hexdigest();dh=det.detect(high,hd);check(dh,hd,[rw,rh])
        modes={'r13':x['ranked'],'opencv':classic,'geometry':choose(x['ranked'],classic)['regions'],'geometry_recovery':choose(x['ranked'],classic,recovery=small)['regions'],'semantic':choose(x['ranked'],classic,d['regions'],recovery=small)['regions'],'detector':d['regions'],'semantic_high':choose(x['ranked'],classic,dh['regions'],recovery=small)['regions'],'detector_high':dh['regions']}
        elapsed=(time.perf_counter()-t)*1000;truth=c['regions'][0];g=groups[c['id'].rsplit('-',1)[0]];g['cases']+=1
        counts={}
        for k,qs in modes.items():
            for top in (1,8,24):
                key=f'{k}_top{top}';value=int(any(iou(q['bbox'],truth)>=.5 for q in qs[:top]));counts[key]=value;g[key]+=value
        rows.append(dict(id=c['id'],pixel_sha256=digest,counts=counts,detector_ms=d['ms'],detector_high_ms=dh['ms'],high_pixel_sha256=hd,additional_ms_both_profiles=elapsed,semantic_detections=d['regions']))
    totals={k:sum(r['counts'][k] for r in rows) for k in rows[0]['counts']}
    return dict(scope='100 derived editorial frames, no target class or annotation in inference; no independent video claim',cases=len(rows),variant=det.variant,model_sha256=det.digest,totals=totals,groups={k:dict(v) for k,v in groups.items()},median_detector_ms=float(np.median([r['detector_ms'] for r in rows])),median_detector_high_ms=float(np.median([r['detector_high_ms'] for r in rows])),median_additional_ms_both_profiles=float(np.median([r['additional_ms_both_profiles'] for r in rows])),rows=rows)
if __name__=='__main__':
    manifest,report,model,digest,variant,out=sys.argv[1:7];r=run(Path(manifest),json.loads(Path(report).read_text()),Detector(model,digest,variant));Path(out).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps({k:v for k,v in r.items() if k!='rows'}))
