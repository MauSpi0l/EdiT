"""T04: profile same graph, same raw head and native preparation separately.
Acceptance requires ordered class, score and box parity, not just count.
"""
import argparse,json,time,statistics
from pathlib import Path
import cv2 as cv
import numpy as np
from track_t03_bench import load,native,agreement
from native_detector_t04 import NativeCore,NativeOrtDetector
from ort_detector import OrtDetector
from yolox_provider import preprocess,decode,Detector
from temporal_sandwich_t03 import schedule
from small_regions import iou

def parity(a,b,strict=True):
    if len(a)!=len(b):return False
    return all(x['class_id']==y['class_id'] and iou(x['bbox'],y['bbox'])>=(.99999999 if strict else .99)
       and abs(x['confidence']-y['confidence'])<=(1e-8 if strict else .01) for x,y in zip(a,b))
def test_raw(core):
    rng=np.random.default_rng(4);cases=0
    for w,h in [(192,144),(144,192),(64,48),(192,192)]:
        r=min(416/w,416/h)
        for k in range(12):
            raw=np.zeros((1,3549,85),np.float32)
            idx=rng.choice(3549,80,replace=False)
            raw[0,idx,:4]=rng.uniform(-2,3,(80,4));raw[0,idx,4:]=rng.random((80,81))
            for t in (.10,.25,.50):
                if not parity(decode(raw,w,h,r,t),core.decode(raw,w,h,r,t)):raise AssertionError('raw decode')
                cases+=1
    return cases

def run(exe,source,model,digest,library,count):
    cv.setNumThreads(1);planes,identity,input_ms=load(exe,source,count)
    core=NativeCore(library);random_cases=test_raw(core)
    ort=OrtDetector(model,digest,'nano',2)
    # Single persistent ORT session across modes, independent decoder buffers.
    profiles={'reference':[], 'native_decode':[], 'native_compatible':[], 'native_full':[]}
    raw_parity=0;tensor_equal=0;max_diff=0;changed=0;elems=0;ref_rows=[];stats={k:[] for k in profiles}
    ref=Detector(model,digest,'nano')
    cv.setNumThreads(1)
    # Verify complete corrected backend comparison on all classes.
    cv_rows,_=schedule(planes,ref,None,0);ort_rows,_=schedule(planes,ort,None,0)
    corrected=dict(strong=agreement(cv_rows,ort_rows,.50),all_candidates=agreement(cv_rows,ort_rows,.10))
    ref.detect(planes[0][1]);ort.detect(planes[0][1])
    for index,(meta,rgb) in enumerate(planes):
        h,w=rgb.shape[:2];x,r=preprocess(rgb);y=ort.session.run([ort.output],{ort.name:x})[0]
        expected=decode(y,w,h,r,.10);d=core.decode(y,w,h,r,.10);raw_parity+=parity(expected,d)
        compatible,_=core.prepare_compatible(rgb)
        if not np.array_equal(x,compatible):raise AssertionError('compatible tensor parity')
        z,_=core.prepare(rgb);delta=np.abs(x-z);tensor_equal+=int(np.array_equal(x,z));max_diff=max(max_diff,float(delta.max()));changed+=int(np.count_nonzero(delta));elems+=delta.size
        ref_rows.append(expected)
        modes=list(profiles)
        if index%2:modes.reverse()
        for mode in modes:
            t0=time.perf_counter();t=t0
            a,r=({'native_full':core.prepare,'native_compatible':core.prepare_compatible}.get(mode,preprocess))(rgb);p=(time.perf_counter()-t)*1000
            t=time.perf_counter();raw=ort.session.run([ort.output],{ort.name:a})[0];inf=(time.perf_counter()-t)*1000
            t=time.perf_counter();d=(decode if mode=='reference' else core.decode)(raw,w,h,r,.10);post=(time.perf_counter()-t)*1000
            stats[mode].append(dict(prepare=p,inference=inf,decode=post,total=(time.perf_counter()-t0)*1000))
            profiles[mode].append(d)
    assert raw_parity==count
    result={}
    for k,rr in profiles.items():
        exact=sum(parity(a,b) for a,b in zip(ref_rows,rr));approx=sum(parity(a,b,False) for a,b in zip(ref_rows,rr))
        ms={f:sum(s[f] for s in stats[k]) for f in stats[k][0]};median={f:statistics.median(s[f] for s in stats[k]) for f in stats[k][0]}
        result[k]=dict(exact_frames=exact,near_frames=approx,total_ms=ms,median_ms=median)
    # Production gate: only native decode eligible with strict parity;
    # native tensor must ALSO be byte-identical, not approximate.
    eligible=['reference']
    if result['native_decode']['exact_frames']==count:eligible.append('native_decode')
    if result['native_compatible']['exact_frames']==count:eligible.append('native_compatible')
    if tensor_equal==count and result['native_full']['exact_frames']==count:eligible.append('native_full')
    winner=min(eligible,key=lambda k:result[k]['total_ms']['total'])
    det=NativeOrtDetector(model,digest,library,2,preparation={'native_full':'native','native_compatible':'compatible','native_decode':'reference'}[winner]) if winner!='reference' else ort
    rows,st=schedule(planes,det,0,0);base,bs=schedule(planes,ort,0,0)
    a,ta=native(exe,base,identity,'t03');b,tb=native(exe,rows,identity,'t03')
    def state(r):return [[(o['id'],o['detection_index'],o['state'],o['appearance_updated']) for o in f['observations']] for f in r['frames']]
    same=state(a)==state(b)
    if not same:raise AssertionError('association state parity')
    return dict(scope='same verified 60-frame raster, all classes for backend/head parity; one workload not GT accuracy; staged CPU timings; association state parity',frames=count,source_sha256=identity,input_ms=input_ms,corrected_backend=corrected,random_decode_cases=random_cases,raw_decode_parity=raw_parity,compatible_tensor_equal_frames=count,tensor_equal_frames=tensor_equal,tensor_max_difference=max_diff,tensor_changed_fraction=changed/elems,profiles=result,winner=winner,association_state_parity=same,selected_schedule_ms=st['schedule_wall_ms'],reference_schedule_ms=bs['schedule_wall_ms'],native_association=tb)
if __name__=='__main__':
    p=argparse.ArgumentParser()
    for k in ('exe','source','model','sha','library','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--count',type=int,default=60);a=p.parse_args()
    r=run(str(Path(a.exe).resolve()),a.source,a.model,a.sha,a.library,a.count)
    Path(a.output).write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r))
