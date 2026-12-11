"""Exact keyframe seek and persistent index qualification; both toolchains, real media."""
import hashlib,json,os,pathlib,struct,subprocess,sys,time,threading,statistics
provider=pathlib.Path(sys.argv[1]).resolve()
studio=pathlib.Path(sys.argv[2]).resolve()
root=pathlib.Path(sys.argv[3]).resolve();root.mkdir(parents=True,exist_ok=True)
def run(*args,env=None):
    return subprocess.check_output([str(x) for x in args],env=env,timeout=90)
def exact(stream,n):
    b=stream.read(n)
    assert len(b)==n,"truncated response"
    return b
def make(path,bframes):
    subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","testsrc2=size=160x96:rate=24","-frames:v","240","-c:v","libx264","-preset","ultrafast","-threads","2","-bf",str(bframes),"-g","24","-keyint_min","24","-sc_threshold","0","-pix_fmt","yuv420p","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv:open-gop=0","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-movflags","+write_colr","-use_editlist","0",str(path)],check=True,timeout=90)
    b=bytearray(path.read_bytes());mark=b"colrnclx";assert b.count(mark)==1
    at=b.index(mark)+len(mark);b[at:at+7]=bytes.fromhex("00010001000100");path.write_bytes(b)
path=root/"closed-gop.mp4";make(path,0)
req=[(0,1),(195,2),(196,1),(49,2),(50,1),(230,1)]
reference=[hashlib.sha256(run(provider,"frame-batch",path,a,n)).hexdigest() for a,n in req]
stats=[];observed=[]
with subprocess.Popen([str(provider),"serve-video",str(path)],stdin=subprocess.PIPE,stdout=subprocess.PIPE) as p:
    timer=threading.Timer(90,p.kill);timer.start()
    try:
        for i,(a,n) in enumerate(req,1):
            p.stdin.write(struct.pack("<QII",i,a,n));p.stdin.flush()
            magic,ident,z,opens,packets=struct.unpack("<8sQIIQ",exact(p.stdout,32))
            assert magic==b"EDPS0001" and ident==i and 24<=z<=64*1024*1024+88
            observed.append(hashlib.sha256(exact(p.stdout,z)).hexdigest())
            stats.append({"ordinal":a,"opens":opens,"packets":packets})
        p.stdin.write(struct.pack("<QII",len(req)+1,0,0));p.stdin.flush()
        assert p.wait(timeout=10)==0
    finally:
        timer.cancel()
        if p.poll() is None:p.kill()
assert observed==reference,"seek changed exact payload"
assert stats[1]["packets"]-stats[0]["packets"]<=24,stats
assert stats[2]["packets"]==stats[1]["packets"],stats
assert stats[3]["packets"]-stats[2]["packets"]<=24,stats
assert stats[-1]["packets"]<100,stats
# Separate process invocation proves the on-disk cache persists beyond a session.
env=os.environ.copy();cache=root/"index";env["DOUNO_TEMPORAL_INDEX_DIR"]=str(cache)
def read_index():
    t=time.perf_counter();v=json.loads(run(studio,"temporal-index",path,env=env));return v,(time.perf_counter()-t)*1000
first,first_ms=read_index();second,second_ms=read_index()
assert first["index"]==second["index"] and first["stats"]["probes"]==1
assert second["stats"]["disk_hits"]==1 and second["stats"]["probes"]==0
assert len(first["index"]["key_ordinals"])==10
records=list(cache.glob("index-*.json"));assert len(records)==1
records[0].write_bytes(b"corrupt")
third,third_ms=read_index();assert third["index"]==first["index"] and third["stats"]["probes"]==1
fourth,_=read_index();assert fourth["stats"]["disk_hits"]==1
result={"scope":"generated 240-frame H264 closed GOP, byte-identical EDAV payload; cold/warm times are single diagnostic observations, not sustained FPS","seek":stats,"reference_parity":True,"cold_ms":first_ms,"disk_hit_ms":second_ms,"corrupt_rebuild_ms":third_ms,"cold_stats":first["stats"],"warm_stats":second["stats"],"corrupt_stats":third["stats"]}
(root/"temporal-report.json").write_text(json.dumps(result,indent=2));print(json.dumps(result))
