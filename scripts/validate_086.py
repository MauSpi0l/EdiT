"""Compiled executable integration gate; no third-party Python libraries required."""
import sys,tempfile,pathlib,subprocess,json,wave,struct,random,math,hashlib
exe=str(pathlib.Path(sys.argv[1]).resolve())
def call(*args,ok=True):
 p=subprocess.run([exe,*map(str,args)],capture_output=True,text=True);assert (p.returncode==0)==ok,p.stdout+p.stderr;return p
def wav(p,values):
 with wave.open(str(p),'wb') as f:
  f.setparams((1,2,48000,0,'NONE','not compressed'));f.writeframes(struct.pack('<'+'h'*len(values),*values))
with tempfile.TemporaryDirectory() as folder:
 d=pathlib.Path(folder);rng=random.Random(86);r=d/'ref.wav';t=d/'target.wav';n=12*48000;data=[];v=0
 for i in range(n):
  v=.75*v+.25*rng.uniform(-1,1);data.append(int(v*24000))
 delay=9600;wav(r,data);wav(t,[0]*delay+[int(-.7*x) for x in data]+[0]*1000);h=hashlib.sha256(t.read_bytes()).hexdigest();report=d/'sync.json';aligned=d/'aligned.wav';call('sync-audio','--reference',r,'--target',t,'--search-seconds',1,'--out',report,'--aligned',aligned);q=json.loads(report.read_text());assert q['alignment']['status']=='constant' and abs(q['alignment']['offset_samples']-1600)<3 and q['aligned_published'];assert abs(q['post_alignment']['offset_samples'])<16;assert hashlib.sha256(t.read_bytes()).hexdigest()==h
 # Reject ambiguous repeated periodic content and publish only diagnosis.
 a=d/'tone.wav';wav(a,[int(9000*math.sin(i*2*math.pi*400/48000)) for i in range(n)]);call('sync-audio','--reference',a,'--target',a,'--search-seconds',1,'--out',d/'ambiguous.json','--aligned',d/'no.wav',ok=False);assert not (d/'no.wav').exists()
 # An amplitude-modulated tone + noise is a provider regression fixture, not a voice-quality benchmark.
 p=d/'dialogue.wav';wav(p,[int(4000*math.sin(i*2*math.pi*220/48000)*(0.4+0.35*math.sin(i*2*math.pi*2/48000))+900*math.sin(i*2*math.pi*40/48000)+rng.uniform(-250,250)) for i in range(n)]);v=call('voice-master','--input',p,'--profile','balanced','--lufs',-16,'--out',d/'clean.wav');j=json.loads(v.stdout);assert abs(float(j['output_measurement']['input_i'])+16)<=1 and float(j['output_measurement']['input_tp'])<=-1.3
 print('0.8.6 audio integration gate passed')
