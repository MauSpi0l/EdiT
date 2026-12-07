"""Independent numerical and FFmpeg contract checks, NOT Rust executable tests."""
import json, math, subprocess, tempfile, pathlib, hashlib, re
import numpy as np
ROOT=pathlib.Path(__file__).resolve().parents[1]
def run(*a):
    return subprocess.run(list(map(str,a)),capture_output=True,check=True)
def loud(p,filters):
    t=run('ffmpeg','-hide_banner','-nostdin','-i',p,'-map','0:a:0','-vn','-af',filters,'-f','null','-').stderr.decode()
    return json.loads(t[t.rfind('{'):t.rfind('}')+1])
with tempfile.TemporaryDirectory() as d:
    d=pathlib.Path(d); inp=d/'noisy.wav'; out=d/'master.wav'
    run('ffmpeg','-v','error','-f','lavfi','-i','aevalsrc=0.05*sin(2*PI*440*t)+0.02*sin(2*PI*35*t)+0.003*sin(2*PI*8100*t):s=48000:d=6','-c:a','pcm_s24le',inp)
    clean='highpass=f=80,afftdn=nr=10:nf=-45:tn=1'; norm='loudnorm=I=-16:TP=-1.5:LRA=11'; first=loud(inp,clean+','+norm+':print_format=json')
    pass2=norm+''.join(':'+a+'='+first[b] for a,b in [('measured_I','input_i'),('measured_TP','input_tp'),('measured_LRA','input_lra'),('measured_thresh','input_thresh'),('offset','target_offset')])+':linear=true:print_format=json'
    run('ffmpeg','-v','error','-i',inp,'-af',clean+','+pass2,'-ar','48000','-c:a','pcm_s24le',out)
    after=loud(out,norm+':print_format=json'); assert abs(float(after['input_i'])+16)<0.7 and float(after['input_tp'])<=-1.4
    def samples(path):return np.frombuffer(run('ffmpeg','-v','error','-i',path,'-f','f32le','-ac','1','-ar','48000','pipe:1').stdout,dtype='<f4')
    def rel(x):
        x=x[48000:240000]; a=np.abs(np.fft.rfft(x)); return float(20*np.log10(a[35*4]/a[440*4]))
    rumble_before=rel(samples(inp));rumble_after=rel(samples(out)); assert rumble_after<rumble_before-6
    video=d/'gop.mp4';run('ffmpeg','-v','error','-f','lavfi','-i','testsrc2=s=160x90:r=30:d=6','-c:v','libx264','-g','30','-keyint_min','30','-sc_threshold','0','-bf','2','-threads','1','-pix_fmt','yuv420p',video)
    frames=json.loads(run('ffprobe','-v','error','-select_streams','v:0','-show_frames','-show_streams','-show_entries','frame=key_frame,pts:stream=time_base','-of','json',video).stdout); pts=[f['pts'] for f in frames['frames']]; keys=[i for i,f in enumerate(frames['frames']) if f['key_frame']==1]; n,den=map(int,frames['streams'][0]['time_base'].split('/'))
    def raw(anchor):
        args=['ffmpeg','-v','info','-copyts','-noautorotate','-threads','1'];
        if anchor:args+=['-seek_timestamp','1','-noaccurate_seek','-ss',f'{math.floor(pts[anchor]*n*1e6/den)/1e6:.6f}']
        p=run(*args,'-i',video,'-an','-filter_threads','1','-vf','showinfo,scale=160:90:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=rgba64le','-fps_mode','passthrough','-threads','1','-f','rawvideo','pipe:1'); ts=[int(x) for x in re.findall(r'Parsed_showinfo[^\n]+?\bn:\s*\d+\s+pts:\s*(-?\d+)',p.stderr.decode())]; a=np.frombuffer(p.stdout,dtype=np.uint8).reshape(-1,160*90*8);assert len(ts)==len(a);return ts,a
    t0,a0=raw(0); assert t0==pts; checks=[]
    for k in keys[1:]:
        ts,a=raw(k); j=pts.index(ts[0]); assert ts==pts[j:j+len(ts)]; same=bool(np.array_equal(a,a0[j:j+len(a)]));assert same;checks.append({'anchor_ordinal':k,'decoded_first_ordinal':j,'matched_frames':len(a),'byte_equal':same})
    # Reference implementations of PQ and NCC
    m1,m2,c1,c2,c3=2610/16384,2523/32,3424/4096,2413/128,2392/128
    levels=np.linspace(0,10000,10001); y=levels/10000; v=((c1+c2*y**m1)/(1+c3*y**m1))**m2; p=v**(1/m2); back=10000*(np.maximum(p-c1,0)/(c2-c3*p))**(1/m1); err=float(np.max(abs(levels-back)));assert err<1e-6
    rng=np.random.default_rng(42); a=np.zeros((48,64)); b=a.copy();a[15:26,15:26]=rng.integers(0,255,(11,11));b[17:28,19:30]=a[15:26,15:26]+8; template=a[15:26,15:26].flatten(); scores=[]
    for yy in range(12,29):
        for xx in range(12,29):
            patch=b[yy-5:yy+6,xx-5:xx+6].flatten();score=np.corrcoef(template,patch)[0,1] if patch.std()>2 else -1;scores.append((float(score),xx,yy))
    scores.sort(reverse=True);score,x,y=scores[0];assert (x,y)==(24,22) and score>.999
    report={'scope':'Independent Python/FFmpeg; Rust and GPU NOT executed','audio':{'input_lufs_after_cleanup':first['input_i'],'output_lufs':after['input_i'],'output_true_peak_dbtp':after['input_tp'],'relative_rumble_before_db':rumble_before,'relative_rumble_after_db':rumble_after},'gop':{'frames':len(pts),'keyframes':keys,'seeks':checks},'pq':{'samples':len(levels),'max_roundtrip_nits':err},'tracking':{'translation_px':[4,2],'recovered_center':[x,y],'score':score}}
(ROOT/'docs/probe-083.json').write_text(json.dumps(report,indent=2));print(json.dumps(report,indent=2))
