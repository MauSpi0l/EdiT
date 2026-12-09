import unittest
import numpy as np
from intent_resolution import resolve
from bounded_rank import bounded
from guided_local import guided
from mser_recovery import mser_regions
from spatial_manager_r16 import manage
class Tests(unittest.TestCase):
    def test_exact_rank_parity(self):
        rng=np.random.default_rng(16);saved=0;total=0
        for _ in range(120):
            groups=[]
            for k in range(4):
                a=[]
                for j in range(int(rng.integers(0,17))):
                    x,y=rng.uniform(0,.8,2);w,h=rng.uniform(.02,1-x),rng.uniform(.02,1-y)
                    q=dict(bbox=[float(x),float(y),float(w),float(h)],score=.5)
                    if k==2:q.update(class_id=0,confidence=.6)
                    a.append(q)
                groups.append(a)
            for limit in (1,2,8,24):
                old=resolve(*groups,limit=limit);new=bounded(*groups,limit=limit);stats=new.pop('search')
                self.assertEqual(old,new)
                saved+=stats['exhaustive_rank_iou_evaluations']-stats['rank_iou_evaluations'];total+=stats['exhaustive_rank_iou_evaluations']
        self.assertGreater(saved,0)
        print('rank_pairs',total,saved)
    def test_tie_and_intent(self):
        a=dict(bbox=[.1,.1,.2,.2]);b=dict(bbox=[.6,.6,.2,.2])
        for intent in (None,{'positive':[[.7,.7]]},{'class_id':0}):
            r=bounded([a,b],[b,a],intent=intent);r.pop('search')
            self.assertEqual(r,resolve([a,b],[b,a],intent=intent))
    def test_halo_parity(self):
        rng=np.random.default_rng(16);i=rng.random((143,191),dtype=np.float32);p=rng.random(i.shape,dtype=np.float32)
        for r in (1,3,7):
            global_q,_=guided(i,p,r=r,budget=16*1024*1024)
            tiled,stats=guided(i,p,r=r,tile=32,budget=512*1024)
            self.assertEqual(stats['mode'],'tiled')
            self.assertLessEqual(float(abs(global_q-tiled).max()),2e-5)
            self.assertLessEqual(stats['scratch_upper_estimate'],512*1024)
        with self.assertRaises(ValueError):guided(i,p,r=7,budget=4096)
    def test_mser_cross_tile(self):
        a=np.full((96,128,3),24,np.uint8);a[27:66,42:91]=218
        r=mser_regions(a);self.assertTrue(any(q['bbox'][0]<.5<q['bbox'][0]+q['bbox'][2] for q in r))
        self.assertEqual(mser_regions(np.zeros_like(a)),[])
    def test_manager(self):
        a=np.full((96,128,3),24,np.uint8);a[27:66,42:91]=218
        b=dict(bbox=[42/128,27/96,49/128,39/96])
        r=manage(a,[b],[b],mask=True)
        self.assertFalse(r['applied'])
        self.assertEqual(r['selection']['primary']['bbox'],b['bbox'])
        self.assertEqual([q['stage'] for q in r['audit']],['geometry','mser_global','guided'])
        self.assertEqual(r['mask']['state'],'preview_candidate')
if __name__=='__main__':unittest.main()
