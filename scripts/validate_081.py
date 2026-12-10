"""0.8.1 integration gate for compiled binary; run after cargo build --release. No downloaded assets."""
import subprocess as sp, tempfile, pathlib, json, hashlib, os, sys
root=pathlib.Path(__file__).resolve().parent.parent
exe=pathlib.Path(sys.argv[1]).resolve() if len(sys.argv)>1 else root/'target/release'/('douno.exe' if os.name=='nt' else 'douno')
def ff(*args): sp.run(['ffmpeg','-v','error','-nostdin',*map(str,args)],check=True)
def run(*args): sp.run([str(exe),*map(str,args)],check=True)
def hash_(p):return hashlib.sha256(p.read_bytes()).hexdigest()
with tempfile.TemporaryDirectory() as tmp:
    d=pathlib.Path(tmp); music=d/'music.wav'; base=d/'base.mp4'; upper=d/'overlay.mkv'
    ff('-f','lavfi','-i','sine=f=440:r=48000:d=4',music)
    ff('-f','lavfi','-i','color=red:s=96x54:r=30:d=4','-vf',"select='not(mod(n,3))+not(mod(n,7))',setpts=PTS+12",'-fps_mode','vfr','-c:v','mpeg4','-bf','2','-movflags','+write_colr','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv',base)
    ff('-f','lavfi','-i','color=blue@0.5:s=96x54:r=30:d=4,format=rgba','-c:v','ffv1','-pix_fmt','bgra',upper)
    def asset(p):
        ident=hash_(p);return {'id':ident,'path':str(p),'map':{'schema':1,'hash':ident,'analyzer':'fixture','duration':192000,'motion':[],'scene_candidates':[],'voice_candidates':[],'has_audio':False}}
    aa=[asset(base),asset(upper)]; proj={'schema':1,'seed':1,'tone':'prueba','profile':{'width':96,'height':54,'fps':{'num':30,'den':1}},'music':str(music),'music_map':{'schema':1,'hash':hash_(music),'analyzer':'fixture','sample_rate':48000,'duration':192000,'bpm':None,'confidence':0,'meter_candidate':None,'beats':[],'energy':[],'sections':[]},'assets':aa,'tracks':[{'id':1,'kind':'video','clips':[{'id':1,'asset_id':aa[0]['id'],'start_frame':30,'frames':90,'source_start':0,'locked':False}]},{'id':2,'kind':'video','clips':[{'id':2,'asset_id':aa[1]['id'],'start_frame':60,'frames':30,'source_start':0,'locked':False}]}],'commands':[],'notes':[]}
    path=d/'project.json';path.write_text(json.dumps(proj))
    assert len(json.loads(sp.check_output([str(exe),'look-list'],text=True)))==36
    assert len(json.loads(sp.check_output([str(exe),'layer-list'],text=True)))==16
    style=d/'pro.json';run('look-style','--look','commercial-pop','--out',style)
    pro=json.loads(style.read_text());assert any(l.get('pro') for l in pro['color_layers']);pro['spatial']={'radius':4,'detail':0.3,'bloom':0.2,'halation':0.1};pro['blur']=2;pro['sharpen']=.4;pro['grain']=3;pro['groups']={'camera-a':[{'name':'Camera trim','look':{'exposure_ev':-.2}}]};pro['clip_groups']={'1':'camera-a'};style.write_text(json.dumps(pro))
    # Tile parity for whole-frame-size tile vs small tile, with the same spatial effects and seeded grain.
    args=('linear-frame','--project',path,'--style',style,'--assume-sdr','true','--frame',65,'--max-side',96,'--memory-mib',128,'--gpu','cpu')
    run(*args,'--tile-size',32,'--out',d/'tiled.ppm');run(*args,'--tile-size',256,'--out',d/'full.ppm')
    def ppm(p):return p.read_bytes().split(b'\n',3)[3]
    a,b=ppm(d/'tiled.ppm'),ppm(d/'full.ppm');assert len(a)==len(b) and max(abs(x-y) for x,y in zip(a,b))<=1
    # Native proxy is read directly by the tiled frame path. The same low-resolution source is expected.
    cache=d/'proxy';run('compressed-proxy','--project',path,'--cache',cache,'--max-side',96,'--assume-sdr','true','--disk-mib',64)
    report=json.loads(sp.check_output([str(exe),*map(str,args),'--tile-size','32','--compressed-proxy-dir',str(cache),'--out',str(d/'proxy.ppm')],text=True));assert report['compressed_proxy_reads']==2 and report['decoder_opens']==0
    assert ppm(d/'proxy.ppm')==a
    # Manifest tampering is rejected; never silently use incorrect PTS.
    manifest=next(cache.glob('*/index.json'));m=json.loads(manifest.read_text());m['pts'][0]+=1;manifest.write_text(json.dumps(m));bad=sp.run([str(exe),*map(str,args),'--tile-size','32','--compressed-proxy-dir',str(cache),'--out',str(d/'bad.ppm')],capture_output=True);assert bad.returncode!=0 and not (d/'bad.ppm').exists()
    # Export still uses original sources, including when a proxy root is configured.
    out=d/'tiled.mp4';run('linear-render','--project',path,'--style',style,'--assume-sdr','true','--tile-size',32,'--gpu','cpu','--compressed-proxy-dir',cache,'--memory-mib',128,'--out',out);run('verify','--project',path,'--out',out)
    proj['music_map']['beats']=[{'sample':48000,'confidence':.9,'downbeat_candidate':True}];path.write_text(json.dumps(proj));rhythm=d/'rhythm.json';run('music-color','--project',path,'--style',style,'--amount',.6,'--out',rhythm);assert json.loads(rhythm.read_text())['color_layers'][-1]['strength_keys']
    run('gpu-check','--gpu','cpu')
    if os.environ.get('BYM_TEST_GPU')=='1':
        run('gpu-check','--gpu','gpu');run('linear-frame','--project',path,'--style',style,'--assume-sdr','true','--frame',65,'--max-side',96,'--gpu','gpu','--out',d/'gpu.ppm');assert max(abs(x-y) for x,y in zip(ppm(d/'gpu.ppm'),b))<=1
    print('0.8.1 compiled integration passed: pro color, tiles, proxy direct seek, tamper rejection, export, rhythm')
