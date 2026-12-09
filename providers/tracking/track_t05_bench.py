"""T05 native runtime qualification, paired same verified rasters/weights.
Python is benchmark/compatible resize supplier, not the native host."""
import argparse,hashlib,json,subprocess,tempfile,time,statistics
from pathlib import Path
import cv2 as cv
from track_t03_bench import load,native,agreement
from native_detector_t04 import NativeOrtDetector
from temporal_sandwich_t03 import schedule
from track_t04_bench import parity,test_raw
from track_video_t01 import appearance

def sha(data):return hashlib.sha256(data).hexdigest()
def states(r):
    return [[(o['id'],o['detection_index'],o['state'],o['appearance_updated']) for o in f['observations']] for f in r['frames']]
def run(a):
    cv.setNumThreads(1);planes,identity,input_ms=load(a.exe,a.source,a.count)
    det=NativeOrtDetector(a.model,a.sha,a.library,2,preparation='compatible')
    random_cases=test_raw(det.core)
    det.detect(planes[0][1],threshold=.10)
    ref,stats=schedule(planes,det,0,0)
    baseline,t=native(a.exe,ref,identity,'t03')
    h,w=planes[0][1].shape[:2];r=min(416/w,416/h);nw,nh=max(1,int(w*r)),max(1,int(h*r))
    with tempfile.TemporaryDirectory() as td:
        p=Path(td);packed=p/'frames.rgb';manifest=p/'manifest.json';out=p/'out.json';meta=[]
        start=time.perf_counter()
        with packed.open('wb') as f:
            for (m,rgb),row in zip(planes,ref):
                assert rgb.shape==(h,w,3)
                data=rgb.tobytes();assert sha(data)==m['analysis_raster_sha256']
                bgr=cv.resize(rgb[:,:,::-1],(nw,nh),interpolation=cv.INTER_LINEAR).tobytes()
                f.write(data);f.write(bgr)
                meta.append(dict(frame=m['frame'],sha256=sha(data),bgr_sha256=sha(bgr),camera_shift=row['camera_shift'],cut=row['cut']))
        manifest.write_text(json.dumps(dict(source_sha256=identity,width=w,height=h,frames=meta,target=0,threads=2,preparation='compatible')))
        pack_ms=(time.perf_counter()-start)*1000
        start=time.perf_counter();subprocess.run([a.host,a.model,a.sha,str(manifest),str(packed),str(out)],check=True,timeout=120)
        host_ms=(time.perf_counter()-start)*1000;report=json.loads(out.read_text())
        # Native host must reject tampered packed pixels before emission.
        with packed.open('r+b') as f:
            b=f.read(1);f.seek(0);f.write(bytes([b[0]^1]))
        failed=subprocess.run([a.host,a.model,a.sha,str(manifest),str(packed),str(p/'bad.json')],capture_output=True,text=True,timeout=120)
        assert failed.returncode!=0 and not (p/'bad.json').exists() and 'pixel identity' in failed.stderr
    assert report['source_sha256']==identity and report['model_sha256']==a.sha
    assert [r['pixel_sha256'] for r in report['rows']]==[m['analysis_raster_sha256'] for m,_ in planes]
    exact=sum(parity(x['detections'],y['detections']) for x,y in zip(ref,report['rows']))
    # ORT API versus Python ORT may differ in numeric implementation; strict gate.
    assert exact==a.count,'native detector parity'
    appearance_pairs=0;appearance_equal=0
    for x,y in zip(ref,report['rows']):
        for p,q in zip(x['detections'],y['detections']):
            appearance_pairs+=1;appearance_equal+=int(p['appearance']==q['appearance'] and p['regions']==q['regions'])
    totals={k:sum(r[k] for r in report['rows']) for k in ('prepare_ms','inference_ms','decode_ms','appearance_ms')}
    same=states(baseline)==states(report['tracking'])
    # Separately validate detector-derived associations with the original
    # appearance evidence, to isolate any native histogram disagreement.
    paired=[dict(x,detections=[dict(q,appearance=p['appearance'],regions=p['regions']) for p,q in zip(x['detections'],y['detections'])]) for x,y in zip(ref,report['rows'])]
    check,_=native(a.exe,paired,identity,'t03');assert states(check)==states(baseline)
    return dict(scope='native persistent C API host on same compatible raster; no GT or physical Windows FPS claim',frames=a.count,source_sha256=identity,input_ms=input_ms,random_decode_cases=random_cases,detector_exact_frames=exact,appearance_equal=appearance_equal,appearance_pairs=appearance_pairs,association_state_parity=same,association_with_reference_appearance=True,tamper_rejected=True,reference_schedule_ms=stats['schedule_wall_ms'],reference_detector_ms=stats['detector_ms'],native_stages=totals,native_session_init_ms=report['init_ms'],native_batch_wall_ms=report['batch_wall_ms_including_warmup'],native_association_ms=report['association_ms'],compatible_pack_ms=pack_ms,native_process_wall_ms=host_ms,native_observations=sum(o['bbox'] is not None for f in report['tracking']['frames'] for o in f['observations']))
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for k in ('exe','host','source','model','sha','library','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--count',type=int,default=60);a=p.parse_args()
    a.exe=str(Path(a.exe).resolve());a.host=str(Path(a.host).resolve())
    r=run(a);Path(a.output).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
