"""Actual ONNX CPU execution with synthetic six-way gain graph, NOT semantic quality."""
import hashlib,json,math,pathlib,struct,subprocess,tempfile,wave,sys
import onnx,numpy as np
from onnx import helper as h,TensorProto as T,numpy_helper
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def run():
    ext='.exe' if sys.platform=='win32' else ''
    exe=(P('target/release')/('douno-studio'+ext)).resolve()
    provider=(P('providers/audio-semantic/target/release')/('edit-semantic-audio'+ext)).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);model=d/'fixture.onnx';n=343980
        weights=np.array([.05,.1,.15,.2,.22,.28],np.float32).reshape(1,6,1,1)
        graph=h.make_graph([h.make_node('Unsqueeze',['mix','axis'],['expanded']),h.make_node('Mul',['expanded','weights'],['stems'])],'synthetic_gain',[h.make_tensor_value_info('mix',T.FLOAT,[1,2,n])],[h.make_tensor_value_info('stems',T.FLOAT,[1,6,2,n])],[numpy_helper.from_array(np.array([1],np.int64),'axis'),numpy_helper.from_array(weights,'weights')])
        onnx.save(h.make_model(graph,opset_imports=[h.make_opsetid('',17)],ir_version=8),model)
        source=d/'source.wav';count=48000*9+17
        t=np.arange(count)/48000;pcm=np.stack([.3*np.sin(2*np.pi*440*t),-.2*np.sin(2*np.pi*713*t)],axis=1);q=np.round(pcm*32768).astype('<i2')
        with wave.open(str(source),'wb') as w:w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(q.tobytes())
        out=d/'stems';args=[str(exe),'audio-separate-semantic',str(source),sha(source),str(provider),sha(provider),str(model),sha(model),str(out)]
        subprocess.run(args,check=True);r=json.loads((out/'receipt.json').read_text());assert r['samples_per_channel']==count and r['inference']['chunks']>=2 and not r['semantic_quality_certified']
        stems=[]
        for s in r['stems']:
            p=out/s['file'];assert sha(p)==s['sha256'];stems.append(np.frombuffer(p.read_bytes()[56:],dtype='<f4').reshape(-1,2))
        original=q.astype(np.float64)/32768;err=float(np.max(np.abs(np.sum(np.stack(stems).astype(np.float64),axis=0)-original)));assert err<=1e-5
        errors=[float(np.sqrt(np.mean((s[2048:-2048]-original[2048:-2048]*float(w))**2))) for s,w in zip(stems[:6],weights.flatten())];assert max(errors)<.001
        raw=d/'remix.raw';subprocess.run([str(exe),'audio-graph',str(out/'audio-graph.json'),str(raw),'0',str(count)],check=True);assert np.max(np.abs(np.fromfile(raw,dtype='<f4').reshape(-1,2)-original))<=1e-5
        args[-2]='0'*64;args[-1]=str(d/'reject');assert subprocess.run(args,capture_output=True).returncode!=0 and not (d/'reject').exists()
        result=dict(scope='synthetic gain graph; real ORT inference, not trained instrument model',reconstruction_error=err,per_stem_gain_rmse=errors,receipt=r);P('e14-semantic-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
if __name__=='__main__':run()
