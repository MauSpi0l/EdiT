"""Pinned trained model execution, synthetic music-like references only.
No user audio, no runtime download, no semantic superiority claim."""
import hashlib,json,math,pathlib,subprocess,tempfile,wave,urllib.request,time
import numpy as np
P=pathlib.Path
SHA="48f8e84945579f8ab340e083339e9221e03785dbe733a52c388200b6d3ca779a"
URL="https://huggingface.co/adowu/htdemucs-6s-onnx/resolve/d838938/htdemucs_6s.onnx"
def sha(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def sisdr(x,y):
    x=x.astype(np.float64).ravel();y=y.astype(np.float64).ravel();a=np.dot(x,y)/max(1e-30,np.dot(y,y))
    return float(10*np.log10(max(1e-30,np.dot(a*y,a*y))/max(1e-30,np.dot(x-a*y,x-a*y))))
def run():
    exe=P('target/release/douno-studio').resolve();provider=P('providers/audio-semantic/target/release/edit-semantic-audio').resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);model=d/'model.onnx'
        with urllib.request.urlopen(URL,timeout=90) as response,model.open('wb') as f:
            size=0
            while True:
                b=response.read(1024*1024)
                if not b:break
                size+=len(b);assert size<=512*1024*1024;f.write(b)
        assert sha(model)==SHA,'trained weights identity mismatch'
        n=48000*8+17;t=np.arange(n)/48000;rng=np.random.default_rng(142)
        beat=t%0.5;bar=t%2;note=np.floor(t*2).astype(int)
        drums=.08*np.exp(-beat*28)*rng.normal(size=n)+.12*np.exp(-beat*16)*np.sin(2*np.pi*(65*beat+2*(1-np.exp(-beat*25))))
        bass=.10*np.sin(2*np.pi*82.4*t)*(0.3+0.7*np.exp(-beat*3))
        other=.04*(np.sin(2*np.pi*523.25*t)+.5*np.sin(2*np.pi*659.25*t))
        phase=2*np.pi*196*t+.6*np.sin(2*np.pi*5*t)
        vocals=.065*sum(np.sin(k*phase)/k*np.exp(-((196*k-900)/800)**2) for k in range(1,10))*(.6+.4*np.sin(2*np.pi*.7*t))
        guitar=.045*np.exp(-beat*6)*sum(np.sin(2*np.pi*110*k*t)/k for k in range(1,7))
        piano=.045*np.exp(-bar*2)*sum(np.sin(2*np.pi*261.63*k*t)/k for k in range(1,7))
        labels=['drums','bass','other','vocals','guitar','piano'];refs=np.stack([np.stack([x,x*g],axis=1) for x,g in zip([drums,bass,other,vocals,guitar,piano],[.9,.95,.5,1.,.7,.8])])
        mix=refs.sum(axis=0);scale=min(1.,.8/np.max(np.abs(mix)));refs*=scale;q=np.round(mix*scale*32768).astype('<i2')
        source=d/'music_like.wav'
        with wave.open(str(source),'wb') as w:w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(q.tobytes())
        out=d/'stems';start=time.perf_counter()
        subprocess.run([str(exe),'audio-separate-semantic',str(source),sha(source),str(provider),sha(provider),str(model),SHA,str(out)],check=True)
        elapsed=time.perf_counter()-start;r=json.loads((out/'receipt.json').read_text());assert r['samples_per_channel']==n and r['model_sha256']==SHA and r['inference']['chunks']>=2
        y=np.stack([np.frombuffer((out/s['file']).read_bytes()[56:],dtype='<f4').reshape(-1,2) for s in r['stems']]);x=q.astype(np.float64)/32768
        err=float(np.max(np.abs(y.astype(np.float64).sum(axis=0)-x)));assert err<=1e-5
        scores={k:{'si_sdr_db':sisdr(y[i],refs[i]),'mixture_si_sdr_db':sisdr(x,refs[i]),'rms':float(np.sqrt(np.mean(y[i]**2)))} for i,k in enumerate(labels)}
        result=dict(scope='actual pinned HTDemucs 6s CPU smoke; synthetic music-like references, not human voices or real instruments; no semantic pass threshold',model_sha256=SHA,reconstruction_max_error=err,process_seconds=elapsed,realtime_factor=elapsed/(n/48000),scores=scores,receipt=r)
        P('e14-trained-model-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
if __name__=='__main__':run()
