"""Generated codec/container corpus. Reports every stage separately; never count unavailable fixtures as pass."""
import json, pathlib, subprocess, sys, time, math, struct, hashlib
craft=pathlib.Path(sys.argv[1]).resolve()
studio=pathlib.Path(sys.argv[2]).resolve()
root=pathlib.Path(sys.argv[3]).resolve()
root.mkdir(parents=True,exist_ok=True)
def run(args, timeout=60):
    t=time.perf_counter()
    try:
        p=subprocess.run([str(a) for a in args],capture_output=True,timeout=timeout)
        return p.returncode,p.stdout,p.stderr.decode(errors="replace")[-1200:],(time.perf_counter()-t)*1000
    except subprocess.TimeoutExpired:
        return -1,b"","timeout",(time.perf_counter()-t)*1000
def ff(args): return run(["ffmpeg","-v","error","-y","-threads","1",*args])
def stage(args, parse=False):
    rc,raw,err,ms=run(args)
    r={"status":"pass" if rc==0 else "fail","ms":ms}
    if rc: r["error"]=err
    elif parse:
        try: r["result"]=json.loads(raw)
        except ValueError: r.update(status="fail",error="invalid JSON")
    else: r["bytes"]=len(raw)
    return r,raw
def video(name,ext,codec,opts=(),native=None,inspect=None,required=True):
    return dict(name=name,ext=ext,kind="video",encoder=codec,options=list(opts),native=native,inspect=inspect,required=required)
def audio(name,ext,codec,opts=(),inspect=None,required=True):
    return dict(name=name,ext=ext,kind="audio",encoder=codec,options=list(opts),native="audio",inspect=inspect,required=required)
cases=[
 video("h264_mp4","mp4","libx264",["-bf","0"],"mp4","mp4"),
 video("hevc_mp4","mp4","libx265",["-x265-params","pools=1:frame-threads=1:log-level=error"],"mp4","mp4",False),
 video("mpeg4_mp4","mp4","mpeg4",[],"mp4","mp4"),
 video("av1_mp4","mp4","libaom-av1",["-cpu-used","8","-row-mt","0"],"mp4","mp4",False),
 video("prores_mov","mov","prores_ks",["-pix_fmt","yuv422p10le"],"mp4","mp4"),
 video("mjpeg_mov","mov","mjpeg",["-pix_fmt","yuvj420p"],"mp4","mp4"),
 video("vp8_webm","webm","libvpx",[],"mkv","mkv"),
 video("vp9_webm","webm","libvpx-vp9",["-deadline","realtime"],"mkv","mkv"),
 video("ffv1_mkv","mkv","ffv1",[],"mkv","mkv"),
 video("h264_mkv","mkv","libx264",[],"mkv","mkv"),
 video("mpeg4_avi","avi","mpeg4",[],None,"avi"),
 video("mjpeg_avi","avi","mjpeg",["-pix_fmt","yuvj420p"],"avi","avi"),
 video("mpeg2_ts","ts","mpeg2video",[],None,"mpegts"),
 video("mpeg2_mpg","mpg","mpeg2video",[],None,"mpegts"),
 video("mpeg2_mxf","mxf","mpeg2video",["-pix_fmt","yuv422p"],None,"mxf",False),
 video("hevc10_mp4","mp4","libx265",["-pix_fmt","yuv420p10le","-x265-params","pools=1:frame-threads=1:log-level=error"],"mp4","mp4",False),
 video("prores4444_mov","mov","prores_ks",["-profile:v","4","-pix_fmt","yuva444p10le"],"mp4","mp4",False),
 video("dnxhd_mov","mov","dnxhd",["-pix_fmt","yuv422p","-b:v","90M"],"mp4","mp4",False),
 video("theora_ogv","ogv","libtheora",[],None,"ogg",False),
 video("flv1_flv","flv","flv",[],None,None),
 video("wmv2_asf","wmv","wmv2",[],None,None),
 video("raw_y4m","y4m","rawvideo",[],None,None),
 audio("pcm_wav","wav","pcm_s16le"),audio("pcm_aiff","aiff","pcm_s16be"),
 audio("flac","flac","flac"),audio("aac_m4a","m4a","aac",inspect="mp4"),
 audio("aac_adts","aac","aac"),audio("mp3","mp3","libmp3lame"),
 audio("opus_ogg","opus","libopus",inspect="ogg"),audio("vorbis_ogg","ogg","libvorbis",inspect="ogg"),
 audio("alac_m4a","m4a","alac",inspect="mp4"),audio("ac3","ac3","ac3"),
 audio("eac3","eac3","eac3"),audio("adpcm_wav","wav","adpcm_ima_wav",required=False),audio("pcm24_wav","wav","pcm_s24le",required=False),audio("wavpack","wv","wavpack"),audio("pcm_caf","caf","pcm_s16le"),
 *[dict(name="image_"+ext,ext=ext,kind="image",encoder=enc,options=[],native=None,inspect=None,required=True) for ext,enc in [("png","png"),("jpg","mjpeg"),("bmp","bmp"),("tiff","tiff"),("gif","gif")]]
]
rows=[]
for c in cases:
    p=root/(c["name"]+"."+c["ext"])
    row={**c,"stages":{}}
    if c["kind"]=="audio":
        args=["-f","lavfi","-i","sine=frequency=440:sample_rate=48000","-t","0.25","-c:a",c["encoder"],*c["options"],p]
    else:
        size="1280x720" if c["name"]=="dnxhd_mov" else "720x576" if c["ext"]=="mxf" else "64x48"
        args=["-f","lavfi","-i",f"testsrc2=size={size}:rate=25","-frames:v","1" if c["kind"]=="image" else "5","-an","-c:v",c["encoder"],"-threads","1",*c["options"]]
        if c["kind"]=="video" and c["ext"] in ("mp4","mov"): args+=["-use_editlist","0"]
        if c["ext"]=="y4m": args=["-f","lavfi","-i","testsrc2=size=64x48:rate=25","-frames:v","5","-pix_fmt","yuv420p","-f","yuv4mpegpipe"]
        args+=[p]
    rc,_,err,ms=ff(args)
    row["stages"]["generate"]={"status":"pass" if rc==0 else "unavailable","ms":ms,"error":err if rc else None}
    if rc:
        rows.append(row);continue
    row["sha256"]=hashlib.sha256(p.read_bytes()).hexdigest()
    q,_=stage([studio,"media-preflight",p],True)
    if q["status"]=="pass":
        r=q["result"]; av=[s for s in r["streams"] if s["kind"] in ("audio","video")]
        if not av or any(s["status"]!="decoded_sample" for s in av):q["status"]="fail"
    row["stages"]["studio_decode_sample"]=q
    # Full external decode of the entire generated short file, separate from native evidence.
    full,_=stage(["ffmpeg","-v","error","-xerror","-i",p,"-map","0:v?","-map","0:a?","-f","null","-"])
    row["stages"]["external_full_decode"]=full
    if c["inspect"]:
        kind=c["inspect"]
        args=[craft,"inspect-"+kind,p] if kind in ("mp4","mkv") else [craft,"inspect-container",p,kind]
        st,_=stage(args,True)
        if st["status"]=="pass" and not st["result"].get("tracks"):st["status"]="fail"
        row["stages"]["native_container"]=st
    if c["native"] in ("mp4","mkv","avi"):
        st,_=stage([craft,{"mp4":"decode-video","mkv":"decode-mkv","avi":"decode-avi-mjpeg"}[c["native"]],p,"64"],True)
        if st["status"]=="pass" and (st["result"].get("frames")!=5 or not st["result"].get("complete")):st["status"]="fail"
        row["stages"]["native_decode"]=st
    elif c["native"]=="audio":
        st,raw=stage([craft,"audio-mono48",p])
        if st["status"]=="pass":
            if not raw or len(raw)%4 or not all(math.isfinite(x[0]) for x in struct.iter_unpack("<f",raw)):st["status"]="fail"
            else:
                st["samples"]=len(raw)//4
                if c["encoder"] in ("pcm_s16le","pcm_s16be","flac","alac","wavpack"):
                    rc,ref,err,_=run(["ffmpeg","-v","error","-i",p,"-ac","1","-ar","48000","-f","f32le","-"])
                    st["lossless_equal"]=rc==0 and raw==ref
                    if not st["lossless_equal"]:st["status"]="fail"
        row["stages"]["native_decode"]=st
    rows.append(row)
    print(c["name"],json.dumps({k:{"status":v["status"],"error":v.get("error"),"result":v.get("result")} if v["status"]=="fail" else v["status"] for k,v in row["stages"].items()}),flush=True)
summary={}
for k in ("generate","studio_decode_sample","external_full_decode","native_container","native_decode"):
    vals=[r["stages"][k]["status"] for r in rows if k in r["stages"]]
    summary[k]={s:vals.count(s) for s in sorted(set(vals))}
fail=[r["name"] for r in rows if r["required"] and (r["stages"]["generate"]["status"]!="pass" or r["stages"].get("studio_decode_sample",{}).get("status")!="pass" or r["stages"].get("external_full_decode",{}).get("status")!="pass")]
# Encode/decode roundtrip on PCM fixture; lossless must preserve the decoded bytes.
roundtrips=[]
wav=root/"pcm_wav.wav"
for fmt,ext in [("wav","wav"),("flac","flac"),("aac","m4a")]:
    dest=root/("native-encoded-"+fmt+"."+ext)
    enc,_=stage([craft,"encode-audio",wav,dest,fmt])
    row={"format":fmt,"encode":enc}
    if enc["status"]=="pass":
        dec,pcm=stage([craft,"audio-mono48",dest])
        row["decode"]=dec
        if fmt in ("wav","flac"):
            rc,ref,_,_=run(["ffmpeg","-v","error","-i",wav,"-f","f32le","-"])
            row["lossless_equal"]=rc==0 and pcm==ref
            if not row["lossless_equal"]:dec["status"]="fail"
        elif not pcm or len(pcm)%4 or not all(math.isfinite(x[0]) for x in struct.iter_unpack("<f",pcm)):
            dec["status"]="fail"
    roundtrips.append(row)
report={"native_audio_roundtrips":roundtrips,"scope":"generated tiny media, first decoded sample per A/V stream; native decode checks only specified routes; not timeline or export certification","cases":len(cases),"summary":summary,"required_external_failures":fail,"rows":rows}
(root/"matrix.json").write_text(json.dumps(report,indent=2))
print(json.dumps({"cases":len(cases),"summary":summary,"required_external_failures":fail}))
if fail:sys.exit(1)
