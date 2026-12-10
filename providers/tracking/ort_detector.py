"""Optional ONNX Runtime CPU backend; same verified weights and decode as R21.
MIT upstream, pinned benchmark package, not a mandatory dependency."""
import hashlib,time
from pathlib import Path
from spatial_bootstrap import spatial_path
spatial_path()
from yolox_provider import preprocess,decode,sha
class OrtDetector:
    def __init__(self,path,expected,variant='nano',threads=2):
        import onnxruntime as ort
        if variant not in ('nano','tiny') or threads not in (1,2,4):raise ValueError('backend budget')
        p=Path(path)
        if p.stat().st_size>32*1024*1024 or sha(p)!=expected:raise ValueError('model identity')
        raw=p.read_bytes()
        if hashlib.sha256(raw).hexdigest()!=expected:raise ValueError('model changed')
        opt=ort.SessionOptions();opt.intra_op_num_threads=threads;opt.inter_op_num_threads=1
        opt.execution_mode=ort.ExecutionMode.ORT_SEQUENTIAL;opt.graph_optimization_level=ort.GraphOptimizationLevel.ORT_ENABLE_ALL
        opt.add_session_config_entry('session.intra_op.allow_spinning','0')
        self.session=ort.InferenceSession(raw,sess_options=opt,providers=['CPUExecutionProvider'])
        inp=self.session.get_inputs();out=self.session.get_outputs()
        if len(inp)!=1 or len(out)!=1 or inp[0].shape!=[1,3,416,416]:raise ValueError('model contract')
        self.name=inp[0].name;self.output=out[0].name;self.digest=expected;self.variant=variant;self.threads=threads
    def detect(self,rgb,pixel_sha=None,threshold=.25):
        if not .10<=threshold<=1.:raise ValueError('threshold')
        t=time.perf_counter();x,r=preprocess(rgb);h,w=rgb.shape[:2]
        digest=hashlib.sha256(rgb.tobytes()).hexdigest()
        if pixel_sha is not None and digest!=pixel_sha:raise ValueError('pixel identity')
        y=self.session.run([self.output],{self.name:x})[0];d=decode(y,w,h,r,threshold)
        return dict(provider='yolox_'+self.variant,backend='ort_cpu',threads=self.threads,model_sha256=self.digest,pixel_sha256=digest,grid=[w,h],regions=d,ms=(time.perf_counter()-t)*1000)
