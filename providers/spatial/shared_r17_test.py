import hashlib,unittest
from unittest.mock import patch
import numpy as np
from shared_composition_r17 import verify_bundle,compose
from selective_r17 import select
class Tests(unittest.TestCase):
    def test_shared_identity(self):
        raw=bytes(16*16*3);digest=hashlib.sha256(raw).hexdigest()
        r=dict(frame=0,grid=[16,16],shared_offset=0,shared_length=len(raw),source_sha256='s',rank_mode='sandwich_r13',analysis_raster_sha256=digest)
        report=dict(shared_raster=dict(format='rgb24-packed-low-v1',bytes=len(raw),sha256=digest,unique_planes=1),frames=[r,dict(r,frame=1,reused_from_frame=0)],decoded_frames=2,source_sha256='s',analysis_cache_hits=1)
        out=verify_bundle(report,raw,[0,1]);self.assertFalse(out[0][1].flags.writeable)
        self.assertTrue(np.shares_memory(out[0][1],out[1][1]))
        for bad in (raw[:-1],bytes([1])+raw[1:]):
            with self.assertRaises(ValueError):verify_bundle(report,bad,[0,1])
    def test_protected_recovery(self):
        rgb=np.zeros((32,32,3),np.uint8);a=dict(bbox=[.1,.1,.2,.2]);b=dict(bbox=[.6,.6,.2,.2])
        old=select(rgb,[a],[b]);new=select(rgb,[a],[b],recovery=True)
        self.assertEqual(old['selection'],new['selection'])
    def test_exact_cache_mask_scope(self):
        rgb=np.zeros((32,32,3),np.uint8);a=dict(bbox=[.1,.1,.2,.2]);b=dict(bbox=[.6,.6,.2,.2])
        report=dict(source_sha256='s',decoded_frames=2,shared_raster=dict(unique_planes=1))
        r=dict(frame=0,shared_offset=0,shared_length=3072,ranked_regions=[a,b])
        selected=dict(selection=dict(primary=a,regions=[a,b]),applied=False)
        with patch('shared_composition_r17.load_shared',return_value=(report,[(r,rgb),(dict(r,frame=1),rgb)],1.)),patch('shared_composition_r17.select',return_value=selected) as pick,patch('shared_composition_r17.primary',return_value={'proposals':[]}),patch('intent_resolution.segment_targeted',return_value={'masks':[]}) as segment:
            out=compose('exe','source',[0,1],sam=object(),mask_scope='primary')
            self.assertEqual(pick.call_count,1);self.assertEqual(segment.call_count,1)
            self.assertEqual(segment.call_args.args[1]['regions'],[a])
            self.assertTrue(out['frames'][1]['reused_exact'])
if __name__=='__main__':unittest.main()
