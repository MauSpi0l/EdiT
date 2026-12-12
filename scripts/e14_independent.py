"""E14.3 independent released multitrack (OnAir Music, CC BY-SA 4.0).
References are original production stems, not another separator's output.
One song, fixed excerpts; not a generalization or commercial-editor benchmark.
No audio files uploaded as artifacts."""
import hashlib,json,pathlib,subprocess,tempfile,time,urllib.request,zipfile,wave,statistics
import numpy as np,psutil
from e14_trained_model_smoke import SHA,URL,sha,sisdr
P=pathlib.Path
ARCHIVE="https://media.githubusercontent.com/media/sevagh/OnAir-Music-Dataset/a8f66c718f345f814d368028c45b357dd00bb1d8/OnAir-Music-Dataset-v0.zip"
ARCHIVE_SHA="e0750b14367e9c1e5571a000ae24663cf8c3354c419d7541407c2cc0076f906b"
LABELS=['drums','bass','other','vocals','guitar','piano']
MAPPING={'drums':['Break Drums.wav','Build Drums.wav','Kick.wav','Snare.wav'],'bass':['Bass.wav'],'other':['Chords.wav','FX, Ambience, Drones.wav'],'vocals':['Vox.wav'],'guitar':['Guitar.wav'],'piano':['Piano.wav']}
STARTS=(15,45,75);SECONDS=8
def download(url,path,digest,limit):
    with urllib.request.urlopen(url,timeout=120) as response,path.open('wb') as f:
        size=0
        while True:
            b=response.read(1024*1024)
            if not b:break
            size+=len(b);assert size<=limit;f.write(b)
    assert sha(path)==digest,'download hash mismatch'
def read_stem(z,name,root):
    matches=[i for i in z.infolist() if P(i.filename).name.casefold()==name.casefold()]
    assert len(matches)==1,(name,[i.filename for i in z.infolist()])
    i=matches[0];assert i.file_size<=256*1024*1024
    p=root/'stem.wav'
    with z.open(i) as src,p.open('wb') as dst:
        while True:
            b=src.read(1024*1024)
            if not b:break
            dst.write(b)
    data=subprocess.check_output(['ffmpeg','-v','error','-i',str(p),'-map','0:a:0','-ac','2','-ar','48000','-f','f32le','-'])
    return np.frombuffer(data,dtype='<f4').reshape(-1,2)
def measured(args):
    start=time.perf_counter();p=subprocess.Popen(args,stdout=subprocess.DEVNULL)
    root=psutil.Process(p.pid);peak=0
    while p.poll() is None:
        rss=0
        try:
            for proc in [root]+root.children(recursive=True):
                try:rss+=proc.memory_info().rss
                except (psutil.NoSuchProcess,psutil.AccessDenied):pass
        except psutil.NoSuchProcess:pass
        peak=max(peak,rss);time.sleep(.05)
    assert p.returncode==0
    return time.perf_counter()-start,peak
def score(y,refs,k):
    x=y.astype(np.float64).ravel();s=refs[k].astype(np.float64).ravel()
    # Joint least squares projection measures cross-source interference, not BSS Eval v4.
    A=refs.reshape(6,-1).T.astype(np.float64);coef=np.linalg.lstsq(A,x,rcond=1e-8)[0]
    target=A[:,k]*coef[k];interference=A@coef-target;err=x-A@coef
    db=lambda a,b:float(10*np.log10(max(1e-30,np.dot(a,a))/max(1e-30,np.dot(b,b))))
    return {'si_sdr_db':sisdr(y,refs[k]),'projection_sir_db':db(target,interference),'projection_artifact_db':db(target,err),'rms':float(np.sqrt(np.mean(y*y)))}
def run():
    exe=P('target/release/douno-studio').resolve();provider=P('providers/audio-semantic/target/release/edit-semantic-audio').resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);model=d/'model.onnx';archive=d/'onair.zip';download(URL,model,SHA,512*1024*1024);download(ARCHIVE,archive,ARCHIVE_SHA,200*1024*1024)
        cases=[]
        with zipfile.ZipFile(archive) as z:
            refs=[]
            for label in LABELS:
                arrays=[read_stem(z,name,d) for name in MAPPING[label]];n=min(map(len,arrays));assert n>=48000*(max(STARTS)+SECONDS)
                refs.append(sum(x[:n].astype(np.float64) for x in arrays))
        n=min(map(len,refs));refs=np.stack([x[:n] for x in refs])
        for start in STARTS:
            ref=refs[:,start*48000:(start+SECONDS)*48000].copy();mix=ref.sum(axis=0);scale=min(1.,.8/max(1e-9,np.max(np.abs(mix))));ref*=scale;q=np.round(mix*scale*32768).astype('<i2');x=q.astype(np.float64)/32768
            active=[float(np.sqrt(np.mean(s*s)))>=.001 for s in ref]
            source=d/f'mix-{start}.wav'
            with wave.open(str(source),'wb') as w:w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(q.tobytes())
            row={'start_seconds':start,'source_sha256':sha(source),'active':dict(zip(LABELS,active)),'profiles':{}}
            for profile in ('baseline','context'):
                out=d/f'{start}-{profile}';elapsed,peak=measured([str(exe),'audio-separate-semantic',str(source),sha(source),str(provider),sha(provider),str(model),SHA,str(out),profile])
                r=json.loads((out/'receipt.json').read_text());assert r['samples_per_channel']==len(x) and r['inference']['profile']==profile
                stems=[]
                for s in r['stems']:
                    p=out/s['file'];assert sha(p)==s['sha256'];stems.append(np.frombuffer(p.read_bytes()[56:],dtype='<f4').reshape(-1,2))
                y=np.stack(stems);err=float(np.max(np.abs(y.astype(np.float64).sum(axis=0)-x)));assert err<=1e-5
                scores={k:dict(score(y[i],ref,i),mixture_si_sdr_db=sisdr(x,ref[i])) for i,k in enumerate(LABELS) if active[i]}
                row['profiles'][profile]={'scores':scores,'reconstruction':err,'seconds':elapsed,'realtime_factor':elapsed/SECONDS,'peak_process_tree_rss_bytes_sampled':peak,'inference':r['inference'],'resample_ms':r['resample_ms']}
            cases.append(row)
        per={}
        for k in LABELS:
            pairs=[(c['profiles']['baseline']['scores'][k],c['profiles']['context']['scores'][k]) for c in cases if c['active'][k]]
            if not pairs:per[k]={'coverage':0};continue
            delta=[b['si_sdr_db']-a['si_sdr_db'] for a,b in pairs];sir=[b['projection_sir_db']-a['projection_sir_db'] for a,b in pairs]
            per[k]={'coverage':len(pairs),'median_delta_db':statistics.median(delta),'worst_delta_db':min(delta),'median_sir_delta_db':statistics.median(sir),'baseline_median_improvement':statistics.median(a['si_sdr_db']-a['mixture_si_sdr_db'] for a,b in pairs),'context_median_improvement':statistics.median(b['si_sdr_db']-b['mixture_si_sdr_db'] for a,b in pairs)}
        checks={'coverage_all_six':all(v['coverage']>=2 for v in per.values()),'nonregression_all':all(v['coverage'] and v['median_delta_db']>=-.1 and v['worst_delta_db']>=-.5 and v['median_sir_delta_db']>=-.5 for v in per.values()),'weak_instrument_gain':all(per[k].get('median_delta_db',-999)>=1 for k in ('guitar','piano')),'positive_separation':all(v.get('context_median_improvement',-999)>0 for v in per.values())}
        report={'scope':'OnAir Music Under My Skin v0, CC BY-SA 4.0, three fixed excerpts; not verified holdout relative to model training; no audio redistributed','archive_sha256':ARCHIVE_SHA,'model_sha256':SHA,'cases':cases,'per_source':per,'context_promotion_checks':checks,'context_promoted':False,'context_qualified_on_this_song':all(checks.values())}
        P('e14-independent-receipt.json').write_text(json.dumps(report,indent=2,allow_nan=False));print(json.dumps(report))
        # Experimental candidate may fail; never silently enable context. Report evidence, not CI promotion.
if __name__=='__main__':run()
