import unittest
import numpy as np
from intent_resolution import resolve,cascade,recovery,feedback,grouped_calibration
def q(b,**kw):return dict(bbox=b,**kw)
class Tests(unittest.TestCase):
    def test_rank_consensus(self):
        a=q([.1,.1,.2,.2]);b=q([.5,.5,.3,.3]);d=q(b['bbox'],class_id=0,confidence=.8)
        self.assertEqual(resolve([a,b],[b],[d])['primary']['bbox'],b['bbox'])
        self.assertIsNone(resolve([a],[b],[],intent={'class_id':0})['primary'])
        r=resolve([a],[a],[d],intent={'class_id':0})
        self.assertEqual(len(r['regions']),1);self.assertEqual(r['primary']['bbox'],b['bbox'])
        self.assertIsNone(r['probability'])
        self.assertEqual(resolve([a,b],[a,b],intent={'positive':[[.6,.6]],'negative':[[.15,.15]]})['primary']['bbox'],b['bbox'])
    def test_lazy(self):
        a=q([.1,.1,.3,.3]);b=q([.6,.6,.2,.2])
        class Never:
            def detect(self,*a):raise AssertionError('unnecessary inference')
        r=cascade(np.zeros((32,32,3),np.uint8),[a,b],[a,b],Never(),Never())
        self.assertEqual(r['calls'],[])
    def test_feedback(self):
        a=dict(decision_id='d1',context='portrait',accepted=True)
        b=dict(decision_id='d2',context='portrait',accepted=False)
        r=feedback([a,a,b],'portrait');self.assertEqual(r['observations'],2);self.assertEqual(r['posterior_mean'],.5)
        self.assertEqual(feedback([],'portrait')['observations'],0)
        with self.assertRaises(ValueError):feedback([a,dict(a,accepted=False)],'portrait')
    def test_grouped_calibration(self):
        rows=[dict(group='a',margin=.4,hit=True)]*8+[dict(group='b',margin=.4,hit=False)]
        r=grouped_calibration(rows)['rows']
        self.assertTrue(all(x['calibration_examples']==1 and x['probability']==1/3 for x in r[:8]))
        self.assertEqual(r[-1]['calibration_examples'],8)
    def test_recovery(self):
        a=np.full((80,100,3),90,np.uint8);self.assertEqual(recovery(a),[])
        a[30:42,50:62]=220
        self.assertTrue(recovery(a))
if __name__=='__main__':unittest.main()
