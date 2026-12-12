"""Actual CLI, controlled spatial speech-like sources and known room, no blind claim."""
import hashlib,json,pathlib,subprocess,tempfile,wave,time,sys
import numpy as np
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def wav(p,x):
    q=np.rint(x*32768).astype('<i2')
    with wave.open(str(p),'wb') as w:w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(q.tobytes())
    return q.astype(np.float64)/32768
def snr(x,y):return float(10*np.log10(max(1e-30,np.sum(y*y))/max(1e-30,np.sum((x-y)**2))))
def load(p):return np.frombuffer(p.read_bytes()[56:],dtype='<f4').reshape(-1,2).astype(np.float64)
def run():
    exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
    n=48000*5+37;t=np.arange(n)/48000
    a=.15*np.sin(2*np.pi*170*t+.4*np.sin(2*np.pi*3*t))*(.6+.4*np.sin(2*np.pi*2*t));a*=((t<1)|(t>=2))
    b=.12*np.sin(2*np.pi*271*t+.3*np.sin(2*np.pi*5*t))*(.6+.4*np.sin(2*np.pi*3*t));b*=t>=1
    x=np.stack([a,.3*a],axis=1);z=np.stack([.2*b,b],axis=1);z[t<1]=0;x[(t>=1)&(t<2)]=0
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);src=d/'mix.wav';orig=wav(src,x+z);cfg=d/'config.json'
        cfg.write_text(json.dumps(dict(mode='spatial',target_start=0,target_end=48000,other_start=48000,other_end=96000)))
        out=d/'spatial';args=[str(exe),'dialogue-acoustic',str(src),sha(src),str(cfg),str(out)];start=time.perf_counter();subprocess.run(args,check=True);elapsed=time.perf_counter()-start
        y=load(out/'target.wav');v=load(out/'other.wav');r=load(out/'unresolved.wav');err=float(np.max(np.abs(y+v+r-orig)));assert err<=1e-5
        before=snr(orig[96000:],x[96000:]);after=snr(y[96000:],x[96000:]);assert after-before>=20
        report=json.loads((out/'receipt.json').read_text());assert report['samples_per_channel']==n
        # Same spatial vector cannot identify separate voices.
        mono=d/'mono.wav';wav(mono,np.stack([a+b,a+b],axis=1));bad=[str(exe),'dialogue-acoustic',str(mono),sha(mono),str(cfg),str(d/'reject')];assert subprocess.run(bad,capture_output=True).returncode!=0
        clean=x+z;taps=[dict(delay_samples=960,gain=.28),dict(delay_samples=2112,gain=-.18),dict(delay_samples=4560,gain=.12)];wet=clean.copy()
        for tap in taps:k=tap['delay_samples'];wet[k:]+=tap['gain']*clean[:-k]
        src2=d/'room.wav';wetq=wav(src2,wet);cfg.write_text(json.dumps(dict(mode='known_room',reflections=taps)));out2=d/'room'
        subprocess.run([str(exe),'dialogue-acoustic',str(src2),sha(src2),str(cfg),str(out2)],check=True);dry=load(out2/'dialogue.wav');room_res=load(out2/'removed.wav');re=float(np.max(np.abs(dry+room_res-wetq)));assert re<=1e-5
        rb=snr(wetq,clean);ra=snr(dry,clean);assert ra-rb>=20
        result=dict(scope='controlled synthetic instantaneous stereo and known multipath; not blind or real speech',spatial_snr_before=before,spatial_snr_after=after,spatial_reconstruction=err,spatial_seconds=elapsed,room_snr_before=rb,room_snr_after=ra,room_reconstruction=re,spatial_receipt=report,room_receipt=json.loads((out2/'receipt.json').read_text()));P('e15-acoustic-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
if __name__=='__main__':run()
