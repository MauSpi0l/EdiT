import unittest
from unittest.mock import patch
import numpy as np
from consolidated_r21 import partition,qualification,process,recover_raw
from consolidated_r21_cli import run_video

class TestConsolidation(unittest.TestCase):
    def test_review_retained(self):
        q=[dict(semantic_score=.8),dict(semantic_score=.3),dict(semantic_score=.1)]
        a,b=partition(q,'adaptive',[dict(semantic_score=.1),dict(semantic_score=.6),dict(semantic_score=.9)])
        self.assertEqual(len(a),2);self.assertEqual(len(b),1)
        self.assertEqual(len(partition(q,'coverage')[0]),3)
        self.assertEqual(len(partition(q,'balanced',[dict(semantic_score=.1)]*3)[0]),0)
    def test_gate(self):
        base=dict(tp=20,fp=8,fn=0,precision=20/28,f1=.8)
        good=dict(tp=20,fp=2,fn=0,precision=20/22,f1=.9)
        groups={k:dict(r19_lazy=base,r19_masked=good,winner=good) for k in ('historical_additional','r19_holdout','new_holdout','final_holdout')}
        r=dict(chosen='winner',models=dict(winner=dict(route='low')),results=groups)
        self.assertTrue(qualification(r)['eligible'])
        groups['final_holdout']['winner']=dict(good,tp=19)
        self.assertFalse(qualification(r)['eligible'])
    def test_raw_recovery(self):
        from positive_evidence_r20 import fit,FEATURES
        x=np.zeros((24,len(FEATURES)));y=np.r_[np.zeros(12),np.ones(12)];x[12:,0]=1
        m=fit(x,y,'geometry');m['threshold']=0.
        candidates=[dict(prompt=0,positive_features=x[-1]),dict(prompt=1,positive_features=x[0])]
        alternatives=[dict(prompt=0,positive_features=x[-1]),dict(prompt=1,positive_features=x[-1]),dict(prompt=2,positive_features=x[0])]
        a,b=recover_raw(candidates,alternatives,m)
        self.assertEqual([q['prompt'] for q in a],[0,1])
        self.assertEqual(a[1]['accept_reason'],'cached_raw_recovery')
        self.assertEqual(b[0]['review_reason'],'superseded_alternative')
        self.assertEqual(len(b),1)
    def test_intent_guard(self):
        im=np.zeros((32,32,3),np.uint8)
        with self.assertRaises(ValueError):process(im,[],[],policy='coverage')
    def test_editorial_no_segmentation(self):
        im=np.zeros((32,32,3),np.uint8);b=dict(bbox=[.2,.2,.4,.4])
        q=process(im,[b],[b])
        self.assertEqual(q['selection']['primary']['bbox'],b['bbox'])
        self.assertEqual(q['accepted'],[]);self.assertFalse(q['applied'])
    def test_video_exact_cache(self):
        im=np.zeros((32,32,3),np.uint8);b=dict(bbox=[.2,.2,.4,.4])
        row=dict(frame=0,shared_offset=0,shared_length=3072,ranked_regions=[b])
        report=dict(source_sha256='s',shared_raster=dict(unique_planes=1))
        with patch('consolidated_r21_cli.load_shared',return_value=(report,[(row,im),(dict(row,frame=1),im)],1.)),patch('consolidated_r21_cli.primary',return_value={'proposals':[b]}),patch('consolidated_r21_cli.process',return_value=dict(selection=dict(primary=b),accepted=[],applied=False)) as f:
            r=run_video('exe','source',[0,1],None,None,None,None,'editorial','all')
            self.assertEqual(f.call_count,1);self.assertTrue(r['frames'][1]['exact_cache_hit'])
if __name__=='__main__':unittest.main()
