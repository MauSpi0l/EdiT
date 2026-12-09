"""Opt-in T03 executable video route. No automatic backend promotion."""
import argparse,json
from pathlib import Path
import cv2 as cv
from track_t03_bench import load,native
from temporal_sandwich_t03 import schedule
from track_video_t01 import Detector
from ort_detector import OrtDetector
from native_detector_t04 import NativeOrtDetector
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','source','model','sha','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--count',type=int,default=60);p.add_argument('--class-id',type=int,default=0);p.add_argument('--max-skip',type=int,choices=range(5),default=0)
    p.add_argument('--backend',choices=('opencv','ort','ort-native-decode','ort-native-compatible','ort-native-full'),default='opencv');p.add_argument('--library',type=Path);p.add_argument('--threads',type=int,choices=(1,2,4),default=1);p.add_argument('--cuts',type=int,nargs='*',default=[]);a=p.parse_args()
    if not 0<=a.class_id<80:raise ValueError('class')
    exe=str(Path(a.exe).resolve());planes,identity,ms=load(exe,a.source,a.count)
    if a.backend.startswith('ort-native'):
        if a.library is None:raise ValueError('explicit trusted native library required')
        mode={'ort-native-decode':'reference','ort-native-compatible':'compatible','ort-native-full':'native'}[a.backend]
        det=NativeOrtDetector(a.model,a.sha,a.library,a.threads,preparation=mode)
    else:det=Detector(a.model,a.sha,'nano') if a.backend=='opencv' else OrtDetector(a.model,a.sha,threads=a.threads)
    cv.setNumThreads(a.threads if a.backend=='opencv' else 1)
    rows,stats=schedule(planes,det,a.class_id,a.max_skip,a.cuts);report,t=native(exe,rows,identity,'t03')
    report.update(input_ms=ms,schedule=stats,native_telemetry=t,backend=a.backend,threads=a.threads,clock='CFR30 not source PTS')
    with Path(a.output).open('x') as f:json.dump(report,f,indent=2,allow_nan=False)
if __name__=='__main__':main()
