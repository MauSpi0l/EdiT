"""Compiled CLI integration tests; require the douno executable, FFmpeg. No GPU assumed."""
import json,tempfile,pathlib,sys,subprocess as sp,hashlib
ROOT=pathlib.Path(__file__).resolve().parents[1];EXE=pathlib.Path(sys.argv[1]).resolve()
def run(*a):return sp.run([str(EXE),*map(str,a)],capture_output=True,text=True,check=True)
def ff(*a):sp.run(['ffmpeg','-v','error','-nostdin',*map(str,a)],check=True)
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def pixels(p):return p.read_bytes().split(b'\n',3)[3]
with tempfile.TemporaryDirectory() as tmp:
 d=pathlib.Path(tmp);style=ROOT/'examples/motion-style.json';run('motion-check','--style',style)
 for f in [0,35,100]:run('motion-frame','--style',style,'--width',160,'--height',90,'--frame',f,'--out',d/f'm{f}.ppm')
 assert any(pixels(d/'m35.ppm')) and not any(pixels(d/'m100.ppm'))
 music=d/'music.wav';video=d/'video.mp4';ff('-f','lavfi','-i','sine=f=440:r=48000:d=4',music);ff('-f','lavfi','-i','testsrc2=s=160x90:r=30:d=4','-vf','setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709','-c:v','libx264','-threads','1','-movflags','+write_colr',video)
 aid=sha(video);p={'schema':1,'seed':1,'tone':'prueba','profile':{'width':160,'height':90,'fps':{'num':30,'den':1}},'music':str(music),'music_map':{'schema':1,'hash':sha(music),'analyzer':'fixture','sample_rate':48000,'duration':192000,'bpm':None,'confidence':0,'meter_candidate':None,'beats':[],'energy':[],'sections':[]},'assets':[{'id':aid,'path':str(video),'map':{'schema':1,'hash':aid,'analyzer':'fixture','duration':192000,'motion':[],'scene_candidates':[],'voice_candidates':[],'has_audio':False}}],'tracks':[{'id':1,'kind':'video','clips':[{'id':1,'asset_id':aid,'start_frame':0,'frames':90,'source_start':0,'locked':False}]}],'commands':[],'notes':[]}
 proj=d/'project.json';proj.write_text(json.dumps(p));(d/'reel-02.project.json').write_text(json.dumps(p))
 r=json.loads(run('production-check','--project',proj,'--manifest',ROOT/'examples/production-manifest.json').stdout);assert r['linked']==1 and r['shots']==2
 assembly=d/'assembly.json';assembly.write_text(json.dumps({'schema':1,'name':'Test','sequences':[{'id':'reel1','project':'project.json'},{'id':'reel2','project':'reel-02.project.json'}]}));r=json.loads(run('production-assembly','--manifest',assembly).stdout);assert r['total_samples']==288000
 run('linear-frame','--project',proj,'--frame',35,'--max-side',160,'--gpu','cpu','--out',d/'base.ppm')
 run('linear-frame','--project',proj,'--style',style,'--frame',35,'--max-side',160,'--gpu','cpu','--out',d/'motion.ppm')
 assert pixels(d/'base.ppm')!=pixels(d/'motion.ppm')
 run('proof-frame','--project',proj,'--style',style,'--frame',35,'--max-side',160,'--out',d/'proof.ppm');a=pixels(d/'motion.ppm');b=pixels(d/'proof.ppm');assert len(a)==len(b) and max(abs(x-y) for x,y in zip(a,b))<=1
 run('linear-render','--project',proj,'--style',style,'--gpu','cpu','--out',d/'final.mp4');assert sha(video)==aid
 print('0.8.5 compiled motion + production integration passed')
