#!/usr/bin/env python3
"""Optional offline providers. Run outside editor; no implicit model download except explicitly authorized Demucs.
Explicit input length cap; float WAV stems and reconstruction residual; no destructive edits.
"""
import argparse, hashlib, json, os, pathlib, shutil, subprocess, tempfile
import numpy as np
from scipy import signal
P=pathlib.Path
FF=os.getenv('DOUNO_FFMPEG','ffmpeg')
def run(*args):
    subprocess.run([str(a) for a in args],check=True,stdin=subprocess.DEVNULL)
def digest(path):
    with open(path,'rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def raw(path,channels=1):
    # Cap at 121 s to bound RAM. Reject files beyond cap instead of truncating silently.
    b=subprocess.check_output([FF,'-v','error','-nostdin','-i',str(path),'-map','0:a:0','-vn','-ar','48000','-ac',str(channels),'-t','121','-f','f32le','-'])
    x=np.frombuffer(b,dtype='<f4').reshape(-1,channels)
    if len(x)==0 or len(x)>120*48000 or not np.isfinite(x).all():raise ValueError('audio must be finite, nonempty, <=120 seconds')
    return x

def wav(path,x):
    x=np.asarray(x,dtype='<f4'); ch=1 if x.ndim==1 else x.shape[1]
    subprocess.run([FF,'-v','error','-nostdin','-n','-f','f32le','-ar','48000','-ac',str(ch),'-i','-','-c:a','pcm_f32le',str(path)],input=x.tobytes(),check=True)

def check_aligned(x,y):
    if abs(len(x)-len(y))>480 or not np.isfinite(y).all():raise ValueError('provider length mismatch >10 ms')
    # Compare short, high-energy reference windows; detect systematic delay, not source quality.
    a=x.mean(axis=1); b=y.mean(axis=1); m=min(24000,len(a)//3)
    if m<2400:raise ValueError('need >=150 ms for verification')
    votes=[]
    for start in np.linspace(480,max(480,min(len(a),len(b))-m-480),5,dtype=int):
        r=a[start:start+m].astype('float64'); t=b[start-480:start+m+480].astype('float64');r-=r.mean()
        if len(t)!=m+960 or np.dot(r,r)<1e-6:continue
        score=signal.correlate(t,r,mode='valid',method='fft');cs=np.r_[0.,np.cumsum(t)];cq=np.r_[0.,np.cumsum(t*t)];p=cq[m:]-cq[:-m]-(cs[m:]-cs[:-m])**2/m
        score=np.abs(score)/np.sqrt(np.maximum(1e-12,p*np.dot(r,r)));i=int(np.argmax(score)); alt=np.max(score[np.abs(np.arange(len(score))-i)>48]);
        if score[i]>.30 and score[i]-alt>.035:votes.append(i-480)
    if len(votes)<3 or max(abs(v) for v in votes)>48:raise ValueError(f'cannot verify alignment within 1 ms: {votes}')
    if len(y)>len(x):y=y[:len(x)]
    elif len(y)<len(x):y=np.pad(y,((0,len(x)-len(y)),(0,0)))
    return y,votes

def dereverb(x):
    # WPE-inspired delayed prediction, per-frequency regularized weighted least squares.
    # Fixed time budget: 30 s per isolated speech segment, no unbounded full-recording matrix.
    if len(x)>30*48000:raise ValueError('WPE limit 30 s; split at dialogue boundaries')
    _,_,spec=signal.stft(x.T,fs=48000,nperseg=512,noverlap=256,boundary='zeros',padded=True,axis=-1)
    out=spec.copy(); taps=6; delay=3; start=taps+delay-1
    for f in range(spec.shape[1]):
        y=spec[:,f,:].T.astype('complex128'); target=y[start:]; n=len(target)
        if n<64:continue
        past=np.concatenate([y[start-delay-k:start-delay-k+n] for k in range(taps)],axis=1)
        z=target.copy()
        for _ in range(3):
            power=np.mean(np.abs(z)**2,axis=1); weight=1/np.maximum(power,max(float(power.mean())*0.01,1e-10)); weighted=past*weight[:,None]
            cov=past.conj().T@weighted; reg=max(float(np.trace(cov).real)/cov.shape[0]*0.002,1e-9)
            g=np.linalg.solve(cov+reg*np.eye(cov.shape[0]),weighted.conj().T@target); z=target-past@g
        # Conservative mix; preserve direct sound and reduce aggressive artifacts.
        out[:,f,start:]=(0.25*target+0.75*z).T
    _,y=signal.istft(out,fs=48000,nperseg=512,noverlap=256,input_onesided=True,boundary=True,time_axis=-1,freq_axis=-2)
    return y.T[:len(x)].astype('float32')

def hpss(x):
    # Shared stereo mask derived from average spectral power. Median filtering isolates sustained vs transient energy.
    from scipy.ndimage import median_filter
    if len(x)>30*48000:raise ValueError('HPSS limit 30 s per segment')
    _,_,z=signal.stft(x.T,fs=48000,nperseg=2048,noverlap=1536,boundary='zeros',padded=True,axis=-1)
    mag=np.sqrt(np.mean(np.abs(z)**2,axis=0));harm=median_filter(mag,size=(1,17),mode='nearest');perc=median_filter(mag,size=(17,1),mode='nearest');mask=harm**2/np.maximum(harm**2+perc**2,1e-15)
    def decode(m):return signal.istft(z*m[None],fs=48000,nperseg=2048,noverlap=1536,input_onesided=True,boundary=True,time_axis=-1,freq_axis=-2)[1].T[:len(x)].astype('float32')
    return decode(mask),decode(1-mask)

def main():
    p=argparse.ArgumentParser();p.add_argument('mode',choices=['dsp','rnnoise','deepfilter','wpe','stems','hpss']);p.add_argument('input',type=P);p.add_argument('out',type=P);p.add_argument('--exe',type=P);p.add_argument('--model',type=P);p.add_argument('--model-sha256');p.add_argument('--noise',type=P);p.add_argument('--noise-db',type=float,default=12);p.add_argument('--stems',choices=['2','4','6'],default='4');p.add_argument('--channels',type=int,choices=[1,2],default=1);p.add_argument('--allow-model-download',action='store_true');p.add_argument('--model-repo',type=P);a=p.parse_args()
    if a.out.exists():raise FileExistsError(a.out)
    original=digest(a.input);exe=a.exe.resolve(strict=True) if a.exe else None;model=a.model.resolve(strict=True) if a.model else None
    if model and (not a.model_sha256 or digest(model)!=a.model_sha256.lower()):raise ValueError('explicit model SHA256 required and must match')
    if a.mode=='stems' and not a.allow_model_download and not a.model_repo:raise ValueError('provide an installed local Demucs model repository or explicitly authorize initial download')
    x=raw(a.input,2 if a.mode in ('stems','hpss') else a.channels)
    a.out.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=a.out.parent,prefix='.audio087-') as d:
        d=P(d); final=d/'publish';final.mkdir(); source=d/'input.wav';wav(source,x)
        report={'provider':a.mode,'source_sha256':original,'sample_rate':48000,'frames':len(x),'channels':x.shape[1],'model_sha256':a.model_sha256,'quality':'alignment/reconstruction checks are not perceptual quality measurements'}
        if a.mode=='hpss':
            h,p=hpss(x);wav(final/'harmonic.wav',h);wav(final/'percussive.wav',p);res=x.astype('float64')-h-p;wav(final/'residual.wav',res);report.update(stems=['harmonic','percussive','residual'],note='harmonic/percussive spectral separation only; no semantic voice isolation');reconstructed=sum((raw(final/f'{n}.wav',2).astype('float64') for n in report['stems']),np.zeros_like(x,dtype='float64'));report['reconstruction_max_error']=float(np.max(np.abs(reconstructed-x)));
            if report['reconstruction_max_error']>1e-5:raise ValueError('HPSS reconstruction failed')
        elif a.mode=='stems':
            if exe is None:raise ValueError('provide installed demucs executable')
            name_model='htdemucs_6s' if a.stems=='6' else 'htdemucs';cmd=[exe,'-n',name_model,'-d','cpu','-j','1','--segment','4','--overlap','0.25','--shifts','0','--float32','-o',d/'stems']
            if a.model_repo:
                repo=a.model_repo.resolve(strict=True);cmd+=['--repo',repo];report['local_model_inventory']={p.name:digest(p) for p in repo.iterdir() if p.is_file() and p.suffix in ('.th','.yaml','.yml')}
                if not report['local_model_inventory']:raise ValueError('empty model repository')
            if a.stems=='2':cmd+=['--two-stems','vocals']
            run(*cmd,source); names=['vocals','no_vocals'] if a.stems=='2' else ['vocals','drums','bass','other']+(['guitar','piano'] if a.stems=='6' else []); mix=np.zeros_like(x,dtype='float64')
            for name in names:
                y=raw(d/'stems'/name_model/'input'/f'{name}.wav',2)
                if abs(len(y)-len(x))>480:raise ValueError('stem length mismatch')
                y=np.pad(y[:len(x)],((0,max(0,len(x)-len(y))),(0,0)));mix+=y;wav(final/f'{name}.wav',y)
            _,lags=check_aligned(x,mix.astype('float32'));report['mix_alignment_lags_samples']=lags;residual=x.astype('float64')-mix;wav(final/'residual.wav',residual);report.update(stems=names+['residual'],residual_rms=float(np.sqrt(np.mean(residual**2))),note='residual preserves reconstruction, not proof of stem quality; demucs may scale stems independently')
            # Verify actual files reconstruct the input after float32 encoding.
            reconstructed=sum((raw(final/f'{n}.wav',2).astype('float64') for n in report['stems']),np.zeros_like(mix));report['reconstruction_max_error']=float(np.max(np.abs(reconstructed-x)))
            if report['reconstruction_max_error']>1e-5:raise ValueError('reconstruction check failed')
        else:
            if a.mode=='dsp':
                if not exe or not a.noise or a.channels!=1:raise ValueError('DSP requires executable, noise-only file and mono')
                (d/'input.raw').write_bytes(x.astype('<f4').tobytes());(d/'noise.raw').write_bytes(raw(a.noise).astype('<f4').tobytes());run(exe,'dsp-raw','--input',d/'input.raw','--noise',d/'noise.raw','--noise-db',a.noise_db,'--out',d/'clean.raw');y=np.fromfile(d/'clean.raw',dtype='<f4').reshape(-1,1)
            elif a.mode=='wpe':y=dereverb(x)
            elif a.mode=='rnnoise':
                if not model:raise ValueError('explicit compatible FFmpeg .rnnn model required')
                shutil.copyfile(model,d/'model.rnnn'); subprocess.run([FF,'-v','error','-nostdin','-n','-i','input.wav','-af','arnndn=m=model.rnnn','-c:a','pcm_f32le','clean.wav'],cwd=d,check=True);y=raw(d/'clean.wav',a.channels)
            else:
                if not exe or not model:raise ValueError('provide deep-filter binary and model archive')
                run(exe,'--compensate-delay','--model',model,'--out-dir',d/'deep',source); files=list((d/'deep').glob('*.wav'))
                if len(files)!=1:raise ValueError('expected exactly one enhanced WAV')
                y=raw(files[0],a.channels)
            y,votes=check_aligned(x,y);wav(final/'dialogue.wav',y);report['alignment_lags_samples']=votes;report['output_frames']=len(y)
        if digest(a.input)!=original:raise ValueError('source changed')
        (final/'report.json').write_text(json.dumps(report,indent=2),encoding='utf-8');final.rename(a.out)
if __name__=='__main__':main()
