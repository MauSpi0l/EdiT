"""PR017 R3: arithmetic oracle, source binding and provider/intent contracts."""
import copy,itertools,json,random,unittest
import scene_composition_r1_test as fixture
from scene_composition_r3 import axis_path,develop,smooth
from trojan_provider_contract import ProviderPlan,ORDER
from trojan_evidence import evidence_key

def intent():
    return dict(roles=[dict(id=1,role='primary',protect=True),dict(id=2,role='support',protect=False)],ratio=[1,2],padding=0,focus_anchor='center',continuous=[1],cuts=[],move_weight=4,focus_weight=1,rank_budget=2,provider_budget=1,demand=['depth','geometry'],provider_configs={s:evidence_key(s,'test',{}) for s in ORDER})

class R3(unittest.TestCase):
    def setUp(self):
        self.f=fixture.Contract();self.f.setUp();self.r=self.f.execute();self.p=self.f.p
    def tearDown(self):self.f.tearDown()
    def test_dp_exhaustive_200(self):
        rng=random.Random(314)
        gains=0
        for _ in range(200):
            bounds=[sorted(rng.sample(range(6),2)) for _ in range(4)]
            targets=[rng.randrange(-1,7) for _ in bounds];mw=rng.randrange(1,5);fw=rng.randrange(1,5)
            path,cost=axis_path(bounds,targets,mw,fw)
            def objective(p):return fw*sum(abs(a-b) for a,b in zip(p,targets))+mw*sum(abs(a-b) for a,b in zip(p,p[1:]))
            ref=min(objective(p) for p in itertools.product(*(range(lo,hi+1) for lo,hi in bounds)))
            self.assertEqual(cost,ref);self.assertEqual(objective(path),ref)
            self.assertTrue(all(lo<=x<=hi for x,(lo,hi) in zip(path,bounds)))
            greedy=[]
            for (lo,hi),t in zip(bounds,targets):greedy.append(min(hi,max(lo,greedy[-1] if greedy else t)))
            gains+=cost<objective(greedy)
        self.assertGreater(gains,0);print(json.dumps(dict(exhaustive_cases=200,objective_parity=True,strict_gain_vs_greedy=gains)))
    def test_protected_intent_and_budget(self):
        q=develop(self.p,self.p/'masks.json',intent(),self.p/'depth.json')
        self.assertEqual(q['narrative_audit']['primary_observed'],2)
        self.assertEqual(q['narrative_audit']['crop']['feasible'],2)
        self.assertEqual(q['narrative_audit']['provider_requests'],1)
        a,b=q['frames'];self.assertEqual(a['segment_crop']['rect_px'],[0,0,8,16])
        self.assertEqual(a['provider_plan']['depth']['state'],'imported')
        self.assertEqual(a['provider_plan']['geometry']['state'],'provider_requested')
        self.assertEqual(b['provider_plan']['geometry']['state'],'deferred_budget')
        self.assertEqual(a['narrative_roles'][0],dict(id=1,role='primary',protect=True,observed=True))
        self.assertEqual(b['observation_changes'],dict(newly_observed=[],not_observed=[]))
        self.assertFalse(q['applied'])
    def test_cut_and_missing_primary(self):
        v=intent();v['continuous']=[];v['cuts']=[1]
        self.f.r['frames'][1]['items'][0]['mask_runs']=None;self.f.execute(False)
        q=develop(self.p,self.p/'masks.json',v)
        self.assertEqual(q['frames'][1]['segment_crop']['state'],'missing_protected_identity')
        self.assertIsNone(q['frames'][1]['observation_changes'])
        self.assertFalse(q['frames'][1]['primary_observed'])
    def test_provider_dependency_and_dedup(self):
        p=ProviderPlan('a'*64,[16,16],'partition_parallel',2,intent()['provider_configs'])
        a=p.frame(0,'b'*64,{},['geometry'],'c'*64)
        self.assertEqual(a['recognition']['state'],'provider_requested')
        self.assertEqual(a['masks']['state'],'blocked_dependency')
        self.assertEqual(a['geometry']['state'],'blocked_dependency')
        b=p.frame(0,'b'*64,{},['geometry'],'c'*64);self.assertTrue(b['recognition']['reused_request']);self.assertEqual(p.used,1)
        available={'recognition':dict(report_sha256='d'*64,count=0),'masks':dict(report_sha256='e'*64,count=0)}
        b=p.frame(0,'b'*64,available,['geometry'],'c'*64)
        self.assertEqual(b['geometry']['state'],'blocked_no_measured_surface')
        available['recognition']['count']=1
        with self.assertRaisesRegex(ValueError,'conflicting provider receipt'):p.frame(0,'b'*64,available,['geometry'],'c'*64)
    def test_geometry_binding_and_audio_veto(self):
        r=self.r;g=dict(applied=False,source_sha256=r['source_sha256'],association=r['association'],grid=r['grid'],mask_report_sha256=r['mask_report_sha256'],track=1,anchor_frame=0,frames=[dict(frame=0,raster_sha256=r['frames'][0]['raster_sha256'],state='explicit_anchor',polygon_px=[[1,1],[6,1],[6,14],[1,14]])])
        a=dict(applied=False,source_sha256=r['source_sha256'],manifest_sha256=r['manifest_sha256'],pcm_sha256='d'*64,sample_rate=48000,fps=[30,1],duration_samples=3200,frames=[dict(frame=i,raster_sha256=f['raster_sha256'],sample=1600*i,end_sample=1600*(i+1),protection='clear',action='hold' if i==0 else 'graphic_accent',beat_sample=None if i==0 else 1604,beat_error_samples=None if i==0 else 4) for i,f in enumerate(r['frames'])])
        (self.p/'geometry.json').write_text(json.dumps(g));(self.p/'av.json').write_text(json.dumps(a))
        q=develop(self.p,self.p/'masks.json',intent(),self.p/'depth.json',self.p/'geometry.json',self.p/'av.json')
        self.assertEqual(q['frames'][0]['provider_plan']['geometry']['state'],'imported')
        self.assertEqual(q['frames'][1]['audiovisual_review']['review_action'],'graphic_accent')
        a['frames'][1]['protection']='unknown';(self.p/'av.json').write_text(json.dumps(a))
        with self.assertRaisesRegex(ValueError,'AV protection'):develop(self.p,self.p/'masks.json',intent(),av=self.p/'av.json')
        g['mask_report_sha256']='0'*64;(self.p/'geometry.json').write_text(json.dumps(g))
        with self.assertRaisesRegex(ValueError,'geometry binding'):develop(self.p,self.p/'masks.json',intent(),geometry=self.p/'geometry.json')
    def test_dp_known_future_avoids_extra_cost(self):
        bounds=[[0,4],[0,4],[4,4]];targets=[0,0,4]
        p,c=axis_path(bounds,targets,4,1)
        self.assertEqual((p,c),([4,4,4],8))
if __name__=='__main__':unittest.main()
