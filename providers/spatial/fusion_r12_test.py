import unittest
import cv2 as cv
import numpy as np
from fusion import fuse_wide

def proposal(mask,score=.95):
    x,y,w,h=cv.boundingRect(mask.astype(np.uint8))
    ok,png=cv.imencode('.png',mask.astype(np.uint8)*255)
    assert ok
    return dict(bbox_px=[x,y,w,h],area=int(mask.sum()),predicted_iou=score,stability=.99,mask_png_hex=png.tobytes().hex())

def reports(masks):
    return (dict(provider='native_rank',grid=[16,16],input_a_sha256='a'*64,ranked_regions=[]),dict(provider='sam2',grid=[16,16],input_a_sha256='a'*64,masks=masks))

class WideFusionTests(unittest.TestCase):
    def test_identical_bounding_boxes_distinct_masks(self):
        a=np.zeros((16,16),bool);b=a.copy()
        a[2,2:14]=True;a[13,2:14]=True
        b[2:14,2]=True;b[2:14,13]=True
        n,s=reports([proposal(a),proposal(b),proposal(a)])
        r=fuse_wide(n,s)
        self.assertEqual(len(r['regions']),2)
        self.assertIsNone(r['primary'])
    def test_identity_and_geometry_fail_closed(self):
        a=np.zeros((16,16),bool);a[3:8,4:10]=True
        n,s=reports([proposal(a)])
        s['input_a_sha256']='b'*64
        with self.assertRaises(ValueError):fuse_wide(n,s)
        s['input_a_sha256']=n['input_a_sha256'];s['masks'][0]['area']+=1
        with self.assertRaises(ValueError):fuse_wide(n,s)
    def test_budget(self):
        a=np.zeros((16,16),bool);a[3:8,4:10]=True
        n,s=reports([proposal(a)]*33)
        with self.assertRaises(ValueError):fuse_wide(n,s)

if __name__=='__main__':unittest.main()
