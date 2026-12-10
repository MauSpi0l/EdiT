"""Exact measurement reuse and cut forwarding contract; no learned model needed."""
import hashlib,json,unittest
import numpy as np
from measurement_cache_r6 import MeasurementCache
def digest(rgb):return hashlib.sha256(rgb.tobytes()).hexdigest()
class Detector:
    def detect(self,rgb,key,threshold):
        return dict(pixel_sha256=key,grid=[rgb.shape[1],rgb.shape[0]],regions=[dict(bbox=[0,0,.5,1],class_id=0,confidence=.8)],ms=1.)
def desc(rgb,b):return [int(rgb.sum())]
class Tests(unittest.TestCase):
    def test_exact_parity_and_copy(self):
        a=np.zeros((16,16,3),np.uint8);b=np.ones_like(a)
        p=MeasurementCache(Detector(),desc,desc,0,4);q=MeasurementCache(Detector(),desc,desc,0,0)
        for rgb in (a,b,a,b,a,b):
            x,r=p.get(rgb,digest(rgb));y,s=q.get(rgb,digest(rgb))
            self.assertEqual(r,s);self.assertEqual(dict(x,ms=0),dict(y,ms=0))
            r[0]['appearance'][0]=999;x['regions'][0]['bbox'][0]=999
        self.assertEqual(p.audit['detector_calls'],2);self.assertEqual(q.audit['detector_calls'],6)
        self.assertEqual(p.audit['exact_reuses'],4)
        self.assertEqual(p.audit['descriptor_sets'],2)
        print(json.dumps(dict(cached=p.audit,uncached=q.audit,parity=True)))
    def test_changed_pixels_and_budget(self):
        a=np.zeros((16,16,3),np.uint8);b=a.copy();b[0,0,0]=1
        p=MeasurementCache(Detector(),desc,desc,0,1)
        with self.assertRaisesRegex(ValueError,'raster identity'):p.get(b,digest(a))
        for v in (a,b,a):p.get(v,digest(v))
        self.assertEqual(p.audit['detector_calls'],3);self.assertEqual(p.audit['evicted'],2)
if __name__=='__main__':unittest.main()
