"""R5 cooperative evidence regression; independent analytic fixtures."""
import copy,json,sys,unittest
from pathlib import Path
import scene_composition_r1_test as fixture
from scene_composition_r1 import run as correlate,attach_depth
from scene_composition_r3 import geometry_rows
from scene_composition_r3_test import intent
from trojan_dispatch_r4 import run,filehash

class R5(unittest.TestCase):
    def setUp(self):
        self.f=fixture.Contract();self.f.setUp();self.full=self.f.execute();self.p=self.f.p
        self.base=correlate(self.p,self.p/'masks.json')
    def tearDown(self):self.f.tearDown()
    def test_depth_attachment_exact_parity(self):
        v=attach_depth(self.base,self.p/'depth.json')
        self.assertEqual(v['frames'],self.full['frames'])
        self.assertEqual(v['depth_report_sha256'],self.full['depth_report_sha256'])
        self.assertEqual(v['audit']['depth_pairs'],self.full['audit']['depth_pairs'])
        self.assertEqual(v['audit']['depth_attachment_reused_surfaces'],4)
        self.assertEqual(v['audit']['depth_attachment_new_descriptor_computations'],0)
        self.assertEqual(v['audit']['descriptor_computations'],self.base['audit']['descriptor_computations'])
        self.assertIsNone(self.base['depth_report_sha256'])
        print(json.dumps(dict(surface_receipts_reused=4,new_descriptors=0,full_recompute_frame_parity=True)))
    def test_quantile_order_and_unclipped_values(self):
        d=copy.deepcopy(self.f.d)
        for f in d['frames']:
            f['objects'][0].update(q10=1.1,q90=1.3)
            f['relations'][0]['margin']=.9
        p=self.p/'newdepth.json';p.write_text(json.dumps(d))
        self.assertEqual(attach_depth(self.base,p)['audit']['depth_pairs'],2)
        d['frames'][0]['objects'][0]['q90']=.9;p.write_text(json.dumps(d))
        with self.assertRaisesRegex(ValueError,'depth quantile order'):attach_depth(self.base,p)
    def test_invalid_map_digest(self):
        d=copy.deepcopy(self.f.d);d['frames'][0]['map_sha256']='wrong'
        p=self.p/'bad-depth.json';p.write_text(json.dumps(d))
        with self.assertRaisesRegex(ValueError,'depth map digest'):attach_depth(self.base,p)
    def geometry(self):
        r=self.full;poly=[[1,1],[6,1],[6,14],[1,14]]
        return dict(applied=False,source_sha256=r['source_sha256'],association=r['association'],grid=r['grid'],mask_report_sha256=r['mask_report_sha256'],track=1,anchor_frame=0,frames=[dict(frame=i,raster_sha256=f['raster_sha256'],state='explicit_anchor' if i==0 else 'exact_reuse',polygon_px=copy.deepcopy(poly)) for i,f in enumerate(r['frames'])])
    def test_geometry_anchor_mask_and_cut(self):
        g=self.geometry();self.assertTrue(geometry_rows(g,self.full)[1]['candidate'])
        with self.assertRaisesRegex(ValueError,'geometry identity or cut barrier'):geometry_rows(g,self.full,[1])
        r=copy.deepcopy(self.full);r['frames'][1]['measured_objects'][0]['mask_sha256']='0'*64
        with self.assertRaisesRegex(ValueError,'geometry exact reuse mismatch'):geometry_rows(g,r)
        g['frames'][1]['polygon_px'][0][0]=2
        with self.assertRaisesRegex(ValueError,'geometry exact reuse mismatch'):geometry_rows(g,self.full)
        g=self.geometry();g['frames'][0]['state']='exact_reuse'
        with self.assertRaisesRegex(ValueError,'geometry explicit anchor'):geometry_rows(g,self.full)
    def test_dispatch_new_depth_incrementally(self):
        weights=self.p/'weights';weights.write_bytes(b'fixture')
        cfg=dict(exe=sys.executable,authorize=['depth'],sequence_budget=1,association='partition_parallel',imports={'recognition_masks':str(self.p/'masks.json')},tracking=None,depth=dict(repo=str(self.p),revision='1'*40,weights=str(weights),sha=filehash(weights)),geometry=None,av=None)
        calls=[]
        def runner(args):
            calls.append(args);self.assertTrue(str(args[1]).endswith('scene_depth_r1.py'))
            Path(args[-1]).write_bytes((self.p/'depth.json').read_bytes())
        q=run(self.p,intent(),cfg,self.p/'dispatch',runner)
        self.assertEqual(len(calls),1)
        self.assertEqual(q['sequence_executions'],1)
        v=json.loads((self.p/'dispatch'/'review.json').read_text())
        self.assertEqual(v['audit']['depth_attachment_reused_surfaces'],4)
        self.assertEqual(v['audit']['depth_attachment_new_descriptor_computations'],0)
        self.assertEqual(v['audit']['depth_pairs'],2)
        self.assertEqual(v['frames'][0]['provider_plan']['depth']['state'],'imported')
if __name__=='__main__':unittest.main()
