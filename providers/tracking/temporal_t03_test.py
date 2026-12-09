import unittest,hashlib
import numpy as np
import cv2 as cv
from temporal_sandwich_t03 import schedule,safe_flow,regional
from track_video_t01 import appearance
class FakeDetector:
    def __init__(self,truth):self.truth=truth
    def detect(self,rgb,pixel_sha=None,threshold=.10):
        h,w=rgb.shape[:2];d=hashlib.sha256(rgb.tobytes()).hexdigest()
        return dict(provider='yolox_nano',model_sha256='a'*64,pixel_sha256=d,grid=[w,h],regions=self.truth[d],ms=1.)
def fixture(n=12):
    rng=np.random.default_rng(3);bg=rng.integers(0,110,(128,192,3),dtype=np.uint8);patch=rng.integers(120,255,(40,40,3),dtype=np.uint8)
    planes=[];truth={}
    for f in range(n):
        a=bg.copy();x=32+f;y=42;a[y:y+40,x:x+40]=patch
        d=hashlib.sha256(a.tobytes()).hexdigest();planes.append((dict(frame=f,analysis_raster_sha256=d),a));truth[d]=[dict(bbox=[x/192,y/128,40/192,40/128],confidence=.9,class_id=0)]
    return planes,truth
class Tests(unittest.TestCase):
    def test_visual_flow(self):
        cv.setNumThreads(1);planes,truth=fixture()
        rows,stats=schedule(planes,FakeDetector(truth),0,2)
        self.assertGreater(stats['flow_frames'],0);self.assertLess(stats['detector_calls'],len(planes))
        self.assertEqual(stats['detector_calls']+stats['flow_frames']+stats['exact_hits'],len(planes))
        from small_regions import iou
        for r,(meta,_) in zip(rows,planes):
            self.assertGreater(iou(r['detections'][0]['bbox'],truth[meta['analysis_raster_sha256']][0]['bbox']),.8)
    def test_cut_refresh_and_weak(self):
        planes,truth=fixture(6);rows,stats=schedule(planes,FakeDetector(truth),0,4,cuts=[3])
        self.assertFalse(rows[3]['flow_supported']);self.assertTrue(rows[3]['cut'])
        for ds in truth.values():ds[0]['confidence']=.2
        rows,stats=schedule(planes,FakeDetector(truth),0,4)
        self.assertEqual(stats['flow_frames'],0)
    def test_regional(self):
        a=np.zeros((32,32,3),np.uint8);a[:16,:16]=255
        h=regional(a,[0.,0.,1.,1.]);self.assertEqual(len(h),4);self.assertEqual(h[0][63],1.);self.assertEqual(h[3][0],1.)
if __name__=='__main__':unittest.main()
