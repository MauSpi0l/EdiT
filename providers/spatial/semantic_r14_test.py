import unittest,hashlib
import numpy as np
import cv2 as cv
from yolox_provider import preprocess,decode
from semantic_sandwich import choose,check,TemporalVerifier
def q(b,**kw):return dict(bbox=b,**kw)
class Tests(unittest.TestCase):
    def test_yolox_decode(self):
        rgb=np.zeros((100,200,3),np.uint8);rgb[:]=[12,34,56]
        x,r=preprocess(rgb)
        self.assertEqual(x.shape,(1,3,416,416));self.assertAlmostEqual(r,2.08)
        self.assertEqual(x[0,:,0,0].tolist(),[56,34,12]);self.assertEqual(x[0,:,300,0].tolist(),[114]*3)
        p=np.zeros((1,3549,85),np.float32);p[0,0,:4]=[26,13,np.log(26),np.log(13)];p[0,0,4:6]=[.9,.9]
        d=decode(p,200,100,r);self.assertEqual(len(d),1);self.assertEqual(d[0]['class_id'],0)
        np.testing.assert_allclose(d[0]['bbox'],[.25,.25,.5,.5],atol=1e-6)
        with self.assertRaises(ValueError):decode(np.zeros((1,1,85)),200,100,r)
    def test_consensus_and_intent(self):
        a=q([.1,.1,.2,.2]);b=q([.5,.5,.3,.3]);d=q([.5,.5,.3,.3],class_id=0,confidence=.7)
        self.assertEqual(choose([a,b],[b])['primary'],b)
        self.assertEqual(choose([a,b],[a],[d])['primary'],a)
        self.assertEqual(choose([a,b],[a],[d],0)['primary'],d)
        self.assertEqual(choose([a],[a],[d],15)['state'],'geometry_fallback')
        self.assertEqual(choose([],[])['primary'],None)
        with self.assertRaises(ValueError):check(dict(pixel_sha256='a',grid=[4,4],regions=[]),'b',[4,4])
    def test_temporal(self):
        rng=np.random.default_rng(17);a=np.zeros((96,96,3),np.uint8);a[20:60,20:60]=rng.integers(0,256,(40,40,3),dtype=np.uint8)
        v=TemporalVerifier();box=[20/96,20/96,40/96,40/96]
        self.assertFalse(v.step(a,0,'a',box)['stable'])
        for i in (1,2):
            b=np.roll(a,i*2,axis=1);box=[(20+i*2)/96,20/96,40/96,40/96];r=v.step(b,i,'a',box)
            self.assertEqual(r['state'],'temporally_supported')
        self.assertTrue(r['stable'])
        self.assertFalse(v.step(np.zeros_like(a),3,'a',None)['stable'])
        self.assertFalse(v.step(a,4,'b',box)['stable'])
if __name__=='__main__':unittest.main()
