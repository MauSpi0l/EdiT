"""External command verification only. No Rust execution implied."""
import json, subprocess as sp, tempfile, time, pathlib, hashlib

def ff(*args):
    return sp.check_output(['ffmpeg','-v','error','-nostdin',*map(str,args)])

with tempfile.TemporaryDirectory() as tmp:
    root=pathlib.Path(tmp); source=root/'source.mp4'; proxy=root/'video.y4m'
    # Deterministic synthetic source with 4 distinguishable seconds at 24 fps.
    ff('-f','lavfi','-i','testsrc2=size=640x360:rate=24:duration=4','-c:v','mpeg4','-q:v','3',source)
    original=hashlib.sha256(source.read_bytes()).hexdigest()
    start=time.perf_counter()
    ff('-n','-i',source,'-map','0:v:0','-an','-sn','-dn','-vf','fps=30,scale=320:180:out_range=tv:out_h_chr_pos=128:out_v_chr_pos=128:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=320:180:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p,setparams=chroma_location=center:range=limited','-threads','1','-chroma_sample_location','center','-f','yuv4mpegpipe',proxy)
    seconds=time.perf_counter()-start
    sz=320*180*3//2
    offsets=[]
    with proxy.open('rb') as f:
        header=f.readline().decode().strip(); assert 'W320 H180 F30:1 Ip A1:1 C420jpeg' in header,header
        while True:
            line=f.readline()
            if not line:break
            assert line==b'FRAME\n' or line.startswith(b'FRAME ')
            offsets.append(f.tell()); assert len(f.read(sz))==sz
        assert len(offsets)==120
        samples=[]
        for i in [0,75,20,75,119]:
            t=time.perf_counter_ns();f.seek(offsets[i]);b=f.read(sz);elapsed=(time.perf_counter_ns()-t)/1000
            samples.append({'frame':i,'sha256':hashlib.sha256(b).hexdigest(),'read_us':round(elapsed,1)})
        assert samples[1]['sha256']==samples[3]['sha256'] and samples[0]['sha256']!=samples[1]['sha256']
    assert original==hashlib.sha256(source.read_bytes()).hexdigest()
    # Direct preview fallback command uses the source, not a proxy.
    data=ff('-ss','1.5','-i',source,'-map','0:v:0','-an','-frames:v','1','-vf','scale=320:180:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=320:180:(ow-iw)/2:(oh-ih)/2,setsar=1,format=rgb24','-threads','1','-f','rawvideo','pipe:1')
    assert len(data)==320*180*3
    report={'scope':'external FFmpeg commands and Python direct-seek oracle only; Rust not executed','ffmpeg':sp.check_output(['ffmpeg','-version'],text=True).splitlines()[0],'source_unchanged':True,'header':header,'frames':len(offsets),'duration_seconds':4,'proxy_bytes':proxy.stat().st_size,'source_bytes':source.stat().st_size,'generation_seconds':round(seconds,4),'seek_samples':samples,'direct_preview_rgb_bytes':len(data),'status':'passed'}
    print(json.dumps(report,indent=2))
