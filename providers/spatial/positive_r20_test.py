import unittest
import numpy as np
from positive_evidence_r20 import fit,evidence,features,extra_prompts,classify,FEATURES
from mask_cooperation_r18 import describe
class Tests(unittest.TestCase):
    def test_positive_fit(self):
        rng=np.random.default_rng(20);x=rng.normal(0,.1,(40,len(FEATURES)));y=np.r_[np.zeros(20),np.ones(20)];x[:,0]+=y
        m=fit(x,y,'geometry');self.assertGreater(evidence(m,x[-1]),evidence(m,x[0]))
        a,b=classify([dict(positive_features=x[0]),dict(positive_features=x[-1])],m,0.)
        self.assertEqual(len(a),1);self.assertEqual(len(b),1)
    def test_recovery_shelf(self):
        a=dict(bbox=[.1,.1,.2,.2],class_id=0,confidence=.8);b=dict(bbox=[.6,.6,.2,.2],class_id=0,confidence=.7)
        self.assertEqual(extra_prompts([a],[a,b,dict(b,class_id=1)],0),[dict(b,source='nano_high')])
    def test_feature_shape(self):
        im=np.zeros((64,64,3),np.uint8);im[16:48,16:48]=220
        mask=im[:,:,0]>0;box=[.25,.25,.5,.5];q=describe(mask,.95,np.where(mask,2.,-2.),box,0,'multi0',mask.shape)
        d=dict(bbox=box,class_id=0,confidence=.8)
        x=features(im,q,[d],[d],dict(semantic_score=.8),0)
        self.assertEqual(len(x),len(FEATURES));self.assertTrue(np.isfinite(x).all());self.assertAlmostEqual(x[0],.8);self.assertAlmostEqual(x[2],1.)
    def test_review_preserved(self):
        x=np.zeros((24,len(FEATURES)));y=np.r_[np.zeros(12),np.ones(12)];x[12:,0]=1
        m=fit(x,y,'geometry');a,b=classify([dict(positive_features=x[0]),dict(positive_features=x[-1])],m,0.)
        self.assertEqual(len(a)+len(b),2)
if __name__=='__main__':unittest.main()
