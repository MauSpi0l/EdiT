"""Independent NumPy/SciPy / FFmpeg tests; not compiled Rust evidence."""
import json, subprocess as sp, tempfile, pathlib, numpy as np
from scipy import signal
R=8000
rng=np.random.default_rng(860)
def anchor(x,y,rs=0,ts=0):
    x=x.astype(float); y=y.astype(float); x-=x.mean(); power=x@x
    if power/len(x)<1e-8:return None
    c=signal.fftconvolve(y,x[::-1],mode='valid'); sums=np.r_[0,np.cumsum(y)]; sq=np.r_[0,np.cumsum(y*y)]; m=len(x); var=sq[m:]-sq[:-m]-(sums[m:]-sums[:-m])**2/m
    scores=np.abs(c)/np.sqrt(np.maximum(var*power,1e-30));scores[var/m<=1e-8]=0; scores=np.minimum(scores,1);i=int(np.argmax(scores));second=np.max(np.where(np.abs(np.arange(len(scores))-i)>R//50,scores,0));frac=0
    if 0<i<len(scores)-1:
        a,b,c=scores[i-1:i+2];d=a-2*b+c
        if abs(d)>1e-9:frac=np.clip(.5*(a-c)/d,-.5,.5)
    return dict(reference_sample=rs+m//2,offset=float(ts+i+frac-rs),score=float(scores[i]),margin=float(scores[i]-second),accepted=bool(scores[i]>=.48 and scores[i]-second>=.08 and 0<i<len(scores)-1))
def estimate(x,y,search=R):
    out=[];w=R
    for i in range(7):
        p=(len(x)-w)*i//6;lo=max(0,p-search);hi=min(p+search,len(y)-w)
        if hi>lo:
            a=anchor(x[p:p+w],y[lo:hi+w],p,lo)
            if a is not None:out.append(a)
    return out
def fit(a):
    a=[v for v in a if v['accepted']];assert len(a)>=3
    x=np.array([v['reference_sample'] for v in a]);y=np.array([v['offset'] for v in a]); slopes=[(y[j]-y[i])/(x[j]-x[i]) for i in range(len(x)) for j in range(i+1,len(x)) if abs(x[j]-x[i])>=R];s=np.median(slopes); b=np.median(y-s*x);return float(b),float(s*1e6),float(np.max(np.abs(y-b-s*x)))
def run(*args):return sp.run(['ffmpeg','-hide_banner','-nostdin','-y',*map(str,args)],check=True,capture_output=True)
def loud(p,filters):
    t=run('-i',p,'-af',filters,'-f','null','-').stderr.decode();return json.loads(t[t.rfind('{'):t.rfind('}')+1])
with tempfile.TemporaryDirectory() as d:
    d=pathlib.Path(d);x=signal.sosfilt(signal.butter(3,[200,3100],fs=R,btype='bandpass',output='sos'),rng.normal(0,.12,R*24));delay=1733
    y=np.r_[np.zeros(delay),-.6*x+.03*rng.normal(size=len(x)),np.zeros(1000)];a=estimate(x,y);b,ppm,res=fit(a);assert abs(b-delay)<1 and abs(ppm)<5 and res<1
    # Drift test uses a band-limited interpolated synthetic signal. Within-window drift degrades score; report honestly.
    rate=1.0002; idx=(np.arange(int(len(x)*rate)+delay)-delay)/rate; y2=np.interp(idx,np.arange(len(x)),x,left=0,right=0)+rng.normal(0,.002,len(idx)); aa=estimate(x,y2);bb,pp,rr=fit(aa);assert abs(bb-delay)<5 and abs(pp-200)<30 and rr<6
    # Real signal from local synthetic TTS, not real recordings. Add reproducible noise and 40Hz rumble.
    sp.run(['espeak','-s','145','-w',str(d/'speech.wav'),'This is a synthetic dialogue test. The sound should remain intelligible. A quiet voice must not disappear. This is the second sentence.'],check=True,capture_output=True)
    raw=run('-i',d/'speech.wav','-ar','48000','-ac','1','-f','f32le','pipe:1').stdout; clean=np.frombuffer(raw,dtype='<f4').copy()*.55; t=np.arange(len(clean))/48000;noise=.018*rng.normal(size=len(clean))+.04*np.sin(2*np.pi*40*t); noisy=clean+noise; (d/'raw').write_bytes(noisy.astype('<f4').tobytes());run('-f','f32le','-ar','48000','-ac','1','-i',d/'raw','-c:a','pcm_s24le',d/'noisy.wav')
    profiles={'natural':'highpass=f=65,afftdn=nr=6:nf=-45:tn=1','balanced':'highpass=f=80,afftdn=nr=10:nf=-45:tn=1,equalizer=f=250:t=q:w=1:g=-1.5,deesser=i=0.2:m=0.25:f=0.5,acompressor=threshold=0.125:ratio=2:attack=15:release=180:makeup=1','wind':'highpass=f=120,afftdn=nr=10:nf=-45:tn=1,acompressor=threshold=0.125:ratio=2:attack=15:release=200:makeup=1','broadcast':'highpass=f=85,afftdn=nr=10:nf=-45:tn=1,equalizer=f=220:t=q:w=1:g=-2,equalizer=f=3000:t=q:w=1:g=1.5,deesser=i=0.25:m=0.3:f=0.5,acompressor=threshold=0.1:ratio=3:attack=10:release=180:makeup=1'}
    profiles={k:'aresample=48000,'+v.replace('afftdn=', 'apad=pad_len=1200,afftdn=').replace(':tn=1',':tn=1,atrim=start_sample=1200,asetpts=PTS-STARTPTS') for k,v in profiles.items()}
    norm='loudnorm=I=-16:TP=-1.5:LRA=11'; results={}
    for name,f in profiles.items():
        m=loud(d/'noisy.wav',f+','+norm+':print_format=json'); fields={'measured_I':'input_i','measured_TP':'input_tp','measured_LRA':'input_lra','measured_thresh':'input_thresh','offset':'target_offset'}; second=norm+''.join(':'+k+'='+m[v] for k,v in fields.items())+':linear=true:print_format=json';p=d/(name+'.wav');run('-i',d/'noisy.wav','-af',f+','+second,'-ar','48000','-c:a','pcm_s24le',p);z=loud(p,norm+':print_format=json');data=np.frombuffer(run('-i',p,'-ac','1','-ar','48000','-f','f32le','pipe:1').stdout,dtype='<f4');results[name]={'lufs':float(z['input_i']),'true_peak_dbtp':float(z['input_tp']),'input_samples':len(clean),'output_samples':len(data)};results[name]["accepted"] = bool(abs(float(z["input_i"])+16)<=1 and float(z["input_tp"])<=-1.3); assert len(clean)==len(data)
        pulse=run("-f","lavfi","-i",r"aevalsrc=if(eq(n\,24000)\,0.8\,0):s=48000:d=2","-af",f,"-ar","48000","-ac","1","-f","f32le","pipe:1").stdout; u=np.frombuffer(pulse,dtype="<f4"); results[name]["impulse_delay_samples"]=int(np.argmax(np.abs(u))-24000); assert len(u)==96000 and abs(results[name]["impulse_delay_samples"])<=8
    # Actual FFmpeg offset correction contract, including negative offsets, preserves sample count.
    sync=[]
    for lag in [1733,-1733]:
        y=np.r_[np.zeros(lag),x] if lag>0 else x[-lag:]; (d/'t.raw').write_bytes(y.astype('<f4').tobytes()); shift=lag*6; offset=f'atrim=start_sample={shift},asetpts=PTS-STARTPTS' if shift>=0 else f'adelay={-shift}S:all=1';p=d/f'align{lag}.wav';run('-f','f32le','-ar','8000','-ac','1','-i',d/'t.raw','-af',f'aresample=192000,asetrate=192000,aresample=48000,asetpts=PTS-STARTPTS,{offset},apad,atrim=end_sample={len(x)*6}','-c:a','pcm_s24le',p);v=np.frombuffer(run('-i',p,'-ar','8000','-ac','1','-f','f32le','pipe:1').stdout,dtype='<f4'); q=estimate(x,v);off,dr,rrr=fit(q);assert len(v)==len(x) and abs(off)<1;sync.append({'input_offset_samples_8khz':lag,'post_offset_samples_8khz':off,'post_residual_samples':rrr,'output_samples_8khz':len(v)})
    # Apply estimated linear drift using the same integer-rate resampling contract.
    (d/'drift.raw').write_bytes(y2.astype('<f4').tobytes());rate_i=round(192000*(1+pp/1e6));shift=round(bb*6/(rate_i/192000));p=d/'drift.wav';run('-f','f32le','-ar','8000','-ac','1','-i',d/'drift.raw','-af',f'aresample=192000,asetrate={rate_i},aresample=48000,asetpts=PTS-STARTPTS,atrim=start_sample={shift},asetpts=PTS-STARTPTS,apad,atrim=end_sample={len(x)*6}','-c:a','pcm_s24le',p);v=np.frombuffer(run('-i',p,'-ar','8000','-ac','1','-f','f32le','pipe:1').stdout,dtype='<f4');off,dr,rrr=fit(estimate(x,v));assert len(v)==len(x) and abs(off)<4 and abs(dr)<5; drift_render={'effective_rate':rate_i,'post_offset_samples_8khz':off,'post_ppm':dr,'post_residual_samples':rrr,'output_samples_8khz':len(v)}
    out={'drift_render':drift_render,'independent_only':True,'constant':{'offset_samples':b,'expected':delay,'ppm':ppm,'residual_samples':res,'anchors':a},'drift':{'offset_samples':bb,'expected':delay,'ppm':pp,'expected_ppm':200,'residual_samples':rr,'anchors':aa},'profiles':results,'alignment_provider':sync}
    print(json.dumps(out,indent=2));(pathlib.Path(__file__).resolve().parent.parent/'docs'/'probe-086.json').write_text(json.dumps(out,indent=2)+'\n')
