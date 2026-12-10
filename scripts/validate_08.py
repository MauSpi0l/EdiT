"""0.8 integration gate for compiled binary; run after cargo build --release. No downloaded assets."""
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
    path=d/'project.json';path.write_text(json.dumps(proj));style=d/'style.json';style.write_text(json.dumps({'layers':{'2':{'opacity':1.0}}}));out=d/'linear.mp4';run('linear-render','--project',path,'--style',style,'--assume-sdr','true','--out',out,'--memory-mib',128);run('verify','--project',path,'--out',out)
    def pixel(t):return list(sp.check_output(['ffmpeg','-v','error','-ss',str(t),'-i',str(out),'-frames:v','1','-vf','scale=1:1:in_color_matrix=bt709','-pix_fmt','rgb24','-f','rawvideo','pipe:1'])[:3])
    p=[pixel(x) for x in (.5,1.5,2.5,3.5)];assert max(p[0])<15 and p[1][0]>200 and p[2][0]>120 and p[2][2]>120 and p[3][0]>200,p
    for f in [0,61]:run('linear-frame','--project',path,'--style',style,'--assume-sdr','true','--frame',f,'--out',d/f'{f}.ppm','--max-side',96,'--memory-mib',128)
    proc=sp.run([str(exe),'linear-scrub','--project',str(path),'--style',str(style),'--assume-sdr','true','--out',str(d/'scrub'),'--max-side','96','--memory-mib','128'],input='{"id":1,"frame":0}\n{"id":2,"frame":61}\nquit\n',text=True,capture_output=True,check=True);msgs=[json.loads(l) for l in proc.stdout.splitlines()];assert any(m.get('type')=='frame' and m.get('id')==2 for m in msgs),msgs
    assert hash_(base)==aa[0]['id'] and hash_(upper)==aa[1]['id'];print(json.dumps({'compiled_integration_passed':True,'pixels':p,'scrub':msgs},indent=2))

    # Preset catalog, editable layers and color applied by the shared compositor.
    catalog=json.loads(sp.check_output([str(exe),'look-list'],text=True));assert len(catalog)==36
    look=d/'look.json';run('look-style','--look','electric','--strength','0.8','--out',look)
    style_data=json.loads(look.read_text());assert style_data['color_layers'][0]['strength']>0.79
    original=d/'neutral.ppm';modified=d/'electric.ppm';run('linear-frame','--project',path,'--frame',45,'--assume-sdr','true','--max-side',96,'--out',original);run('linear-frame','--project',path,'--frame',45,'--style',look,'--assume-sdr','true','--max-side',96,'--out',modified)
    # A pure red source may not change for a creative look; force a deterministic exposure change.
    style_data['color_layers']=[{'name':'timed exposure','start_frame':40,'end_frame':50,'look':{'exposure_ev':-2.0}}];timed=d/'timed.json';timed.write_text(json.dumps(style_data));inside=d/'inside.ppm';outside=d/'outside.ppm';ref=d/'ref.ppm';run('linear-frame','--project',path,'--frame',45,'--style',timed,'--assume-sdr','true','--max-side',96,'--out',inside);run('linear-frame','--project',path,'--frame',55,'--style',timed,'--assume-sdr','true','--max-side',96,'--out',outside);run('linear-frame','--project',path,'--frame',55,'--assume-sdr','true','--max-side',96,'--out',ref);assert original.read_bytes()!=inside.read_bytes() and outside.read_bytes()==ref.read_bytes()
    # Shared export path applies the timed look too.
    graded=d/'graded.mp4';run('linear-render','--project',path,'--style',timed,'--assume-sdr','true','--out',graded,'--memory-mib',128);run('verify','--project',path,'--out',graded)
    assert graded.read_bytes()!=out.read_bytes()
    # Interactive repeat seeks should hit the exact frame cache, not just overwrite a pending request.
    proc=sp.Popen([str(exe),'linear-scrub','--project',str(path),'--assume-sdr','true','--out',str(d/'cache-scrub'),'--max-side','96','--memory-mib','128'],stdin=sp.PIPE,stdout=sp.PIPE,text=True,bufsize=1)
    try:
        assert json.loads(proc.stdout.readline())['type']=='ready'
        for i in (1,2):
            proc.stdin.write(json.dumps({'frame':45,'id':i})+'\n');proc.stdin.flush();m=json.loads(proc.stdout.readline());assert m['type']=='frame',m
            if i==2:assert m['cache_hits']>=1,m
        proc.stdin.write('quit\n');proc.stdin.flush();assert proc.wait(timeout=30)==0
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
    print('0.8 compiled integration: look stack, timed adjustment, export, exact preview cache')
