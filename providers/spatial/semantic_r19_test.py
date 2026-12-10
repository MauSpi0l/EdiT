import unittest,hashlib,copy
import numpy as np
from semantic_masks_r19 import extent,semantic_evidence,raw_choice,choose
from mask_cooperation_r18 import describe
from bounded_rank import bounded
from shared_composition_r17 import verify_bundle
class Tests(unittest.TestCase):
    def test_extent_and_class(self):
        m=np.zeros((64,64),bool);m[16:48,16:48]=True
        b=[.25,.25,.5,.5];q=describe(m,.79,np.where(m,2.,-2.),b,0,'multi0',m.shape)
        det=dict(bbox=b,class_id=0,confidence=.8)
        e=semantic_evidence(q,[det],0);self.assertAlmostEqual(e['semantic_score'],.8)
        self.assertEqual(e['extent']['leakage'],0.)
        self.assertEqual(semantic_evidence(q,[det],1)['semantic_score'],0.)
        row=dict(prompt=0,bbox=b,raw=[q],retry=[])
        self.assertEqual(raw_choice(row,False)['accept_reason'],'relaxed_multi')
        self.assertEqual(len(choose([row],[det],0,threshold=.9)[0]),0)
    def test_rank_memo(self):
        rng=np.random.default_rng(19);hits=0
        for _ in range(100):
            groups=[]
            for k in range(3):
                g=[]
                for j in range(9):
                    x,y=rng.uniform(0,.7,2);b=[float(x),float(y),.2,.2];v=dict(bbox=b)
                    if k==2:v.update(class_id=0,confidence=.8)
                    g.append(v)
                groups.append(g)
            memo={}
            bounded(*groups[:2],memo=memo)
            a=bounded(*groups);b=bounded(*groups,memo=memo);s=b.pop('search');a.pop('search')
            self.assertEqual(a,b);hits+=s['cache_hits']
        self.assertGreater(hits,0)
        print('rank_memo_hits',hits)
    def test_unique_raster(self):
        raw=bytes(16*16*3);d=hashlib.sha256(raw).hexdigest()
        r=dict(frame=0,grid=[16,16],shared_offset=0,shared_length=len(raw),source_sha256='s',rank_mode='sandwich_r13',analysis_raster_sha256=d,ranked_regions=[])
        a=dict(shared_raster=dict(format='rgb24-packed-low-v1',bytes=len(raw),sha256=d,unique_planes=1),frames=[r,dict(r,frame=1,reused_from_frame=0)],decoded_frames=2,source_sha256='s',analysis_cache_hits=1)
        out=verify_bundle(a,raw,[0,1],True);self.assertIs(out[0][1],out[1][1])
        for key,value in [('analysis_raster_sha256','bad'),('ranked_regions',[{}])]:
            q=copy.deepcopy(a);q['frames'][1][key]=value
            with self.assertRaises(ValueError):verify_bundle(q,raw,[0,1],True)
if __name__=='__main__':unittest.main()
