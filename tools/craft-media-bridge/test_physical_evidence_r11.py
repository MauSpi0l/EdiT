"""Synthetic unit tests only; never emitted as hardware evidence."""
import unittest, tempfile, pathlib, wave, json, csv, math
import physical_evidence_r11 as e
from hdr_meter_patches import rgb_input

def native(frame):
    return dict(frame=str(frame),pid="123",qpc_hz="10000000",qpc_begin=str(1000000+frame*333333),qpc_end=str(1001000+frame*333333),present_count=str(frame+1),resident="1",dispatches_total=str((frame+1)*3),adapter_luid="00000000:00000001",adapter_vendor="32902",adapter_device="1",monitor_token="token",bits_per_color="10",hdr_color_space="12")
def pm(frame):
    return dict(ProcessID="123",SwapChainAddress="0x123",Application="edit-hdr-presenter.exe",QPCTime=str(1000010+frame*333333),Dropped="0",msUntilDisplayed="10",EtwEventsLost="0",EtwBuffersLost="0",OverflowedPresents="0")
def colors():
    return [dict(patch=k,target_nits=n,target_x=x,target_y=y,measured_nits=n,measured_x=x,measured_y=y) for k,(n,x,y) in e.patch_targets().items()]
class GateTests(unittest.TestCase):
    def test_strict_join(self):
        d,v=e.join_present([native(i) for i in range(4)],[pm(i) for i in range(4)])
        self.assertEqual(len(d),4);self.assertEqual(v["etw_dropped"],0)
        self.assertEqual(d[0]["displayed_ns"],110001000)
        for field,value in (("QPCTime","1"),("EtwEventsLost","1"),("Dropped","NA")):
            p=[pm(i) for i in range(4)];p[1][field]=value
            with self.assertRaises(ValueError):e.join_present([native(i) for i in range(4)],p)
        p=[pm(i) for i in range(4)];p[1]["Dropped"]="1";d,v=e.join_present([native(i) for i in range(4)],p)
        self.assertEqual([r["frame"] for r in d],[0,2,3])
    def test_color(self):
        self.assertTrue(e.color_gate(colors())["pass"])
        rows=colors();rows[0]["measured_nits"]=50
        self.assertFalse(e.color_gate(rows)["pass"])
        rows=colors();rows[0]["target_x"]=.4
        with self.assertRaises(ValueError):e.color_gate(rows)
        for n,x,y in e.patch_targets().values():
            p=rgb_input(n,x,y)
            self.assertTrue(all(math.isfinite(v) and 0<=v<=1 for v in p))
            # Independent forward Rec.2020 matrix and production shoulder.
            r,g,b=(v*10000 for v in p[:3]);Y=.2627*r+.678*g+.0593*b
            mapped=Y if Y<=400 else 400+600*(Y-400)/(600+Y-400)
            scale=min(mapped/Y,1000/max(r,g,b))
            r,g,b=(v*scale for v in (r,g,b))
            X=.636958048*r+.144616904*g+.168880975*b
            Y=.262700212*r+.677998072*g+.059301716*b
            Z=.028072693*g+1.060985058*b
            self.assertLess(abs(Y-n),.005)
            self.assertLess(abs(X/(X+Y+Z)-x),.00001)
            self.assertLess(abs(Y/(X+Y+Z)-y),.00001)
        with self.assertRaises(ValueError):rgb_input(100,.680,.320)
    def test_expected_extent_and_tail_loss(self):
        meta=dict(evidence_kind="physical_capture",head_sha="a"*40,driver="test",adapter_name="test",monitor_id="test",meter_id="test",meter_calibration_id="test",audio_endpoint_id="test",presentmon_version="test",adapter_kind="integrated_gpu",adapter_luid="l",monitor_token="m",audio_endpoint_token="a",fps_num=30,fps_den=1,expected_frames=18000)
        d=[dict(frame=i,displayed_ns=i*1_000_000_000//30,audio_media_ns=i*1_000_000_000//30,present_to_display_ms=10) for i in range(18000)]
        v=dict(adapter_luid="l",monitor_token="m",dispatches=100)
        a=dict(endpoint_token="a",audio_discontinuities=0)
        self.assertEqual(e.evaluate(meta,d,v,a,e.color_gate(colors()))["status"],"PASS_EVIDENCE_THRESHOLDS")
        self.assertEqual(e.evaluate(meta,d[:-50],v,a,e.color_gate(colors()))["status"],"FAIL_EVIDENCE_THRESHOLDS")
    def test_audio_correlator_on_synthetic_packets_only(self):
        import numpy as np
        with tempfile.TemporaryDirectory() as tmp:
            root=pathlib.Path(tmp);rng=np.random.default_rng(4);n=48000
            reference=rng.integers(-2048,2049,n,dtype=np.int16)
            with wave.open(str(root/"reference.wav"),"wb") as w:
                w.setparams((2,2,n,0,"NONE","not compressed"));w.writeframes(np.repeat(reference[:,None],2,axis=1).astype("<i2").tobytes())
            lead=9600;raw=np.concatenate((np.zeros(lead,dtype=np.int16),reference,np.zeros(4800,dtype=np.int16)))
            raw.astype("<i2").tofile(root/"audio.raw")
            (root/"format.json").write_text(json.dumps(dict(sample_rate=n,channels=1,sample_format="s16le",qpc_units="100ns",endpoint_token="synthetic")))
            (root/"complete.json").write_text(json.dumps(dict(frames=len(raw),timestamp_errors=0,discontinuities=0)))
            with (root/"packets.csv").open("w",newline="") as f:
                w=csv.writer(f);w.writerow(["offset_frames","frames","device_position","qpc_100ns","flags"])
                for i in range(0,len(raw),480):w.writerow([i,min(480,len(raw)-i),i,10000000+i*10000000//n,0])
            displayed=[dict(frame=i,displayed_ns=1_200_000_000+i*1_000_000_000//30) for i in range(30)]
            a=e.align_audio(root,root/"reference.wav",displayed)
            self.assertEqual(a["audio_discontinuities"],0)
            self.assertLess(max(abs(x["audio_media_ns"]-x["frame"]*1_000_000_000//30) for x in displayed),1000)
if __name__=="__main__":unittest.main()
