"""Matched persistent pipe vs OS shared mapped slot, same decoder and EDAV payload."""
import hashlib,json,mmap,pathlib,statistics,struct,subprocess,sys,tempfile,time,threading
exe=pathlib.Path(sys.argv[1]).resolve()
fixtures=pathlib.Path(sys.argv[2]).resolve()
out=pathlib.Path(sys.argv[3]).resolve()
out.mkdir(parents=True,exist_ok=True)
CAP=64*1024*1024+24+8*8
def exact(r,n):
    data=r.read(n)
    if len(data)!=n:raise RuntimeError("truncated response")
    return data
def session(path,requests,mapped):
    with tempfile.TemporaryDirectory() as temp:
        region=pathlib.Path(temp)/"frames.map"
        with region.open("w+b") as f:
            f.truncate(CAP)
            with mmap.mmap(f.fileno(),CAP,access=mmap.ACCESS_READ) as mm:
                args=[str(exe),"serve-video-mapped" if mapped else "serve-video",str(path)]
                if mapped:args.append(str(region))
                hashes=[];stats=[];payload=0
                with subprocess.Popen(args,stdin=subprocess.PIPE,stdout=subprocess.PIPE) as p:
                    timer=threading.Timer(90,p.kill);timer.start()
                    try:
                        for i,(start,count) in enumerate(requests,1):
                            p.stdin.write(struct.pack("<QII",i,start,count));p.stdin.flush()
                            magic,ident,n,opens,packets=struct.unpack("<8sQIIQ",exact(p.stdout,32))
                            assert magic==(b"EDMS0001" if mapped else b"EDPS0001") and ident==i and 24<=n<=CAP
                            if mapped:
                                with memoryview(mm)[:n] as view: hashes.append(hashlib.sha256(view).hexdigest())
                            else:hashes.append(hashlib.sha256(exact(p.stdout,n)).hexdigest())
                            stats.append((opens,packets));payload+=n
                        p.stdin.write(struct.pack("<QII",len(requests)+1,0,0));p.stdin.flush()
                        assert p.wait(timeout=10)==0
                    finally:
                        timer.cancel()
                        if p.poll() is None:p.kill()
                return hashes,stats,payload
def measure(path,req,trials=5):
    times={"pipe":[],"mapped":[]};baseline=None;total=None
    for trial in range(trials):
        for mode in (("pipe","mapped") if trial%2==0 else ("mapped","pipe")):
            t=time.perf_counter();r=session(path,req,mode=="mapped");times[mode].append((time.perf_counter()-t)*1000)
            if baseline is None:baseline=r
            assert r==baseline,"payload or decoder counter mismatch"
    a=statistics.median(times["pipe"]);b=statistics.median(times["mapped"])
    return {"requests":req,"parity":True,"pipe_ms":times["pipe"],"mapped_ms":times["mapped"],"pipe_p50_ms":a,"mapped_p50_ms":b,"speedup":a/b,"pixel_payload_pipe_bytes":baseline[2],"mapped_payload_bytes":baseline[2],"mapped_pipe_pixel_bytes":0,"control_reply_bytes":32*len(req),"control_request_bytes":16*len(req),"decoder_counters":baseline[1]}
def make_hd(path):
    subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","testsrc2=size=1920x1080:rate=24","-frames:v","12","-c:v","libx264","-preset","ultrafast","-threads","2","-bf","0","-pix_fmt","yuv420p","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-movflags","+write_colr","-use_editlist","0",str(path)],check=True,timeout=60)
    b=bytearray(path.read_bytes());mark=b"colrnclx";assert b.count(mark)==1
    at=b.index(mark)+len(mark);b[at:at+7]=bytes.fromhex("00010001000100");path.write_bytes(b)
hd=out/"hd.mp4";make_hd(hd)
rows={"scope":"provider-only matched persistent sessions, launch + transport + hash of received payload; no source hashing or compositor; same decode workload; no claim of disk-free or GPU zero-copy"}
rows["small"]=measure(fixtures/"source.mp4",[(0,4),(4,4),(5,2),(8,4),(0,2),(2,2)])
rows["hd"]=measure(hd,[(0,4),(4,4),(8,4),(8,4)],3)
(out/"shared-report.json").write_text(json.dumps(rows,indent=2))
print(json.dumps(rows))
