"""Synthetic contract tests only, not physical measurements."""
import unittest,copy
from e13_playback_gate import validate_session
class Test(unittest.TestCase):
    def fixture(self):
        m=dict(head_sha='a'*40,width=1920,height=1080,fps_num=60,fps_den=1,revision=1,document_sha256='b'*64,expected_frames=36000)
        n=[dict(width=1920,height=1080,swapchain_format=24)]*36000
        f=dict(width=1920,height=1080,rate=dict(num=60,den=1),video=dict(samples=36000,p99_upper_us=16500,over_budget=10),present_ack=dict(samples=36000))
        s=dict(scope='dxgi_present_ack_not_physical',revision=1,document_sha256='b'*64,requested_route='d3d11_mf_unified',requested_frames=36000,presented_frames=36000,dropped_frames=0,rebuffer_events=0,backend=dict(e13_full_generation=f,prepared_frames=36000,present_acknowledgements=36000,device_recovery_skips=0,expired_present_tickets=0,last_video=dict(active_route='d3d11_mf_unified')))
        return m,n,s
    def test_budget(self):
        m,n,s=self.fixture();self.assertTrue(all(validate_session(m,n,s,'a'*40)['checks'].values()))
        s['backend']['e13_full_generation']['video']['p99_upper_us']=16700
        self.assertFalse(validate_session(m,n,s,'a'*40)['checks']['video_preparation_p99'])
    def test_wrong_geometry_and_incomplete(self):
        m,n,s=self.fixture();n[0]=dict(width=3840,height=2160,swapchain_format=24)
        with self.assertRaises(ValueError):validate_session(m,n,s,'a'*40)
        m,n,s=self.fixture();s['backend']['prepared_frames']-=1
        with self.assertRaises(ValueError):validate_session(m,n,s,'a'*40)
        m,n,s=self.fixture()
        with self.assertRaises(ValueError):validate_session(m,n,s,'c'*40)
if __name__=='__main__':unittest.main()
