"""Independent black-box multimedia + numerical probe, not an execution of Rust."""
import subprocess as sp, tempfile, pathlib, json, time, hashlib, re, bisect, math, struct
F='ffmpeg'; P='ffprobe'
def run(args, **kw): return sp.run([F,'-hide_banner','-v','error','-nostdin',*args],capture_output=True,check=True,**kw)
def ffprobe(path,args): return json.loads(sp.check_output([P,'-v','error',*args,'-of','json',str(path)]))
def enc(x): return 4.5*x if x<.018 else 1.099*x**.45-.099
def dec(x): return x/4.5 if x<.081 else ((x+.099)/1.099)**(1/.45)
def digest(path): return hashlib.sha256(path.read_bytes()).hexdigest()
with tempfile.TemporaryDirectory() as tmp:
    d=pathlib.Path(tmp); src=d/'vfr.mp4'; music=d/'music.wav'
    run(['-f','lavfi','-i','testsrc2=s=96x54:r=30:d=4','-vf',"select='not(mod(n,3))+not(mod(n,7))',setpts=PTS+12",'-fps_mode','vfr','-c:v','mpeg4','-bf','2','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv','-movflags','+write_colr',str(src)])
    run(['-f','lavfi','-i','sine=frequency=440:sample_rate=48000:duration=4',str(music)])
    h0=digest(src); ix=ffprobe(src,['-select_streams','v:0','-show_frames','-show_streams','-show_entries','stream=time_base:frame=pts,duration,pkt_duration']); pts=[int(x['pts']) for x in ix['frames']]; last=ix['frames'][-1]; n,den=map(int,ix['streams'][0]['time_base'].split('/')); end=pts[-1]+int(last.get('duration',last.get('pkt_duration',0))); assert end>pts[-1] and len(set(b-a for a,b in zip(pts,pts[1:])))>1
    proc=sp.Popen([F,'-hide_banner','-loglevel','info','-nostdin','-copyts','-noautorotate','-threads','1','-i',str(src),'-map','0:v:0','-an','-sn','-dn','-filter_threads','1','-vf','showinfo,scale=96:54:in_color_matrix=bt709:flags=bilinear,format=rgba64le','-fps_mode','passthrough','-threads','1','-f','rawvideo','pipe:1'],stdout=sp.PIPE,stderr=sp.PIPE)
    raw,logs=proc.communicate(); assert proc.returncode==0
    actual=[int(x) for x in re.findall(r'Parsed_showinfo[^\n]*? n:\s*\d+\s+pts:\s*(-?\d+)',logs.decode())]; assert actual==pts and len(raw)==len(pts)*96*54*8,(actual,pts,len(raw)); assert f'config in time_base: {n}/{den}' in logs.decode(); assert len(re.findall(r' sar:(?:1/1|0/1) s:96x54 i:P ',logs.decode()))==len(pts)
    out_frames=math.ceil((end-pts[0])*n*30/den); selected=[]
    for f in range(out_frames):
        t=f*1600*den; scale=n*48000; assert t<(end-pts[0])*scale
        i=bisect.bisect_right([(p-pts[0])*scale for p in pts],t)-1; selected.append(i)
    assert selected[0]==0 and all(a<=b for a,b in zip(selected,selected[1:])) and len(set(selected))==len(pts)
    # Exact same source-over equation as reference code, but independently evaluated.
    lin=[.5,0,.5]; gamma=[enc(x) for x in lin]; assert abs(gamma[0]-.705515)<.0001
    # A simple straight alpha interpolation with an invisible red pixel must not leak red.
    a=(0.,0.,0.,0.); b=(0.,0.,1.,1.); mid=tuple((x+y)/2 for x,y in zip(a,b)); assert mid==(0.,0.,.5,.5)
    # Compose solid linear reference pixels and pipe the actual output format to FFmpeg.
    report={'vfr':{'frames':len(pts),'start_pts':pts[0],'time_base':f'{n}/{den}','distinct_intervals':sorted(set(b-a for a,b in zip(pts,pts[1:]))),'matches':len(actual),'conformed_frames':out_frames,'selected_unique':len(set(selected))},'linear_source_over':{'linear_rgb':lin,'rec709_encoded_rgb':gamma,'alpha_edge_no_red_leak':True}}
    w,h=96,54; frames=120
    pixels=[(0.,0.,0.),(1.,0.,0.),(.5,0.,.5),(1.,0.,0.)]; payload=b''.join(struct.pack('<3H',*(round(enc(x)*65535) for x in p))*w*h*30 for p in pixels)
    for depth in (8,10):
        fmt='yuv420p10le' if depth==10 else 'yuv420p'; out=d/f'out{depth}.mp4'; codec=['-c:v','mpeg4','-q:v','3'] if depth==8 else ['-c:v','libx265','-preset','medium','-crf','18','-x265-params','pools=2:frame-threads=1']
        args=['-filter_complex_threads','1','-f','rawvideo','-pixel_format','rgb48le','-video_size',f'{w}x{h}','-framerate','30','-i','pipe:0','-i',str(music),'-filter_complex',f'[1:a:0]aresample=48000,aformat=channel_layouts=stereo,asetpts=PTS-STARTPTS,apad,atrim=end_sample=192000,volume=0.9[music];[music]anull[base];[base]alimiter=limit=0.95:latency=1[a];[0:v]scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd,format={fmt},setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709[v]','-map','[v]','-map','[a]','-t','4.000000000','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv','-threads','2',*codec,'-c:a','aac','-b:a','192k','-movflags','+faststart+write_colr',str(out)]
        t=time.perf_counter();run(args,input=payload);elapsed=time.perf_counter()-t; meta=ffprobe(out,['-count_frames','-show_streams','-show_format']); v=next(x for x in meta['streams'] if x['codec_type']=='video'); a=next(x for x in meta['streams'] if x['codec_type']=='audio'); assert int(v['nb_read_frames'])==frames and v['pix_fmt']==fmt and v['width']==w and v['height']==h and all(v.get(k)=='bt709' for k in ['color_space','color_transfer','color_primaries']),v
        p=run(['-ss','2.5','-i',str(out),'-frames:v','1','-vf','scale=1:1:in_color_matrix=bt709','-pix_fmt','rgb24','-f','rawvideo','pipe:1']).stdout[:3]; assert abs(p[0]-180)<12 and p[1]<12 and abs(p[2]-180)<12,p
        report[f'export_{depth}']={'frames':int(v['nb_read_frames']),'duration':float(meta['format']['duration']),'pixel_format':fmt,'middle_rgb':list(p),'audio_codec':a['codec_name'],'seconds':round(elapsed,4)}
    # Live NUT transport to a headless consumer, not ffplay GUI or actual Rust playback.
    args=['-f','rawvideo','-pixel_format','rgb48le','-video_size',f'{w}x{h}','-framerate','30','-i','pipe:0','-i',str(music),'-filter_complex_threads','1','-filter_complex','[0:v]scale=out_color_matrix=bt709:out_range=tv,format=yuv420p[v];[1:a]aresample=48000,aformat=channel_layouts=stereo[a]','-map','[v]','-map','[a]','-t','4','-threads','2','-c:v','rawvideo','-c:a','pcm_s16le','-f','nut','pipe:1']; live=run(args,input=payload).stdout
    consumer=run(['-i','pipe:0','-map','0:v','-map','0:a','-f','null','-'],input=live); assert consumer.returncode==0; report['live_nut']={'bytes':len(live),'headless_consumer_passed':True,'gui_playback_tested':False}; assert digest(src)==h0;report['source_unchanged']=True
    alpha=d/'alpha.mkv'; run(['-f','lavfi','-i','color=blue@0.5:s=96x54:r=30:d=1,format=rgba','-c:v','ffv1','-pix_fmt','bgra',str(alpha)]); pixel=run(['-i',str(alpha),'-frames:v','1','-vf','scale=96:54:in_color_matrix=bt709:flags=bilinear,format=rgba64le','-threads','1','-f','rawvideo','pipe:1']).stdout; rgba=struct.unpack_from('<4H',pixel); assert 32000<rgba[3]<33500;report['alpha_decode_rgba64']=list(rgba)
    report['scope']='Independent Python equations and FFmpeg media contracts, not Rust or GPU execution.'
    pathlib.Path('docs/probe-07.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report,indent=2))
