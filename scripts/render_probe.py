"""Independent FFmpeg filter-graph check; DOES NOT run Rust or validate autocut."""
import pathlib, subprocess, sys, json, time
root=pathlib.Path(sys.argv[1]).resolve(); clips=sorted((root/'media').glob('*.mp4'))
assert len(clips)==5
for draft in (True,False):
 w,h=(480,270) if draft else (1920,1080); args=['ffmpeg','-v','error','-nostdin','-y','-filter_complex_threads','1']; filters=[]; concat=''
 for i,c in enumerate(clips):
  args+=['-ss','0.000000000','-t','6.000000000','-i',str(c)]
  filters += [f'[{i}:v]fps=30,scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p,tpad=stop_mode=clone:stop_duration=1,trim=end_frame=180,setpts=PTS-STARTPTS[v{i}]',f'anullsrc=r=48000:cl=stereo,atrim=duration=6.000000000,asetpts=PTS-STARTPTS[a{i}]']; concat+=f'[v{i}][a{i}]'
 args+=['-i',str(root/'music.wav')]; filters += [f'{concat}concat=n=5:v=1:a=1[v][original]','[5:a]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration=30.000000000,volume=0.9[music]','[original][music]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.95[a]']
 out=root/('probe-draft.mp4' if draft else 'probe-final.mp4'); start=time.monotonic()
 subprocess.run(args+['-filter_complex',';'.join(filters),'-map','[v]','-map','[a]','-r','30','-c:v','mpeg4','-q:v','7' if draft else '3','-c:a','aac','-b:a','160k','-t','30.000000000','-movflags','+faststart',str(out)],check=True)
 meta=json.loads(subprocess.check_output(['ffprobe','-v','error','-show_streams','-show_format','-of','json',str(out)])); v=next(s for s in meta['streams'] if s['codec_type']=='video'); a=next(s for s in meta['streams'] if s['codec_type']=='audio'); assert (v['width'],v['height'],int(v['nb_frames']))==(w,h,900); assert abs(float(meta['format']['duration'])-30)<.05
 print(json.dumps({'file':out.name,'width':w,'height':h,'frames':900,'duration':meta['format']['duration'],'audio':a['codec_name'],'elapsed_s':round(time.monotonic()-start,2)}))
