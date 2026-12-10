"""Synthetic arithmetic, exact parity and bounded scheduler contracts."""
import copy,json,unittest
from scene_composition_r1_test import Contract
from scene_composition_r2 import plan,shelves,crop
from intent_resolution import resolve
from trojan_evidence import EvidenceScheduler

class R2(unittest.TestCase):
    def setUp(self):
        self.fixture=Contract();self.fixture.setUp()
        self.report=self.fixture.execute()
    def tearDown(self):self.fixture.tearDown()
    def test_exact_rank_and_cache(self):
        r=plan(self.report,budget=1)
        self.assertEqual(r['composition_audit']['scheduler'],dict(executed=1,reused=1,deferred=0,evicted=0))
        self.assertEqual(r['frames'][0]['review_rank'],r['frames'][1]['review_rank'])
        for a,b in zip(self.report['frames'],r['frames']):
            native,extra=shelves(a);reference=resolve(native,[],extra=extra)
            self.assertEqual(b['review_rank']['regions'],reference['regions'])
            self.assertEqual(b['original_ranked_regions'],a['original_ranked_regions'])
            self.assertEqual(b['relative_depth_relations'],a['relative_depth_relations'])
        self.assertFalse(r['applied'])
    def test_zero_budget_keeps_reference(self):
        r=plan(self.report,budget=0)
        self.assertEqual(r['composition_audit']['scheduler']['deferred'],2)
        for old,new in zip(self.report['frames'],r['frames']):
            self.assertEqual(new['original_ranked_regions'],old['original_ranked_regions'])
            self.assertIsNone(new['review_rank'])
    def test_protected_crop_and_abstention(self):
        r=plan(self.report,ratio=[1,2],protected=[1])
        for f in r['frames']:
            self.assertEqual(f['protected_crop']['rect_px'],[0,0,8,16])
            self.assertEqual(f['protected_crop']['measured_retention'],1.)
        self.assertEqual(r['frames'][1]['protected_crop']['movement_px'],0.)
        f=plan(self.report,ratio=[1,2],protected=[1,2])['frames'][0]
        self.assertEqual(f['protected_crop']['state'],'protected_surfaces_do_not_fit')
        self.assertEqual(plan(self.report,ratio=[1,2],protected=[3])['frames'][0]['protected_crop']['state'],'missing_protected_identity')
        self.assertEqual(plan(self.report,ratio=[1,2],protected=[1],padding=1)['frames'][0]['protected_crop']['state'],'protected_surfaces_do_not_fit')
    def test_minimal_motion_projection(self):
        f={'measured_objects':[{'id':1,'bbox':[.25,.25,.25,.5]}]}
        v=crop(f,16,16,[1,2],[1],0,[8,0,8,16])
        self.assertEqual(v['rect_px'],[4,0,8,16]);self.assertEqual(v['movement_px'],4.)
        f['measured_objects'][0]['bbox']=[.5,.25,.25,.5]
        v=crop(f,16,16,[1,2],[1],0,v['rect_px'])
        self.assertEqual(v['rect_px'],[4,0,8,16]);self.assertEqual(v['movement_px'],0.)
    def test_scheduler_version_and_immutable_cache(self):
        s=EvidenceScheduler(2,1)
        _,x=s.stage('rank','v1',{'x':1},lambda:{'a':[1]});x['a'].append(99)
        state,y=s.stage('rank','v1',{'x':1},lambda:None)
        self.assertEqual((state,y),('exact_reuse',{'a':[1]}))
        self.assertEqual(s.stage('rank','v2',{'x':1},lambda:2),('computed',2))
        self.assertEqual(s.stage('rank','v1',{'x':1},lambda:3),('deferred_budget',None))
        self.assertEqual(s.audit,dict(executed=2,reused=1,deferred=1,evicted=1))
    def test_rank_exact_on_random_shelves(self):
        import random
        from scene_composition_r2 import propose
        rng=random.Random(314)
        def shelf(n,source):
            return [dict(bbox=[rng.random()*.7,rng.random()*.7,.1+rng.random()*.15,.1+rng.random()*.15],source=source) for _ in range(n)]
        for _ in range(100):
            a,b=shelf(rng.randrange(9),'native_rank'),shelf(rng.randrange(1,33),'measured_surface')
            self.assertEqual(propose(a,b)['regions'],resolve(a,[],extra=b)['regions'])
    def test_identity_partition_rejected(self):
        self.fixture.r['measured'][0]['observations'][1]['detection_index']=0
        with self.assertRaisesRegex(ValueError,'measured identity partition'):self.fixture.execute()
if __name__=='__main__':unittest.main()
