"""Compiled integration gates; requires Rust executable, FFmpeg, ffprobe. No audio device assumed."""
import subprocess as sp,tempfile,pathlib,json,hashlib,sys,os
ROOT=pathlib.Path(__file__).resolve().parents[1]; EXE=pathlib.Path(sys.argv[1]).resolve()
def run(*a):return sp.run([str(EXE),*map(str,a)],capture_output=True,text=True,check=True)
def ff(*a):sp.run(['ffmpeg','-v','error','-nostdin',*map(str,a)],check=True)
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
with tempfile.TemporaryDirectory() as td:
 d=pathlib.Path(td);music=d/'music.wav';video=d/'video.mp4';ff('-f','lavfi','-i','sine=f=440:r=48000:d=4',music);ff('-f','lavfi','-i','testsrc2=s=160x90:r=30:d=4','-vf','setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709','-c:v','libx264','-x264-params','colorprim=bt709:transfer=bt709:colormatrix=bt709','-g','30','-bf','2','-threads','1','-movflags','+write_colr',video)
 aid=sha(video);p={'schema':1,'seed':1,'tone':'prueba','profile':{'width':160,'height':90,'fps':{'num':30,'den':1}},'music':str(music),'music_map':{'schema':1,'hash':sha(music),'analyzer':'fixture','sample_rate':48000,'duration':192000,'bpm':None,'confidence':0,'meter_candidate':None,'beats':[],'energy':[],'sections':[]},'assets':[{'id':aid,'path':str(video),'map':{'schema':1,'hash':aid,'analyzer':'fixture','duration':192000,'motion':[],'scene_candidates':[],'voice_candidates':[],'has_audio':False}}],'tracks':[{'id':1,'kind':'video','clips':[{'id':1,'asset_id':aid,'start_frame':0,'frames':90,'source_start':0,'locked':False}]}],'commands':[],'notes':[]};proj=d/'project.json';proj.write_text(json.dumps(p))
 master=d/'master';run('adaptive-master','--project',proj,'--out',master);assert len((master/'clip-1.cube').read_text().splitlines())==33**3+3
 style=d/'retimed.json';run('retime-style','--project',proj,'--style',master/'style.json','--clip',1,'--ramp',ROOT/'examples/speed-ramp.json','--out',style)
 framed=d/'framed.json';run('reframe','--project',proj,'--style',style,'--clip',1,'--trajectory',ROOT/'examples/subject-trajectory.json','--out',framed)
 run('proof-frame','--project',proj,'--style',framed,'--frame',30,'--max-side',80,'--out',d/'proof.ppm');assert (d/'proof.ppm').read_bytes().startswith(b'P6\n80 44\n255\n')
 run('linear-render','--project',proj,'--style',framed,'--audio','music-only','--gpu','cpu','--out',d/'final.mp4');assert sha(video)==aid
 run('hdr-conform','--input',video,'--settings',ROOT/'examples/hdr-delivery.json','--out',d/'pq.mp4');assert (d/'pq.mp4').stat().st_size>1000
 if os.environ.get('BYM_TEST_GPU')=='1':
  run('gpu-check','--gpu','gpu');s=json.loads(framed.read_text());s['vignette']=True;s['color_layers']=[{'name':'GPU exposure','look':{'exposure_ev':0.5}}];s['render']={'provider':'gpu','tile_size':64};g=d/'gpu.json';g.write_text(json.dumps(s));run('proof-frame','--project',proj,'--style',g,'--frame',15,'--max-side',80,'--out',d/'gpu.ppm');s['render']['provider']='cpu';g.write_text(json.dumps(s));run('proof-frame','--project',proj,'--style',g,'--frame',15,'--max-side',80,'--out',d/'cpu.ppm');a=(d/'gpu.ppm').read_bytes().split(b'\n',3)[3];b=(d/'cpu.ppm').read_bytes().split(b'\n',3)[3];assert max(abs(x-y) for x,y in zip(a,b))<=1
 print('0.8.4 compiled integration passed')
