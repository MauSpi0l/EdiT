import unittest
import numpy as np
from phase_evidence_r7 import phase
class PhaseTests(unittest.TestCase):
    def test_translation_and_exact(self):
        a=np.random.default_rng(314).integers(0,256,(64,64,3),dtype=np.uint8)
        self.assertEqual(phase(a,a)['state'],'exact_rgb')
        b=np.roll(a,(3,-5),axis=(0,1));q=phase(a,b)
        self.assertEqual(q['shift_px'],[-5,3])
        self.assertEqual(q['state'],'translation_candidate')
        self.assertLess(q['residual'],1e-10)
        self.assertFalse(q['mask_reuse_authorized'])
    def test_local_change_not_exact(self):
        a=np.random.default_rng(42).integers(0,256,(64,64,3),dtype=np.uint8)
        b=a.copy();b[20:28,20:28]=0;q=phase(a,b)
        self.assertNotEqual(q['state'],'exact_rgb');self.assertGreater(q['residual'],0)
        self.assertFalse(q['mask_reuse_authorized'])
    def test_flat_and_unrelated(self):
        a=np.zeros((32,32,3),np.uint8);b=np.full_like(a,100)
        self.assertEqual(phase(a,b)['state'],'insufficient_texture')
        r=np.random.default_rng(5);q=phase(r.integers(0,256,a.shape,dtype=np.uint8),r.integers(0,256,a.shape,dtype=np.uint8))
        self.assertFalse(q['mask_reuse_authorized'])
if __name__=='__main__':unittest.main()
