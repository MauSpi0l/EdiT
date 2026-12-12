"""Synthetic independent source fixture; no claims of semantic separation."""
import hashlib,json,math,pathlib,struct,subprocess,tempfile,time,wave,sys
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def energy(x):return sum(v*v for v in x)
def sisdr(x,y):
    a=sum(v*w for v,w in zip(x,y))/max(1e-30,energy(y))
    return 10*math.log10(max(1e-30,a*a*energy(y))/max(1e-30,energy([v-a*w for v,w in zip(x,y)])))
def run():
    exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root=P(tmp);source=root/'mix.wav';n=48000*5+37
        bass=[];harm=[];perc=[];mix=[]
        for i in range(n):
            a=.13*math.sin(2*math.pi*82*i/48000);b=.16*math.sin(2*math.pi*440*i/48000)+.04*math.sin(2*math.pi*880*i/48000)
            p=(.45 if i%12000==6000 else 0.)
            for gain in (1.,-.7):
                bass.append(a*gain);harm.append(b*gain);perc.append(p*gain);mix.append(round((a+b+p)*gain*32768)/32768)
        with wave.open(str(source),'wb') as w:
            w.setparams((2,2,48000,0,'NONE','not compressed'));w.writeframes(struct.pack('<'+'h'*len(mix),*(round(v*32768) for v in mix)))
        out=root/'stems';t=time.perf_counter();subprocess.run([str(exe),'audio-separate',str(source),sha(source),str(out)],check=True);elapsed=time.perf_counter()-t
        r=json.loads((out/'receipt.json').read_text());assert r['samples_per_channel']==n and not r['applied']
        stems=[]
        for s in r['stems']:
            p=out/s['file'];assert sha(p)==s['sha256'];b=p.read_bytes();assert b[48:52]==b'data' and len(b)==56+n*8
            stems.append([v[0] for v in struct.iter_unpack('<f',b[56:])])
        err=max(abs(sum(v)-x) for v,x in zip(zip(*stems),mix));assert err<=1e-5
        graph=root/'remix.raw';subprocess.run([str(exe),'audio-graph',str(out/'audio-graph.json'),str(graph),'0',str(n)],check=True)
        g=[v[0] for v in struct.iter_unpack('<f',graph.read_bytes())];assert len(g)==len(mix);graph_error=max(abs(v-x) for v,x in zip(g,mix));assert graph_error<=1e-5
        quality={name:dict(si_sdr_db=sisdr(stem,truth),mixture_si_sdr_db=sisdr(mix,truth)) for name,stem,truth in zip(['bass_band','harmonic','percussive'],stems,[bass,harm,perc])}
        report=dict(scope='synthetic known-source stereo fixture; not instrument identity or music corpus',frames=n,reconstruction_max_error=err,graph_reconstruction_max_error=graph_error,quality=quality,process_seconds=elapsed,realtime_factor=elapsed/(n/48000),native_receipt=r)
        P('e14-native-receipt.json').write_text(json.dumps(report,indent=2,allow_nan=False));print(json.dumps(report))
        assert all(v['si_sdr_db']>v['mixture_si_sdr_db'] for v in quality.values()),'synthetic source separation failed'
        bad=subprocess.run([str(exe),'audio-separate',str(source),'0'*64,str(root/'bad')],capture_output=True);assert bad.returncode!=0 and not (root/'bad').exists()
if __name__=='__main__':run()
