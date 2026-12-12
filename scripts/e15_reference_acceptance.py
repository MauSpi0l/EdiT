"""Known aligned music fixture, no blind semantic claim."""
import hashlib,json,pathlib,subprocess,tempfile,time,wave,sys
import numpy as np
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def wav(p,x):
    q=np.rint(x*32768).astype('<i2')
    with wave.open(str(p),'wb') as w:w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(q.tobytes())
    return q.astype(np.float64)/32768
def snr(x,y):return float(10*np.log10(np.sum(y*y)/max(1e-30,np.sum((x-y)**2))))
def run():
    exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
    n=48000*6+17;t=np.arange(n)/48000;rng=np.random.default_rng(151)
    speech=(t>=2)*(.12*np.sin(2*np.pi*190*t+.4*np.sin(2*np.pi*4*t))+.07*np.sin(2*np.pi*760*t))*(.6+.4*np.sin(2*np.pi*2*t))
    music=(.1*np.sin(2*np.pi*330*t)+.06*np.sin(2*np.pi*510*t))*((t<1)|(t>=2))
    music=np.stack([music,.8*music],axis=1);clean=np.stack([speech,.9*speech],axis=1);noise=rng.normal(0,.025,(n,2))*(t>=1)[:,None]
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);ref=d/'reference.wav';refpcm=wav(ref,music);source=d/'mix.wav';x=wav(source,clean+noise+refpcm*np.array([.7,.85]))
        config=d/'config.json';cfg=dict(noise_start=48000,noise_end=96000,reduction_db=18,calibration_start=0,calibration_end=48000);config.write_text(json.dumps(cfg))
        out=d/'out';args=[str(exe),'dialogue-reference',str(source),sha(source),str(ref),sha(ref),str(config),str(out)]
        t0=time.perf_counter();subprocess.run(args,check=True);elapsed=time.perf_counter()-t0;r=json.loads((out/'receipt.json').read_text())
        y=np.frombuffer((out/'dialogue.wav').read_bytes()[56:],dtype='<f4').reshape(-1,2);res=np.frombuffer((out/'removed.wav').read_bytes()[56:],dtype='<f4').reshape(-1,2)
        assert y.shape==x.shape and r['samples_per_channel']==n and not r['applied']
        err=float(np.max(np.abs(y.astype(np.float64)+res-x)));assert err<=1e-5
        idx=slice(96000,None);before=snr(x[idx],clean[idx]);after=snr(y[idx],clean[idx]);assert after>before+5
        cfg['calibration_start']=96000;cfg['calibration_end']=144000;config.write_text(json.dumps(cfg));args[-1]=str(d/'reject');assert subprocess.run(args,capture_output=True).returncode!=0 and not (d/'reject').exists()
        result=dict(scope='synthetic calibrated noise and known aligned music reference; not semantic speech',snr_before_db=before,snr_after_db=after,reconstruction_error=err,seconds=elapsed,realtime_factor=elapsed/(n/48000),receipt=r);P('e15-reference-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
if __name__=='__main__':run()
