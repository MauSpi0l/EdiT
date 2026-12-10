"""Independent checks of external command contracts, not Rust implementation tests."""
import tempfile, subprocess, pathlib, json, hashlib, re, time, wave, struct, math, bisect

def run(args, **kw): return subprocess.run(args,check=True, capture_output=True,**kw)
def ff(*args, **kw): return run(['ffmpeg','-hide_banner','-y',*args], **kw)
def probe(p, *args): return json.loads(run(['ffprobe','-v','error',*args,'-of','json',str(p)]).stdout)
with tempfile.TemporaryDirectory() as tmp:
 p=pathlib.Path(tmp); src=p/'variable.mp4';raw=p/'frames.rgb';music=p/'music.wav';movie=p/'playback.mp4';n=160*90*3
 ff('-v','error','-f','lavfi','-i','testsrc2=s=160x90:r=30:d=2','-vf',"select='not(mod(n,3))+not(mod(n,7))'",'-fps_mode','vfr','-c:v','mpeg4','-bf','2','-q:v','2','-output_ts_offset','2',str(src))
 original=hashlib.sha256(src.read_bytes()).hexdigest()
 idx=probe(src,'-select_streams','v:0','-show_frames','-show_streams','-show_entries','stream=time_base:frame=pts,duration,pkt_duration')
 pts=[int(f['pts']) for f in idx['frames']];num,den=map(int,idx['streams'][0]['time_base'].split('/'));end=pts[-1]+int(idx['frames'][-1].get('duration',idx['frames'][-1].get('pkt_duration')));assert len(set(b-a for a,b in zip(pts,pts[1:])))>1
 start=time.perf_counter();log=ff('-loglevel','info','-nostdin','-copyts','-noautorotate','-i',str(src),'-map','0:v:0','-an','-sn','-dn','-filter_threads','1','-vf','showinfo,scale=160:90:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=160:90:(ow-iw)/2:(oh-ih)/2,setsar=1,format=rgb24','-fps_mode','passthrough','-frames:v',str(len(pts)+1),'-threads','1','-f','rawvideo',str(raw)).stderr.decode();secs=time.perf_counter()-start
 actual=[int(x) for x in re.findall(r'Parsed_showinfo[^\n]*? n:\s*\d+ pts:\s*(-?\d+)',log)];assert actual==pts,(actual,pts);assert f'time_base: {num}/{den}' in log
 data=raw.read_bytes();assert len(data)==len(pts)*n;assert hashlib.sha256(src.read_bytes()).hexdigest()==original
 # Independently reconstruct source selection at 30 fps with exact rational comparison.
 ts=[(v-pts[0])*num*48000 for v in pts];samples=[i*1600 for i in range(((end-pts[0])*num*30)//den)];ordinals=[bisect.bisect_right(ts,s*den)-1 for s in samples];assert len(set(ordinals))==len(pts);assert all(a<=b for a,b in zip(ordinals,ordinals[1:]));assert len(samples)>len(pts)
 with wave.open(str(music),'wb') as w:
  w.setnchannels(1);w.setsampwidth(2);w.setframerate(48000);w.writeframes(b''.join(struct.pack('<h',int(5000*math.sin(2*math.pi*220*i/48000))) for i in range(len(samples)*1600)))
 frames=b''.join(data[i*n:(i+1)*n] for i in ordinals);ff('-v','error','-nostdin','-f','rawvideo','-pixel_format','rgb24','-video_size','160x90','-framerate','30','-i','pipe:0','-i',str(music),'-map','0:v:0','-map','1:a:0','-af','apad','-t',str(len(samples)/30),'-c:v','mpeg4','-q:v','5','-pix_fmt','yuv420p','-c:a','aac','-ar','48000','-threads','1',str(movie),input=frames)
 out=probe(movie,'-count_frames','-show_streams');video=next(s for s in out['streams'] if s['codec_type']=='video');audio=next(s for s in out['streams'] if s['codec_type']=='audio');assert int(video['nb_read_frames'])==len(samples)
 # Sidechain compression contract: music tone alone, then sidechain active then silent. Measure music channel only.
 out_pcm=ff('-v','error','-f','lavfi','-i','sine=frequency=220:sample_rate=48000:duration=3','-f','lavfi','-i','sine=frequency=440:sample_rate=48000:duration=3','-filter_complex',"[1:a]volume='if(between(t,1,2),4,0)':eval=frame[side];[0:a][side]sidechaincompress=threshold=0.025:ratio=8:attack=15:release=250[a]",'-map','[a]','-f','f32le','pipe:1').stdout
 vals=struct.unpack('<'+'f'*(len(out_pcm)//4),out_pcm)
 def rms(a,b):
  x=vals[int(a*48000):int(b*48000)];return math.sqrt(sum(v*v for v in x)/len(x))
 levels=[rms(.4,.8),rms(1.4,1.8),rms(2.7,2.95)];assert levels[1]<levels[0]*.7;assert levels[2]>levels[1]
 gpu=subprocess.run(['ffmpeg','-hide_banner','-loglevel','error','-init_hw_device','vulkan=vk:0','-filter_hw_device','vk','-f','lavfi','-i','testsrc2=s=160x90:r=30:d=0.2','-vf','format=yuv420p,hwupload,scale_vulkan=w=80:h=46,hwdownload,format=yuv420p','-f','null','-'],capture_output=True)
 report={'scope':'Independent FFmpeg + Python contract tests; Rust not compiled','vfr':{'pts_count':len(pts),'pts_match':True,'first_pts':pts[0],'time_base':f'{num}/{den}','distinct_intervals':sorted(set(b-a for a,b in zip(pts,pts[1:]))),'raw_bytes':len(data),'decode_seconds':round(secs,4),'source_unchanged':True},'playback':{'video_frames':len(samples),'audio_codec':audio['codec_name'],'fps':video['r_frame_rate']},'ducking':{'rms_before_during_after':levels},'vulkan':{'returncode':gpu.returncode,'available':gpu.returncode==0,'stderr':gpu.stderr.decode()[:700]}}
 print(json.dumps(report,indent=2));pathlib.Path('docs/probe-05.json').write_text(json.dumps(report,indent=2)+'\n')
