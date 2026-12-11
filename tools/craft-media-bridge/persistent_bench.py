"""Exact payload parity and state reuse, separately from root hashing/compositor.
Generated media only. Times include process launch and full stdout transport.
"""
import hashlib,json,pathlib,statistics,struct,subprocess,sys,time
exe=pathlib.Path(sys.argv[1]).resolve()
fixtures=pathlib.Path(sys.argv[2]).resolve()
out=pathlib.Path(sys.argv[3]).resolve()
out.mkdir(parents=True,exist_ok=True)
def once(path,start,count):
    return subprocess.check_output([str(exe),"frame-batch",str(path),str(start),str(count)],timeout=30)
def exact(r,n):
    data=r.read(n)
    if len(data)!=n:raise RuntimeError("truncated persistent response")
    return data
def session(path,requests):
    results=[];stats=[]
    with subprocess.Popen([str(exe),"serve-video",str(path)],stdin=subprocess.PIPE,stdout=subprocess.PIPE) as p:
        try:
            for i,(start,count) in enumerate(requests,1):
                p.stdin.write(struct.pack("<QII",i,start,count));p.stdin.flush()
                magic,ident,n,opens,packets=struct.unpack("<8sQIIQ",exact(p.stdout,32))
                assert magic==b"EDPS0001" and ident==i and 24<=n<=64*1024*1024+88
                results.append(hashlib.sha256(exact(p.stdout,n)).hexdigest())
                stats.append({"opens":opens,"packets":packets})
            p.stdin.write(struct.pack("<QII",len(requests)+1,0,0));p.stdin.flush()
            assert p.wait(timeout=10)==0
        finally:
            if p.poll() is None:p.kill()
    return results,stats
def run_case(path,requests,trials=5):
    times={"one_shot_ms":[],"persistent_ms":[]};baseline=None;stats=None
    for trial in range(trials):
        for mode in (("one_shot","persistent") if trial%2==0 else ("persistent","one_shot")):
            t=time.perf_counter()
            if mode=="one_shot":r=[hashlib.sha256(once(path,*x)).hexdigest() for x in requests]
            else:r,stats=session(path,requests)
            times[mode+"_ms"].append((time.perf_counter()-t)*1000)
            if baseline is None:baseline=r
            assert baseline==r,"RGBA/PTS parity failed"
    a=statistics.median(times["one_shot_ms"]);b=statistics.median(times["persistent_ms"])
    assert all(s["opens"]==1 for s in stats),"forward/cache workload must retain decoder"
    return {"requests":requests,"parity":True,**times,"one_shot_p50_ms":a,"persistent_p50_ms":b,"speedup":a/b,"stats":stats}
rows={"scope":"whole provider process workload, not full editor or GPU; synthetic media; exact EDAV payload SHA256 parity"}
rows["small"]=run_case(fixtures/"source.mp4",[(0,4),(4,4),(5,2),(8,4),(12,4),(16,4),(20,4)])
# Exercise larger frames, without the tiny-fixture overhead dominating the result.
hd=out/"hd.mp4"
subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","testsrc2=size=1920x1080:rate=24","-frames:v","12","-c:v","libx264","-preset","ultrafast","-threads","2","-bf","0","-pix_fmt","yuv420p","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-movflags","+write_colr","-use_editlist","0",str(hd)],check=True,timeout=60)
# Generated fixture declares known BT709 in both carriers (same policy as verify.py).
b=bytearray(hd.read_bytes());mark=b"colrnclx";assert b.count(mark)==1
at=b.index(mark)+len(mark);b[at:at+7]=bytes.fromhex("00010001000100");hd.write_bytes(b)
rows["hd"]=run_case(hd,[(0,4),(4,4),(8,4)],3)
(out/"persistent-report.json").write_text(json.dumps(rows,indent=2))
print(json.dumps(rows))
