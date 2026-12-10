"""Independent FFmpeg graph probe. Not an execution of Rust. Generates all assets."""
import subprocess as sp, tempfile, pathlib, json, time, shutil, hashlib, math
F=shutil.which('ffmpeg'); P=shutil.which('ffprobe')
def run(args,cwd=None,check=True):
    return sp.run([F,'-hide_banner','-v','error','-nostdin',*args],cwd=cwd,capture_output=True,check=check)
def info(path):
    return json.loads(sp.check_output([P,'-v','error','-count_frames','-show_streams','-of','json',str(path)]))['streams']
def decode(path,t):
    a=run(['-ss',str(t),'-i',str(path),'-frames:v','1','-vf','scale=1:1','-pix_fmt','rgb24','-f','rawvideo','-']).stdout
    return list(a[:3])
with tempfile.TemporaryDirectory() as tmp:
    d=pathlib.Path(tmp)
    for name,color in [('red','red'),('blue','blue')]:
        run(['-f','lavfi','-i',f'color={color}:s=320x180:r=30:d=4','-c:v','mpeg4','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv',str(d/(name+'.mp4'))])
    run(['-f','lavfi','-i','sine=f=440:r=48000:d=4',str(d/'music.wav')]);
    # Identity cube using red-fast ordering; test 16-bit LUT path then 8/10 bit SDR outputs.
    (d/'grade.cube').write_text('LUT_3D_SIZE 2\n'+''.join(f'{r} {g} {b}\n' for b in range(2) for g in range(2) for r in range(2)))
    report={}
    for depth in [8,10]:
        fmt='yuv420p10le' if depth==10 else 'yuv420p'; w,h=320,180
        args=['-filter_complex_threads','1']; filters=[]; labels=''; idx=0
        for part,ls in enumerate([[],[('red',1)],[('red',1),('blue',.5)],[('red',1)]]):
            prev=f'base{part}';filters.append(f'color=black:s={w}x{h}:r=30,format={fmt},trim=end_frame=30,setpts=PTS-STARTPTS[{prev}]')
            for name,opacity in ls:
                args+=['-threads','1','-i',str(d/(name+'.mp4'))]
                filters.append(f'[{idx}:v]fps=30,scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:out_color_matrix=bt709:out_range=tv,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,eq=brightness=0:saturation=1,format={fmt},tpad=stop_mode=clone:stop_duration=1,trim=end_frame=30,setpts=PTS-STARTPTS[layer{idx}]')
                filters.append(f'[layer{idx}][{prev}]blend=all_mode=normal:all_opacity={opacity}:shortest=1[mix{idx}]');prev=f'mix{idx}';idx+=1
            filters.append(f'[{prev}]null[part{part}]');labels+=f'[part{part}]'
        filters.append(f'{labels}concat=n=4:v=1:a=0[sequence]')
        filters.append(f'[sequence]gblur=sigma=0.7,scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=gbrp16le,lut3d=file=grade.cube:interp=tetrahedral,scale=out_color_matrix=bt709:out_range=tv,format={fmt},setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709[v]')
        args+=['-i',str(d/'music.wav')];filters.append(f'[{idx}:a]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration=4,asetpts=PTS-STARTPTS,alimiter=limit=0.95:latency=1[a]')
        out=d/f'render{depth}.mp4';args+=['-filter_complex',';'.join(filters),'-map','[v]','-map','[a]','-r','30','-t','4','-threads','1']
        args+=(['-c:v','mpeg4','-q:v','3'] if depth==8 else ['-c:v','libx265','-preset','ultrafast','-crf','18','-x265-params','pools=1:frame-threads=1:log-level=error'])
        args+=['-pix_fmt',fmt,'-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709','-color_range','tv','-c:a','aac',str(out)]
        t=time.perf_counter();run(args,cwd=d);elapsed=time.perf_counter()-t
        streams=info(out);v=next(x for x in streams if x['codec_type']=='video');rgb=[decode(out,x) for x in [.5,1.5,2.5,3.5]]
        assert int(v['nb_read_frames'])==120 and v['pix_fmt']==fmt and v['width']==w and v['height']==h and any(x['codec_type']=='audio' for x in streams),(v,rgb)
        assert max(rgb[0])<20 and rgb[1][0]>180 and rgb[2][0]>60 and rgb[2][2]>60 and rgb[3][0]>180,rgb
        report[f'cpu_{depth}bit']={'seconds':round(elapsed,4),'frames':120,'pixels':rgb,'format':fmt,'primaries':v.get('color_primaries'),'transfer':v.get('color_transfer')}
    gpu=run(['-init_hw_device','vulkan=vk:0','-filter_hw_device','vk','-f','lavfi','-i','color=red:s=64x64:r=24:d=0.1','-f','lavfi','-i','color=blue:s=64x64:r=24:d=0.1','-filter_complex_threads','1','-filter_complex','[0:v]format=yuv420p,hwupload[a];[1:v]format=yuv420p,hwupload[b];[a][b]blend_vulkan=all_mode=normal:all_opacity=0.5,gblur_vulkan=sigma=1,hwdownload,format=yuv420p[v]','-map','[v]','-frames:v','1','-f','null','-'],check=False)
    report['vulkan']={'passed':gpu.returncode==0,'diagnostic':gpu.stderr.decode(errors='replace')[:900]}
    report['scope']='Independent FFmpeg reproduction of filter graph, not Rust execution.'
    print(json.dumps(report,indent=2)); pathlib.Path('docs/probe-06.json').write_text(json.dumps(report,indent=2)+'\n')
