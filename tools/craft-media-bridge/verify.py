import json, pathlib, subprocess, sys, struct, math, os, time, statistics
exe = pathlib.Path(sys.argv[1]).resolve()
out = pathlib.Path(sys.argv[2]).resolve()
out.mkdir(parents=True, exist_ok=True)
def run(*a):
    return subprocess.check_output([str(x) for x in a])
def report(*a):
    return json.loads(run(exe,*a))
def ff(*a):
    subprocess.run(["ffmpeg","-v","error","-y",*map(str,a)],check=True)
v=out/"source.mp4"
ff("-f","lavfi","-i","testsrc2=size=64x48:rate=24","-t","1","-c:v","libx264","-bf","0","-pix_fmt","yuv420p","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-colorspace","bt709","-color_primaries","bt709","-color_trc","bt709","-color_range","tv","-movflags","+write_colr","-use_editlist","0",v)
# FFmpeg CLI color metadata can leave primaries/transfer unspecified in colr and SPS.
# Explicit x264 VUI is required; assert independent ffprobe before invoking provider.
probe=json.loads(run("ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=color_space,color_transfer,color_primaries,color_range","-of","json",v))["streams"][0]
assert all(probe.get(k)=="bt709" for k in ("color_space","color_transfer","color_primaries")) and probe.get("color_range")=="tv",probe
# Both metadata carriers are explicitly declared for the positive fixture.
# FFmpeg may leave nclx fields unspecified despite explicit encoder VUI.
def tag_nclx(path):
    data=bytearray(path.read_bytes())
    marker=b"colrnclx"
    assert data.count(marker)==1,"expected one generated nclx box"
    at=data.index(marker)+len(marker)
    assert data[at:at+7] in (bytes.fromhex("00020002000100"),bytes.fromhex("00010001000100"),bytes.fromhex("00020002000200"))
    data[at:at+7]=bytes.fromhex("00010001000100")
    path.write_bytes(data)
tag_nclx(v)
a=report("inspect-mp4",v)
assert a["tracks"][0]["samples"]==24,a
d=report("decode-video",v,64)
assert d["complete"] and d["frames"]==24,d
frame=run(exe,"frame-mp4",v,3)
assert struct.unpack("<II",frame[:8])==(64,48) and len(frame)==8+64*48*4
assert report("capabilities")["protocol"]==1
unknown=out/"unknown.mp4"
ff("-f","lavfi","-i","testsrc2=size=64x48:rate=24","-t","1","-c:v","libx264","-bf","0","-pix_fmt","yuv420p","-movflags","+write_colr","-use_editlist","0",unknown)
assert subprocess.run([str(exe),"frame-mp4",str(unknown),"0"],capture_output=True).returncode!=0,"unknown color must fail closed"
def batch():
    raw=run(exe,"frame-batch",v,0,8)
    assert raw[:8]==b"EDAV0001"
    n,scale,w,h=struct.unpack("<IIII",raw[8:24])
    assert (n,w,h)==(8,64,48) and scale>0
    size=w*h*4
    pts=[struct.unpack_from("<q",raw,24+i*(size+8))[0] for i in range(n)]
    assert all(pts[i]*24==i*scale for i in range(n))
    return [raw[32+i*(size+8):32+i*(size+8)+size] for i in range(n)]
def serial():
    return [run(exe,"frame-mp4",v,i)[8:] for i in range(8)]
assert batch()==serial()
timings={"serial_ms":[],"batch_ms":[]}
for i in range(5):
    for label,fun in ([("serial_ms",serial),("batch_ms",batch)] if i%2==0 else [("batch_ms",batch),("serial_ms",serial)]):
        t=time.perf_counter(); result=fun(); timings[label].append((time.perf_counter()-t)*1000)
batch_stats={"serial_ms":timings["serial_ms"],"batch_ms":timings["batch_ms"],"serial_p50_ms":statistics.median(timings["serial_ms"]),"batch_p50_ms":statistics.median(timings["batch_ms"])}
batch_stats["speedup_p50"]=batch_stats["serial_p50_ms"]/batch_stats["batch_p50_ms"]
mkv=out/"source.mkv"
ff("-i",v,"-c","copy",mkv)
assert report("inspect-mkv",mkv)["tracks"][0]["samples"]==24
remux=out/"remux.mp4"
run(exe,"remux-mp4",v,remux)
def packets(p):
    r=json.loads(run("ffprobe","-v","error","-select_streams","v:0","-show_packets","-show_data_hash","sha256","-show_entries","packet=pts,dts,duration,data_hash","-of","json",p))
    return r["packets"]
assert packets(v)==packets(remux),"packet payload/timing mismatch"
wav=out/"source.wav";flac=out/"source.flac";aac=out/"encoded.m4a"
ff("-f","lavfi","-i","sine=frequency=440:sample_rate=48000","-t","1","-c:a","pcm_s16le",wav)
ff("-i",wav,"-c:a","flac",flac)
pcm=run(exe,"audio-mono48",flac); expected=run("ffmpeg","-v","error","-i",wav,"-f","f32le","-")
x=struct.unpack("<"+"f"*(len(pcm)//4),pcm); y=struct.unpack("<"+"f"*(len(expected)//4),expected)
assert len(x)==len(y)==48000
err=max(abs(a-b) for a,b in zip(x,y));assert err<1e-4,err
audio_window=run(exe,"audio-range",flac,1234,2048)
assert audio_window[:8]==b"EDAU0001"
assert struct.unpack("<QIIH",audio_window[8:26])==(1234,2048,48000,1)
assert audio_window[26:]==pcm[1234*4:(1234+2048)*4],"audio seek mismatch"
run(exe,"encode-audio",wav,aac,"aac")
assert aac.stat().st_size>0
# A single source with lossless audio and exact 24fps/48kHz timing.
av=out/"source-av.mp4"
ff("-i",v,"-i",wav,"-map","0:v:0","-map","1:a:0","-c:v","copy","-c:a","alac","-movflags","+write_colr","-use_editlist","0",av)
tag_nclx(av)
av_probe=json.loads(run("ffprobe","-v","error","-show_streams","-of","json",av))["streams"]
assert len(av_probe)==2 and all(int(t.get("start_pts",-1))==0 for t in av_probe),av_probe
result={"mp4":a,"decode":d,"mkv":report("inspect-mkv",mkv),"frame_bytes":len(frame),"remux_packets_equal":True,"pcm_max_abs_error":err,"audio_frames":len(x),"aac_bytes":aac.stat().st_size,"batch_parity":True,"batch_benchmark":batch_stats,"audio_window_equal":True,"color_oracle":probe,"unknown_color_rejected":True}
(out/"report.json").write_text(json.dumps(result,indent=2))
print(json.dumps(result))
