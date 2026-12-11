"""Multi-rate end-to-end journal, proof, exact audio range, delivery and late seek.
No physical playback claim. Base/asset files never overwritten."""
import pathlib,subprocess,sys,json,hashlib,struct,os,queue,threading,urllib.request,urllib.error,secrets
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();root.mkdir(parents=True,exist_ok=True)
def cmd(*args,ok=True):
    p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=180)
    if not ok:
        assert p.returncode!=0,args
        return p.stderr.decode(errors="replace")
    assert p.returncode==0,(args,p.stderr.decode(errors="replace"))
    return json.loads(p.stdout) if p.stdout.strip() and args[0] not in ("plan","migrate") else None
def ff(*args):
    subprocess.run(["ffmpeg","-v","error","-y",*map(str,args)],check=True,timeout=90)
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
src=root/"source.mp4";tone=root/"tone.wav"
ff("-f","lavfi","-i","testsrc2=size=64x48:rate=60:duration=2","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-use_editlist","0",src)
ff("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=2","-c:a","pcm_s16le",tone)
v1=root/"v1.json";v2=root/"v2.json"
cmd("plan",v1,tone,"cine","",src);p=json.loads(v1.read_text());p["profile"]="test";p["assume_sdr"]=True;p["shots"][0]["frames"]=60;v1.write_text(json.dumps(p))
cmd("migrate",v1,v2)
rates=[(24000,1001),(24,1),(25,1),(30000,1001),(30,1),(50,1),(60000,1001),(60,1)]
def boundary(f,n,d):return f*48000*d//n
def get_batch(j,start,count):
    token=secrets.token_hex(32);env=os.environ.copy();env["DOUNO_LUMA_TOKEN"]=token;env["DOUNO_GPU_DECODE"]="off";env.pop("DOUNO_CRAFT_TIMELINE",None)
    proc=subprocess.Popen([str(exe),"luma-session",str(j)],env=env,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
    try:
        q=queue.Queue();threading.Thread(target=lambda:q.put(proc.stdout.readline()),daemon=True).start()
        line=q.get(timeout=30);origin=line.split("Open ",1)[1].split("/#",1)[0]
        def rpc(v,binary=False):
            req=urllib.request.Request(origin+"/rpc",json.dumps(v).encode(),headers={"Content-Type":"application/json","X-Luma-Token":token,"Origin":origin})
            try:
                with urllib.request.urlopen(req,timeout=120) as r: data=r.read()
            except urllib.error.HTTPError as e:raise AssertionError((v,e.code,e.read().decode(errors="replace"))) from e
            return data if binary else json.loads(data)
        view=rpc({"method":"view"});stamp=view["status"];n=view["profile"]["fps"]["num"];d=view["profile"]["fps"]["den"]
        data=rpc({"method":"av_batch","revision":stamp["revision"],"document_sha256":stamp["document_sha256"],"start":start,"count":count,"mix":{}},True)
        magic,w,h,c,at,hits,opens=struct.unpack("<4sIIIQII",data[:32]);assert magic==b"LAV1" and c==count and at==start
        pcm=data[32+w*h*3*c:];assert len(pcm)==(boundary(start+count,n,d)-boundary(start,n,d))*8
        assert any(pcm),"expected music PCM"
        rpc({"method":"close"});assert proc.wait(timeout=15)==0
        return pcm
    finally:
        if proc.poll() is None:proc.kill();proc.wait(timeout=10)
report=[]
for n,d in rates:
    name=f"{n}-{d}";j=root/("j-"+name);cmd("edit-init",v2,j);baseline=sha(j/"baseline.json")
    if (n,d)!=(30,1):
        if d!=1:cmd("sequence-rate",j,0,"bad-exact",n,d,"exact",ok=False)
        cmd("sequence-rate",j,0,"set-rate",n,d,"floor" if d!=1 else "exact")
    frames=2*n//d;samples=boundary(frames,n,d)
    clock=cmd("timebase",n,d,0,frames);assert clock["samples"]==samples
    out=root/(name+".raw");cmd("sequence-audio",j,out,root/("cache-"+name),0,samples);assert out.stat().st_size==samples*8
    at=min(30,frames-4);pcm=get_batch(j,at,4);assert pcm==out.read_bytes()[boundary(at,n,d)*8:boundary(at+4,n,d)*8]
    proof=root/(name+".ppm");cmd("sequence-proof",j,frames-1,64,proof)
    if (n,d) in [(24,1),(30000,1001),(60,1)]:
        outmp4=root/(name+".mp4");delivery=cmd("sequence-render-mixed",j,outmp4,root/("delivery-"+name),root/("blocks-"+name))
        assert delivery["frames"]==frames and delivery["samples_per_channel"]==samples and delivery["fps"]=={"num":n,"den":d}
    assert sha(j/"baseline.json")==baseline
    report.append({"rate":[n,d],"frames":frames,"pcm_samples":samples,"batch_start":at,"batch_samples":len(pcm)//8,"exact_window_parity":True,"proof":sha(proof)})
# Longer editorial timeline without allocating duration-sized video buffers.
j=root/"long-journal";cmd("edit-init",v2,j)
# Remove original full-span music from the long fixture by making a separate no-music baseline.
nv1=root/"no-music-v1.json";nv2=root/"no-music-v2.json";p["music"]="";nv1.write_text(json.dumps(p));cmd("migrate",nv1,nv2);j=root/"long-no-music";cmd("edit-init",nv2,j)
cmd("sequence-rate",j,0,"rate60",60,1,"exact");asset=p["shots"][0]["sha256"];at=60*3601
request=root/"extend.json";request.write_text(json.dumps({"expected_revision":1,"request_id":"long-edit","change":{"action":"edit","ops":[{"op":"insert_media","id":"late","asset":asset,"video_track":"V1","dialogue_track":None,"start_frame":at,"frames":60,"source_start":0}]}}))
cmd("edit-commit",j,request);cmd("sequence-proof",j,at+30,64,root/"late.ppm")
raw=root/"late.raw";cmd("sequence-audio",j,raw,root/"late-cache",boundary(at,60,1),48000);assert raw.stat().st_size==48000*8 and not any(raw.read_bytes())
result={"status":"PASS","rates":report,"late_sequence_seconds":3602,"late_proof":True,"late_silence_samples":48000,"actual_exports":["24","30000/1001","60"],"scope":"rational editorial clock, exact PCM range/window parity, generated sources and late seek; no physical FPS or full long export claim"}
(root/"timebase-report.json").write_text(json.dumps(result,indent=2));print(json.dumps(result))
