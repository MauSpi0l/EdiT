"""R4: explicit rank, sequence authorization, real projective adapter, no shell.
Fixtures use synthetic masks and imported depth; no neural accuracy claim."""
import copy,json,sys,unittest
from pathlib import Path
import scene_composition_r1_test as fixture
from scene_composition_r3_test import intent
from focus_rank_r4 import focus_rank
from trojan_dispatch_r4 import run

class R4(unittest.TestCase):
    def setUp(self):
        self.f=fixture.Contract();self.f.setUp();self.r=self.f.execute();self.p=self.f.p
        self.intent=intent()
        self.config=dict(exe=sys.executable,authorize=['geometry'],sequence_budget=1,association='partition_parallel',imports={'recognition_masks':str(self.p/'masks.json'),'depth':str(self.p/'depth.json')},tracking=None,depth=None,geometry=dict(track=1,anchor=0,corners=[1,1,6,1,6,14,1,14]),av=None)
    def tearDown(self):self.f.tearDown()
    def test_intent_rank_and_abstention(self):
        f=self.r['frames'][0];f['original_ranked_regions']=[[.5,0,.5,1],[0,0,.5,1]]
        old=copy.deepcopy(f);q=focus_rank(f,1)
        self.assertEqual(q['primary']['track_id'],1)
        self.assertEqual(q['regions'][0]['bbox'],[0.,0.,.5,1.])
        self.assertEqual(q['reference'][0]['bbox'],[.5,0,.5,1])
        self.assertEqual(f,old)
        self.assertEqual(focus_rank(f,99)['state'],'unresolved_primary')
    def test_real_geometry_dispatch(self):
        q=run(self.p,self.intent,self.config,self.p/'out')
        self.assertEqual(q['sequence_executions'],1)
        self.assertEqual([x['state'] for x in q['dispatch']],['imported','imported','executed'])
        v=json.loads((self.p/'out'/'review.json').read_text())
        self.assertEqual(v['focus_audit']['observed'],2)
        self.assertEqual(v['frames'][1]['provider_plan']['geometry']['state'],'imported')
        self.assertEqual(v['frames'][1]['focus_rank']['primary']['track_id'],1)
        self.assertFalse(q['applied'])
    def test_budget_and_authorization(self):
        c=copy.deepcopy(self.config);c['authorize']=[]
        def forbidden(args):self.fail('unauthorized dispatch')
        q=run(self.p,self.intent,c,self.p/'noauth',forbidden)
        self.assertEqual(q['dispatch'][-1]['state'],'deferred_authorization')
        c['authorize']=['geometry'];c['sequence_budget']=0
        q=run(self.p,self.intent,c,self.p/'nobudget',forbidden)
        self.assertEqual(q['dispatch'][-1]['state'],'deferred_budget')
        c['imports']={};q=run(self.p,self.intent,c,self.p/'nomasks',forbidden)
        self.assertEqual(q['state'],'blocked_masks')
    def test_combined_sequence_dispatch_once(self):
        from trojan_dispatch_r4 import filehash
        c=copy.deepcopy(self.config);c['imports']={'depth':str(self.p/'depth.json')}
        c['authorize']=['recognition_masks'];c['sequence_budget']=1
        model=self.p/'local-model';model.write_bytes(b'fixture')
        c['tracking']=dict(model=str(model),sha=filehash(model),sam=str(model),sam_sha=filehash(model),class_id=0,provider='context_safe')
        calls=[]
        def runner(args):
            calls.append(args)
            self.assertTrue(str(args[1]).endswith('timeline_track.py'));self.assertIn('--cuts',args)
            Path(args[-1]).write_bytes((self.p/'masks.json').read_bytes())
        q=run(self.p,self.intent,c,self.p/'combined',runner)
        self.assertEqual(len(calls),1)
        self.assertEqual(q['sequence_executions'],1)
        self.assertEqual(q['dispatch'][0]['state'],'executed')
        self.assertEqual(q['dispatch'][-1]['state'],'deferred_authorization')
    def test_explicit_cut_receipt(self):
        v=copy.deepcopy(self.intent);v['continuous']=[];v['cuts']=[1]
        c=copy.deepcopy(self.config);c['authorize']=[];c['imports'].pop('depth')
        with self.assertRaisesRegex(ValueError,'tracking cut receipt mismatch'):run(self.p,v,c,self.p/'missingcut')
        f=self.p/'masks.json';m=json.loads(f.read_text());m['provider_audit']=dict(explicit_cuts=[1]);f.write_text(json.dumps(m))
        q=run(self.p,v,c,self.p/'cutmatched')
        self.assertEqual(q['state'],'review_ready')
        with self.assertRaisesRegex(ValueError,'tracking cut receipt mismatch'):run(self.p,self.intent,c,self.p/'undeclaredcut')
    def test_tampered_bundle(self):
        p=self.p/'frames.rgb';x=bytearray(p.read_bytes());x[0]^=1;p.write_bytes(x)
        with self.assertRaisesRegex(ValueError,'raster identity'):run(self.p,self.intent,self.config,self.p/'bad')
if __name__=='__main__':unittest.main()
