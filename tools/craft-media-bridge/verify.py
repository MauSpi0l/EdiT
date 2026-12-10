import json, pathlib, subprocess, sys, struct, math, os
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
ff("-f","lavfi","-i","testsrc2=size=64x48:rate=24","-t","1","-c:v","libx264","-bf","0","-pix_fmt","yuv420p","-colorspace","bt709","-color_primaries","bt709","-color_trc","bt709","-use_editlist","0",v)
a=report("inspect-mp4",v)
assert a["tracks"][0]["samples"]==24,a
d=report("decode-video",v,64)
assert d["complete"] and d["frames"]==24,d
frame=run(exe,"frame-mp4",v,3)
assert struct.unpack("<II",frame[:8])==(64,48) and len(frame)==8+64*48*4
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
run(exe,"encode-audio",wav,aac,"aac")
assert aac.stat().st_size>0
result={"mp4":a,"decode":d,"mkv":report("inspect-mkv",mkv),"frame_bytes":len(frame),"remux_packets_equal":True,"pcm_max_abs_error":err,"audio_frames":len(x),"aac_bytes":aac.stat().st_size}
(out/"report.json").write_text(json.dumps(result,indent=2))
print(json.dumps(result))
