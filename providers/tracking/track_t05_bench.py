"""T05 native runtime qualification, paired same verified rasters/weights.
Python is benchmark/compatible resize supplier, not the native host."""
import argparse,hashlib,json,subprocess,tempfile,time,statistics
from pathlib import Path
import cv2 as cv
import numpy as np
from track_t03_bench import load,native,agreement
from yolox_provider import preprocess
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
    rng=np.random.default_rng(5);random_tensor_cases=[]
    for w,h in [(192,144),(144,192),(64,48),(192,192),(192,128),(192,111),(6,3),(127,192),(91,53),(17,31),(192,191),(191,192)]:
        for k in range(3):
            rgb=rng.integers(0,256,(h,w,3),np.uint8);expected,_=preprocess(rgb);z,_=det.core.prepare_staged(rgb);random_tensor_cases.append(bool(np.array_equal(expected,z)))
    actual_tensor_cases=[];prep_times={'compatible':[],'staged':[]}
    for i,(_,rgb) in enumerate(planes):
        expected,_=preprocess(rgb);z,_=det.core.prepare_staged(rgb);actual_tensor_cases.append(bool(np.array_equal(expected,z)))
        for k in (('compatible','staged') if i%2==0 else ('staged','compatible')):
            start=time.perf_counter();getattr(det.core,'prepare_'+k)(rgb);prep_times[k].append((time.perf_counter()-start)*1000)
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
        # Native staged host consumes only RGB. Run only when actual tensors are exact.
        staged_report=None;staged_host_ms=None;staged_pack_ms=None
        if all(actual_tensor_cases):
            rgbfile=p/'frames-native.rgb';manifest2=p/'manifest-native.json';out2=p/'out-native.json'
            start=time.perf_counter()
            with rgbfile.open('wb') as f:
                for _,rgb in planes:f.write(rgb.tobytes())
            manifest2.write_text(json.dumps(dict(source_sha256=identity,width=w,height=h,frames=[dict(x,bgr_sha256=None) for x in meta],target=0,threads=2,preparation='staged')))
            staged_pack_ms=(time.perf_counter()-start)*1000
            start=time.perf_counter();subprocess.run([a.host,a.model,a.sha,str(manifest2),str(rgbfile),str(out2)],check=True,timeout=120);staged_host_ms=(time.perf_counter()-start)*1000;staged_report=json.loads(out2.read_text())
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
    staged=None
    if staged_report is not None:
        match=sum(parity(x['detections'],y['detections']) for x,y in zip(report['rows'],staged_report['rows']))
        staged=dict(detector_exact_frames=match,association_parity=states(report['tracking'])==states(staged_report['tracking']),stages={k:sum(r[k] for r in staged_report['rows']) for k in totals},batch_wall_ms=staged_report['batch_wall_ms_including_warmup'],pack_ms=staged_pack_ms,process_wall_ms=staged_host_ms)
    return dict(scope='native persistent C API host on same compatible raster; no GT or physical Windows FPS claim',frames=a.count,source_sha256=identity,input_ms=input_ms,random_decode_cases=random_cases,random_tensor_exact=sum(random_tensor_cases),random_tensor_cases=len(random_tensor_cases),actual_tensor_exact=sum(actual_tensor_cases),preparation_median_ms={k:statistics.median(v) for k,v in prep_times.items()},staged_native=staged,detector_exact_frames=exact,appearance_equal=appearance_equal,appearance_pairs=appearance_pairs,association_state_parity=same,association_with_reference_appearance=True,tamper_rejected=True,reference_schedule_ms=stats['schedule_wall_ms'],reference_detector_ms=stats['detector_ms'],native_stages=totals,native_session_init_ms=report['init_ms'],native_batch_wall_ms=report['batch_wall_ms_including_warmup'],native_association_ms=report['association_ms'],compatible_pack_ms=pack_ms,native_process_wall_ms=host_ms,native_observations=sum(o['bbox'] is not None for f in report['tracking']['frames'] for o in f['observations']))
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for k in ('exe','host','source','model','sha','library','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--count',type=int,default=60);a=p.parse_args()
    a.exe=str(Path(a.exe).resolve());a.host=str(Path(a.host).resolve())
    r=run(a);Path(a.output).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
