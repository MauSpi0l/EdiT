"""Fixed analytic evidence-correlation contract; not aesthetic accuracy."""
import json,tempfile,unittest
from pathlib import Path
from scene_composition_r1 import run,sha
class Contract(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.p=Path(self.tmp.name)
        self.w=self.h=16;raw=bytes([128])*16*16*3;h=sha(raw)
        self.m=dict(source_sha256='a'*64,width=16,height=16,raster_sha256=[h,h],ranked_regions=[[[0,0,.5,1],[.5,0,.5,1]]]*2)
        (self.p/'frames.rgb').write_bytes(raw*2)
        masks=[[[y*16,8] for y in range(16)],[[y*16+8,8] for y in range(16)]]
        self.r=dict(self.m,association='partition_parallel',applied=False,frames=[dict(frame=i,items=[dict(id=j+1,measured_index=j,mask_runs=masks[j],state='semantic_anchor',uncertainty=0.) for j in range(2)]) for i in range(2)],measured=[dict(frame=i,observations=[dict(id=j+1,detection_index=j) for j in range(2)]) for i in range(2)])
        hashes=[sha(bytes([1]*8+[0]*8)*16),sha(bytes([0]*8+[1]*8)*16)]
        self.d=dict(source_sha256=self.m['source_sha256'],association=self.r['association'],applied=False,convention='relative_inverse_depth_larger_nearer; synthetic',frames=[dict(frame=i,raster_sha256=h,map_sha256='b'*64,objects=[dict(id=j+1,measured_index=j,mask_sha256=hashes[j],state='relative_inverse_depth',q10=.8 if j==0 else .1,q90=.9 if j==0 else .2) for j in range(2)],relations=[dict(a=1,b=2,nearer=1,margin=.6,state='separated_relative_depth')]) for i in range(2)])
    def tearDown(self):self.tmp.cleanup()
    def execute(self,depth=True):
        for name,v in [('manifest',self.m),('masks',self.r),('depth',self.d)]:(self.p/(name+'.json')).write_text(json.dumps(v))
        return run(self.p,self.p/'masks.json',self.p/'depth.json' if depth else None)
    def test_analytic_geometry_and_reuse(self):
        o=self.execute();f=o['frames'][0];a=o['audit']
        self.assertEqual(f['original_ranked_regions'],self.m['ranked_regions'][0])
        self.assertEqual(f['measured_objects'][0]['centroid'],[.25,.5])
        self.assertEqual(f['measured_objects'][0]['area_fraction'],.5)
        self.assertEqual(f['region_correlations'][0]['matches'],[dict(id=1,bbox_iou=1.)])
        self.assertEqual(f['relative_depth_relations'][0]['nearer'],1)
        self.assertEqual(f['unassigned_pixel_fraction'],0.)
        self.assertEqual((a['descriptor_computations'],a['descriptor_reuses'],a['depth_pairs']),(2,2,2))
        self.assertFalse(o['applied'])
        self.assertEqual(sum(a[k] for k in ('new_detector_calls','new_segmentation_calls','new_depth_calls')),0)
        print(json.dumps(a))
    def test_no_depth_or_unmeasured(self):
        self.r['frames'][0]['items'][0]['measured_index']=None
        f=self.execute(False)['frames'][0]
        self.assertEqual(len(f['measured_objects']),1);self.assertEqual(f['relative_depth_relations'],[])
    def test_tampered_depth(self):
        self.d['frames'][0]['objects'][0]['mask_sha256']='0'*64
        with self.assertRaisesRegex(ValueError,'depth mask mismatch'):self.execute()
    def test_inverted_order(self):
        self.d['frames'][0]['relations'][0]['nearer']=2
        with self.assertRaisesRegex(ValueError,'depth order mismatch'):self.execute()
    def test_overlapping_ownership(self):
        self.r['frames'][0]['items'][1]['mask_runs']=[[0,8]]
        with self.assertRaisesRegex(ValueError,'overlap ownership'):self.execute()
    def test_raster_tamper(self):
        raw=self.p/'frames.rgb';b=bytearray(raw.read_bytes());b[0]^=1;raw.write_bytes(b)
        with self.assertRaisesRegex(ValueError,'raster digest'):self.execute()
if __name__=='__main__':unittest.main()
