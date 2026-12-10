import unittest
import numpy as np
from mask_cooperation_r18 import describe,choose,refine_boundary,mask_iou
from mask_errors_r18 import diagnose,oracle
class Tests(unittest.TestCase):
    def setUp(self):
        self.rgb=np.zeros((64,64,3),np.uint8);self.rgb[16:48,16:48]=220
        self.m=np.zeros((64,64),bool);self.m[16:48,16:48]=True
        self.b=[.25,.25,.5,.5];self.l=np.where(self.m,2.,-2.)
    def q(self,score=.95,mask=None,prompt=0,variant='multi0'):
        return describe(self.m if mask is None else mask,score,self.l,self.b,prompt,variant,self.m.shape)
    def test_strict_preserved(self):
        a=self.q();b=self.q(.79,variant='single0')
        rows=[dict(prompt=0,bbox=self.b,raw=[a],retry=[b])]
        for p in ('r15','strict_retry','relaxed_retry','guided_retry'):
            r,_=choose(rows,self.rgb,p);self.assertEqual(len(r),1);self.assertEqual(r[0]['variant'],'multi0')
            self.assertTrue(np.array_equal(r[0]['mask'],self.m))
    def test_retry_and_relaxed(self):
        a=self.q(.79);b=self.q(.91,variant='single0')
        rows=[dict(prompt=0,bbox=self.b,raw=[a],retry=[b])]
        self.assertEqual(len(choose(rows,self.rgb,'r15')[0]),0)
        self.assertEqual(choose(rows,self.rgb,'strict_retry')[0][0]['accept_reason'],'strict_single')
        rows[0]['retry']=[]
        self.assertEqual(choose(rows,self.rgb,'relaxed_retry')[0][0]['accept_reason'],'relaxed_geometry')
    def test_duplicate(self):
        a=self.q();b=self.q(prompt=1)
        rows=[dict(prompt=i,bbox=self.b,raw=[q],retry=[]) for i,q in enumerate((a,b))]
        self.assertEqual(len(choose(rows,self.rgb,'r15')[0]),2)
        self.assertEqual(len(choose(rows,self.rgb,'strict_retry')[0]),1)
        z=diagnose([self.b],[self.m],rows,[a,b])
        self.assertEqual((z['tp'],z['fp'],z['fn']),(1,1,0))
        self.assertEqual(z['fp_reasons']['duplicate_or_assignment_conflict'],1)
    def test_error_stages(self):
        a=self.q(.79);rows=[dict(prompt=0,bbox=self.b,raw=[a],retry=[])]
        r=diagnose([self.b],[self.m],rows,[])
        self.assertEqual(r['fn_reasons']['strict_gate_or_recovery_selection'],1)
        self.assertEqual(oracle([self.m],rows),1);self.assertEqual(oracle([self.m],rows,filtered=True),0)
        self.assertEqual(diagnose([self.b],[self.m],[],[])['fn_reasons']['box_not_covered'],1)
    def test_boundary(self):
        q=refine_boundary(self.rgb,self.q())
        self.assertGreaterEqual(mask_iou(q['mask'],self.m),.90)
        self.assertTrue(q['mask'][32,32]);self.assertFalse(q['mask'][0,0])
if __name__=='__main__':unittest.main()
