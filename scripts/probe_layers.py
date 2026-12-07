"""Independent FFmpeg graph validation, not a Rust integration test.
Creates temporary media; validates gap, overlay ordering, exact frame count and audio delay.
"""
import json, subprocess, tempfile, pathlib, struct, math, time

def run(args, **kw):
    return subprocess.run(args, check=True, capture_output=True, **kw).stdout

def test():
    with tempfile.TemporaryDirectory() as root:
        root=pathlib.Path(root); base=root/'base.mp4'; upper=root/'upper.mp4'; music=root/'music.wav'; out=root/'out.mp4'
        common=['ffmpeg','-v','error','-nostdin','-y']
        run(common+['-f','lavfi','-i','color=c=red:s=320x180:r=30:d=3','-c:v','mpeg4','-q:v','2',str(base)])
        run(common+['-f','lavfi','-i','color=c=blue:s=320x180:r=30:d=3','-f','lavfi','-i','sine=frequency=880:sample_rate=48000:duration=3','-c:v','mpeg4','-q:v','2','-c:a','aac',str(upper)])
        run(common+['-f','lavfi','-i','sine=frequency=220:sample_rate=48000:duration=4','-c:a','pcm_s16le',str(music)])
        # schedule: 0-1 black, 1-2 red, 2-3 blue, 3-4 red; original audio only 2-3.
        filters=['color=c=black:s=320x180:r=30,trim=end_frame=30,setpts=PTS-STARTPTS[v0]']
        args=common+['-filter_complex_threads','1']
        for i,(path,start) in enumerate([(base,0),(upper,0),(base,2)]):
            args+=['-ss',f'{start:.9f}','-t','1.000000000','-i',str(path)]
            filters.append(f'[{i}:v:0]fps=30,scale=320:180:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=320:180:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p,tpad=stop_mode=clone:stop_duration=1,trim=end_frame=30,setpts=PTS-STARTPTS[v{i+1}]')
        filters.append('[v0][v1][v2][v3]concat=n=4:v=1:a=0[v]')
        args+=['-ss','0','-t','1','-i',str(upper),'-i',str(music)]
        filters+=['[3:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration=1,asetpts=PTS-STARTPTS,adelay=96000S:all=1,apad,atrim=duration=4[a0]','[4:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration=4,asetpts=PTS-STARTPTS,volume=0.25[music]','[a0][music]amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.95:latency=1[a]']
        t=time.perf_counter();run(args+['-filter_complex',';'.join(filters),'-map','[v]','-map','[a]','-r','30','-c:v','mpeg4','-q:v','3','-c:a','aac','-b:a','160k','-t','4','-movflags','+faststart',str(out)]);elapsed=time.perf_counter()-t
        meta=json.loads(run(['ffprobe','-v','error','-count_frames','-show_streams','-show_format','-of','json',str(out)])); v=next(s for s in meta['streams'] if s['codec_type']=='video'); a=next(s for s in meta['streams'] if s['codec_type']=='audio');assert int(v['nb_read_frames'])==120;assert abs(float(meta['format']['duration'])-4)<.04;assert a['codec_name']=='aac'
        colors=[]
        for sec in [.5,1.5,2.5,3.5]:
            pix=run(['ffmpeg','-v','error','-ss',str(sec),'-i',str(out),'-frames:v','1','-vf','scale=2:2','-pix_fmt','rgb24','-f','rawvideo','-threads','1','pipe:1']); colors.append(list(pix[:3]))
        assert max(colors[0])<15 and colors[1][0]>200 and colors[2][2]>200 and colors[3][0]>200,colors
        pcm=run(['ffmpeg','-v','error','-i',str(out),'-vn','-ac','1','-ar','48000','-f','f32le','pipe:1']); x=[v[0] for v in struct.iter_unpack('<f',pcm)]
        def rms(a,b):
            seg=x[int(a*48000):int(b*48000)];return math.sqrt(sum(v*v for v in seg)/len(seg))
        quiet,active,after=rms(.25,.75),rms(2.25,2.75),rms(3.25,3.75);assert active>3*quiet and active>3*after,(quiet,active,after)
        return {'scope':'external FFmpeg graph only; not Rust integration','duration_s':float(meta['format']['duration']),'frames':int(v['nb_read_frames']),'resolution':[v['width'],v['height']],'colors_rgb':colors,'audio_rms':[quiet,active,after],'render_seconds':round(elapsed,3),'status':'passed'}
if __name__=='__main__': print(json.dumps(test(),indent=2))
