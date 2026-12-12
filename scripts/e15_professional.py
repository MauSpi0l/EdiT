"""Independent human speech, real recorded environmental sound and measured AIR response.
Fixed excerpts; mixes created by this script, no claim of generalization or training holdout.
No audio redistributed; artifacts contain metrics and provenance only."""
import hashlib,json,pathlib,subprocess,tempfile,time,urllib.request,wave,sys,statistics
import numpy as np,psutil
from scipy.signal import fftconvolve
from pystoi import stoi
P=pathlib.Path
SR=48000
BASE='https://librosa.org/data/audio/'
ASSETS={
 'speech_a':('5703-47212-0000.hq.ogg','f09254a0daf4b14b292868d46dc2e3c8e158d19fafff739ad4c3931e2ce7b1b0'),
 'speech_b':('198-209-0000.hq.ogg','6a8d2c16e56dcb27b7f5fe5aa99bfd26b4722a6dabca1968eff951b456936514'),
 'speech_c':('3436-172162-0000.hq.ogg','8e034529f2f171c7e5e772df6eccc2d169183c39605b45b351c2bfabddf14162'),
 'ambient':('456440__inspectorj__bird-whistling-robin-single-13.hq.ogg','a3b3ecf749befde43bdf35f839fdcb8d399a4deb5666de6f399c35ce12936baa'),
 'music':('Kevin_MacLeod_-_Vibe_Ace.hq.ogg','73d6443ef90a7c022f164e5aa90e56c2291585930b39b1656d0765abbc1f1779')}
RIR_URL='https://raw.githubusercontent.com/samdobson28/pyroomacoustics-simulations/main/ir/air_type1_air_binaural_stairway_1_2_60.wav'
RIR_BLOB='b97d81b7be5d20b981fef85b57478eba5d0cb60b'
DF_BASE='https://github.com/Rikorose/DeepFilterNet/releases/download/v0.5.6/'
DF_MODEL='https://raw.githubusercontent.com/Rikorose/DeepFilterNet/v0.5.6/models/DeepFilterNet3_onnx.tar.gz'
DF_MODEL_BLOB='1c4f4ffe1015fbb4541433cf291234ca32338871'
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def blob(p):
    b=p.read_bytes();return hashlib.sha1(b'blob '+str(len(b)).encode()+b'\0'+b).hexdigest()
def download(url,p,cap):
    with urllib.request.urlopen(url,timeout=90) as r,p.open('wb') as f:
        n=0
        while True:
            b=r.read(1024*1024)
            if not b:break
            n+=len(b);assert n<=cap;f.write(b)
def decode(p):
    return np.frombuffer(subprocess.check_output(['ffmpeg','-v','error','-i',str(p),'-ar',str(SR),'-ac','1','-f','f32le','-']),dtype='<f4').astype(np.float64)
def norm(x,rms):
    return x*rms/max(1e-9,np.sqrt(np.mean(x*x)))
def stereo(x):return np.stack([x,x],axis=1)
def wav(p,x):
    assert np.max(np.abs(x))<.999
    q=np.rint(x*32768).astype('<i2')
    with wave.open(str(p),'wb') as f:f.setparams((2,2,SR,0,'NONE','not compressed'));f.writeframes(q.tobytes())
    return q.astype(np.float64)/32768
def read(p):return np.frombuffer(p.read_bytes()[56:],dtype='<f4').reshape(-1,2).astype(np.float64)
def db(x,y):return float(10*np.log10(max(1e-30,np.sum(x*x))/max(1e-30,np.sum(y*y))))
def sisdr(x,y):
    a=np.sum(x*y)/max(1e-30,np.sum(y*y));return db(a*y,x-a*y)
def metrics(x,y):
    return dict(si_sdr=sisdr(x,y),stoi=float(stoi(y[:,0],x[:,0],SR,extended=False)),estoi=float(stoi(y[:,0],x[:,0],SR,extended=True)))
def measured(args):
    start=time.perf_counter();p=subprocess.Popen(args,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    root=psutil.Process(p.pid);peak=0
    while p.poll() is None:
        try:
            rss=0
            for q in [root]+root.children(recursive=True):
                try:rss+=q.memory_info().rss
                except (psutil.NoSuchProcess,psutil.AccessDenied):pass
            peak=max(peak,rss)
        except psutil.NoSuchProcess:pass
        time.sleep(.05)
    stderr=p.stderr.read().decode(errors='replace')[-3000:]
    if p.returncode:raise RuntimeError(stderr or str(p.returncode))
    return time.perf_counter()-start,peak
def check(out,x,names):
    receipt=json.loads((out/'receipt.json').read_text());assert receipt['samples_per_channel']==len(x)
    y=[read(out/(k+'.wav')) for k in names];assert all(v.shape==x.shape and np.isfinite(v).all() for v in y)
    e=float(np.max(np.abs(sum(y)-x)));assert e<=1e-5
    return y,e,receipt
def run():
    win=sys.platform=='win32';exe=(P('target/release')/('douno-studio.exe' if win else 'douno-studio')).resolve()
    report={'scope':'three public LibriSpeech excerpt recordings, measured AIR stairway response, public recorded bird and music; controlled constructed mixtures, not listening or training holdout','cases':[],'provider_errors':[]}
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);data={};provenance={}
        for key,(name,digest) in ASSETS.items():
            p=d/name;download(BASE+name,p,20*1024*1024);assert sha(p)==digest;data[key]=decode(p);provenance[key]={'name':name,'sha256':digest}
        rir=d/'rir.wav';download(RIR_URL,rir,2*1024*1024);assert blob(rir)==RIR_BLOB;h=decode(rir);peak=int(np.argmax(np.abs(h)));h=h[peak:peak+SR];h=h/max(1e-10,np.linalg.norm(h));provenance['rir']={'git_blob':RIR_BLOB,'sha256':sha(rir),'peak_alignment_samples':peak}
        provider=d/('deep-filter.exe' if win else 'deep-filter');model=d/'df3.tar.gz'
        try:
            suffix='x86_64-pc-windows-msvc.exe' if win else 'x86_64-unknown-linux-musl';download(DF_BASE+'deep-filter-0.5.6-'+suffix,provider,45*1024*1024);assert provider.stat().st_size==(26912256 if win else 36417296)
            provider.chmod(0o755);download(DF_MODEL,model,20*1024*1024);assert blob(model)==DF_MODEL_BLOB
            provenance['provider']={'release':'v0.5.6','sha256_observed':sha(provider),'publisher_sha256_not_available':True,'model_git_blob':DF_MODEL_BLOB,'model_sha256':sha(model)}
        except Exception as e:report['provider_errors'].append({'stage':'acquire','error':str(e)});provider=None
        report['provenance']=provenance
        cfg=d/'config.json';noise=d/'noise.wav';rng=np.random.default_rng(153)
        n=SR*5
        for idx,key in enumerate(['speech_a','speech_b','speech_c']):
            assert len(data[key])>=n
            x=norm(data[key][:n],.045);dry=stereo(x)
            ambient=np.resize(data['ambient'],n);z=norm(ambient,.018)+rng.normal(0,.009,n)
            music=norm(data['music'][idx*n:idx*n+n],.024)
            wet=fftconvolve(x,h)[:n];wet=norm(wet,.045)
            for condition,mix,refnoise in [('environment',dry+stereo(z),stereo(np.resize(z,SR))),('music',dry+stereo(music),stereo(music[:SR])),('measured_room',stereo(wet)+stereo(z),stereo(z[:SR]))]:
                scale=min(1.,.8/np.max(np.abs(mix)));mix*=scale;target=dry*scale;refnoise*=scale
                src=d/'mix.wav';q=wav(src,mix);wav(noise,refnoise)
                row={'speaker':key,'condition':condition,'baseline':metrics(q,target),'routes':{}}
                cfg.write_text(json.dumps(dict(reduction_db=16,echo=None)))
                out=d/f'{idx}-{condition}-native';args=[str(exe),'dialogue-restore',str(src),sha(src),str(noise),sha(noise),str(cfg),str(out)]
                elapsed,rss=measured(args);ys,err,_=check(out,q,['dialogue','removed']);row['routes']['native']=dict(metrics(ys[0],target),seconds=elapsed,peak_rss=rss,reconstruction=err)
                if condition=='measured_room':
                    cfg.write_text(json.dumps(dict(mode='delayed_prediction',strength=.5)));out=d/f'{idx}-{condition}-prediction';elapsed,rss=measured([str(exe),'dialogue-acoustic',str(src),sha(src),str(cfg),str(out)]);ys,err,_=check(out,q,['dialogue','removed']);row['routes']['prediction']=dict(metrics(ys[0],target),seconds=elapsed,peak_rss=rss,reconstruction=err)
                if provider is not None:
                    out=d/f'{idx}-{condition}-df'
                    try:
                        elapsed,rss=measured([str(exe),'dialogue-neural',str(src),sha(src),str(provider),sha(provider),str(model),sha(model),str(out)]);ys,err,rec=check(out,q,['dialogue','removed']);row['routes']['deepfilter']=dict(metrics(ys[0],target),seconds=elapsed,peak_rss=rss,reconstruction=err,neutral_probe_correlation=rec['neutral_probe_correlation'])
                    except Exception as e:report['provider_errors'].append({'stage':f'{key}-{condition}','error':str(e)})
                report['cases'].append(row)
        # Genuine human voice, ideal stereo plus deliberately different mixing.
        a=norm(data['speech_a'][:n],.045);b=norm(data['speech_b'][:n],.045)
        target=np.stack([a,.3*a],axis=1);other=np.stack([.2*b,b],axis=1)
        for name,interf in [('fixed',other),('changed',np.stack([.55*b,b],axis=1))]:
            calibration=np.concatenate([target[:SR],other[:SR]]);mix=np.concatenate([calibration,target+interf]);src=d/'spatial.wav';q=wav(src,mix);cfg.write_text(json.dumps(dict(mode='spatial',target_start=0,target_end=SR,other_start=SR,other_end=2*SR)));out=d/f'spatial-{name}'
            elapsed,rss=measured([str(exe),'dialogue-acoustic',str(src),sha(src),str(cfg),str(out)]);ys,err,rec=check(out,q,['target','other','unresolved']);row={'condition':name,'baseline':metrics(q[2*SR:],target),'result':metrics(ys[0][2*SR:],target),'seconds':elapsed,'peak_rss':rss,'reconstruction':err,'condition_number':rec['spatial_fit']['condition']};report.setdefault('spatial',[]).append(row)
        # Candidate promotion only within this limited test; never automatic.
        groups={}
        for route in ['native','prediction','deepfilter']:
            for condition in ['environment','music','measured_room']:
                pairs=[(c['baseline'],c['routes'][route]) for c in report['cases'] if c['condition']==condition and route in c['routes']]
                if not pairs:continue
                ds=[b['si_sdr']-a['si_sdr'] for a,b in pairs];dt=[b['stoi']-a['stoi'] for a,b in pairs];de=[b['estoi']-a['estoi'] for a,b in pairs]
                groups[f'{route}/{condition}']={'coverage':len(pairs),'median_si_sdr_gain':statistics.median(ds),'worst_si_sdr_gain':min(ds),'median_stoi_gain':statistics.median(dt),'worst_stoi_gain':min(dt),'median_estoi_gain':statistics.median(de),'max_sampled_rss':max(b['peak_rss'] for a,b in pairs),'median_rtf':statistics.median(b['seconds']/5 for a,b in pairs),'qualified_this_corpus':len(pairs)==3 and min(ds)>=-0.5 and statistics.median(ds)>=1 and min(dt)>=-.02 and statistics.median(de)>=0}
        report['groups']=groups;report['automatic_promotion']=False;report['wer']='not measured; no pinned ASR and transcripts';report['mono_overlap']='not implemented';report['listening']='not measured'
        P('e15-professional-receipt.json').write_text(json.dumps(report,indent=2,allow_nan=False));print(json.dumps(report))
if __name__=='__main__':run()
