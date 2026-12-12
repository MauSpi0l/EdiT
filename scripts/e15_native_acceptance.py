"""Actual CLI test. Synthetic tones everywhere; eSpeak synthetic speech on Linux.
No human intelligibility or blind speaker separation claim."""
import hashlib,json,math,pathlib,subprocess,tempfile,wave,time,sys
import numpy as np
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def wav(p,x):
    q=np.round(np.clip(x,-.999,.999)*32768).astype('<i2')
    with wave.open(str(p),'wb') as w:w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(q.tobytes())
    return q.astype(np.float64)/32768
def sisdr(x,y):
    x=x.ravel();y=y.ravel();a=np.dot(x,y)/max(1e-30,np.dot(y,y))
    return float(10*np.log10(max(1e-30,np.dot(a*y,a*y))/max(1e-30,np.dot(x-a*y,x-a*y))))
def run():
    exe=P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio');exe=exe.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);rng=np.random.default_rng(151);n=48000*5+37;t=np.arange(n)/48000
        tone=.16*np.sin(2*np.pi*440*t)+.06*np.sin(2*np.pi*880*t)
        clean=np.stack([tone,-tone*.8],axis=1)
        fixtures=[('tone',clean)]
        if sys.platform!='win32':
            speech=d/'speech.wav';subprocess.run(['espeak-ng','-s','145','-w',str(speech),'The sound editor preserves the original recording. Clear dialogue improves the understanding of a scene.'],check=True)
            pcm=np.frombuffer(subprocess.check_output(['ffmpeg','-v','error','-i',str(speech),'-ar','48000','-ac','1','-f','f32le','-']),dtype='<f4').astype(np.float64);pcm*=.3/max(1e-9,np.max(np.abs(pcm)));fixtures.append(('espeak',np.stack([pcm,pcm*.8],axis=1)))
        records=[]
        for label,x in fixtures:
            for echo in (False,True):
                delay=960;g=.35
                noisy=x+rng.normal(0,.025,x.shape);cal=rng.normal(0,.025,(48000,2))
                if echo:noisy[delay:]+=g*noisy[:-delay].copy();cal[delay:]+=g*cal[:-delay].copy()
                inp=d/'mix.wav';nz=d/'noise.wav';mix=wav(inp,noisy);wav(nz,cal)
                config=d/'config.json';config.write_text(json.dumps(dict(reduction_db=16,echo=dict(delay_samples=delay,gain=g) if echo else None)))
                out=d/f'{label}-{echo}';start=time.perf_counter();args=[str(exe),'dialogue-restore',str(inp),sha(inp),str(nz),sha(nz),str(config),str(out)];subprocess.run(args,check=True);elapsed=time.perf_counter()-start
                receipt=json.loads((out/'receipt.json').read_text());assert receipt['samples_per_channel']==len(x)
                y=np.frombuffer((out/'dialogue.wav').read_bytes()[56:],dtype='<f4').reshape(-1,2).astype(np.float64);r=np.frombuffer((out/'removed.wav').read_bytes()[56:],dtype='<f4').reshape(-1,2).astype(np.float64)
                reconstruction=float(np.max(np.abs(y+r-mix)));assert reconstruction<=1e-5
                assert sha(out/'dialogue.wav')==receipt['dialogue_sha256'] and sha(out/'removed.wav')==receipt['removed_sha256']
                before=sisdr(mix,x);after=sisdr(y,x);record=dict(case=label,known_echo=echo,before_si_sdr_db=before,after_si_sdr_db=after,improvement_db=after-before,reconstruction_error=reconstruction,realtime_factor=elapsed/(len(x)/48000),receipt=receipt)
                if label=='espeak':
                    from pystoi import stoi
                    record['stoi_before']=float(stoi(x[:,0],mix[:,0],48000,extended=False));record['stoi_after']=float(stoi(x[:,0],y[:,0],48000,extended=False))
                records.append(record)
        result=dict(scope='synthetic tones and eSpeak speech, stationary Gaussian noise, explicitly known single reflection; STOI proxy not listening test',cases=records);P('e15-native-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
        assert all(v['improvement_db']>1 for v in records if v['case']=='tone')
        assert all(v['improvement_db']>0 and v['stoi_after']>=v['stoi_before']-.03 for v in records if v['case']=='espeak')
        args[3]='0'*64;args[-1]=str(d/'reject');assert subprocess.run(args,capture_output=True).returncode!=0 and not (d/'reject').exists()
if __name__=='__main__':run()
