"""Real loopback A/V workload, identical serial vs adaptive output.
Reports backend preparation, not physical monitor/audio performance."""
import hashlib,json,os,pathlib,secrets,struct,subprocess,sys,time,urllib.request,urllib.error,queue,threading,statistics
exe=pathlib.Path(sys.argv[1]).resolve()
root=pathlib.Path(sys.argv[2]).resolve();root.mkdir(parents=True,exist_ok=True)
def cmd(*args):
    return subprocess.check_output([str(exe),*map(str,args)],timeout=90)
def ff(*args):
    subprocess.run(["ffmpeg","-v","error","-y",*map(str,args)],check=True,timeout=90)
video=root/"source.mp4";tone=root/"tone.wav";v1=root/"v1.json";v2=root/"v2.json";journal=root/"journal"
ff("-f","lavfi","-i","testsrc2=size=160x90:rate=30:duration=3","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-use_editlist","0",video)
ff("-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=3","-c:a","pcm_s16le",tone)
cmd("plan",v1,tone,"cine","",video)
p=json.loads(v1.read_text());p["profile"]="test";p["assume_sdr"]=True;p["shots"][0]["frames"]=90;v1.write_text(json.dumps(p))
cmd("migrate",v1,v2);cmd("edit-init",v2,journal)
asset=p["shots"][0]["sha256"];request=root/"overlay.json"
request.write_text(json.dumps({"expected_revision":0,"request_id":"scheduler-overlay","change":{"action":"edit","ops":[{"op":"add_video_track","id":"V2"},{"op":"insert_media","id":"overlay","asset":asset,"video_track":"V2","dialogue_track":None,"start_frame":0,"frames":90,"source_start":0}]}}))
cmd("edit-commit",journal,request)
def run(mode):
    token=secrets.token_hex(32);env=os.environ.copy();env["DOUNO_LUMA_TOKEN"]=token
    env["DOUNO_AV_SCHEDULER"]=mode;env["DOUNO_GPU_DECODE"]="off";env.pop("DOUNO_CRAFT_TIMELINE",None)
    with open(root/(mode+"-stderr.log"),"w",encoding="utf-8") as err:
        proc=subprocess.Popen([str(exe),"luma-session",str(journal)],env=env,stdout=subprocess.PIPE,stderr=err,text=True)
        try:
            q=queue.Queue();threading.Thread(target=lambda:q.put(proc.stdout.readline()),daemon=True).start()
            line=q.get(timeout=30);url=line.split("Open ",1)[1].split("/#",1)[0]+"/rpc"
            def rpc(value,binary=False):
                req=urllib.request.Request(url,json.dumps(value).encode(),headers={"Content-Type":"application/json","X-Luma-Token":token,"Origin":url.removesuffix("/rpc")})
                with urllib.request.urlopen(req,timeout=120) as r:data=r.read()
                return data if binary else json.loads(data)
            view=rpc({"method":"view"});stamp=view["status"];plan=view["av_scheduler"];assert stamp["revision"]==1
            assert len([t for t in view["tracks"] if t["role"]=="video"])==2
            requests=[(0,4),(4,4),(28,4),(32,8),(40,8),(60,8),(64,8),(0,4),(0,4)]
            records=[];timings=[];pcm_nonzero=False
            for start,count in requests:
                t=time.perf_counter()
                data=rpc({"method":"av_batch","revision":stamp["revision"],"document_sha256":stamp["document_sha256"],"start":start,"count":count,"mix":{"master_gain":0.65}},True)
                timings.append((time.perf_counter()-t)*1000)
                magic,w,h,n,first,hits,opens=struct.unpack("<4sIIIQII",data[:32])
                assert magic==b"LAV1" and n==count and first==start
                pixel_end=32+w*h*3*n;pcm=data[pixel_end:];assert len(pcm)==n*1600*8
                pcm_nonzero|=any(pcm)
                records.append({"start":start,"count":count,"width":w,"height":h,"rgb_sha":hashlib.sha256(data[32:pixel_end]).hexdigest(),"pcm_sha":hashlib.sha256(pcm).hexdigest()})
            assert pcm_nonzero
            stats=rpc({"method":"av_stats"});m=stats["preparation"]
            assert m["processed_frames"]==sum(n for _,n in requests) and m["observations"]==len(requests)
            assert m["parallel_batches"]+m["serial_batches"]==len(requests)
            if mode=="serial":assert m["parallel_batches"]==0
            elif plan["parallel_cold_audio"]:assert m["parallel_batches"]>0 and m["serial_batches"]>0
            else:assert m["parallel_batches"]==0
            assert stats["resident_pcm_bytes"]<=819200
            try:
                rpc({"method":"av_batch","revision":0,"document_sha256":stamp["document_sha256"],"start":0,"count":1,"mix":{}},True)
                raise AssertionError("stale request accepted")
            except urllib.error.HTTPError as e:assert e.code==409 and b"Stale" in e.read()
            rpc({"method":"close"});assert proc.wait(timeout=15)==0
            return {"plan":plan,"requests":records,"wall_ms":timings,"wall_total_ms":sum(timings),"stats":stats}
        finally:
            if proc.poll() is None:proc.kill();proc.wait(timeout=10)
serial=run("serial");adaptive=run("adaptive");assert serial["requests"]==adaptive["requests"],"paired output differs"
report={"scope":"real loopback monitor, two overlapping video layers and nonzero PCM, identical request sequence and payload hashes; single runs, not sustained physical FPS","exact_output_parity":True,"serial":serial,"adaptive":adaptive,"wall_speedup":serial["wall_total_ms"]/adaptive["wall_total_ms"]}
(root/"av-scheduler-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report))
