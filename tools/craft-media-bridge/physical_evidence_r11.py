"""R11 raw evidence join. Standard library only for display/color gates.
WASAPI reference correlation uses NumPy in the offline certification tool.
No synthetic receipt can stand in for a missing hardware capture.
"""
import bisect,csv,hashlib,json,math,pathlib,statistics,sys,wave
from decimal import Decimal
from fractions import Fraction

def require(ok,msg):
    if not ok:raise ValueError(msg)
def sha(p):
    with pathlib.Path(p).open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def read_csv(p):
    with pathlib.Path(p).open(newline="",encoding="utf-8-sig") as f:
        rows=list(csv.DictReader(f))
    require(0<len(rows)<=1_000_000,"trace row budget");return rows
def pct(v,p):
    require(bool(v),"empty metric")
    return sorted(v)[max(0,math.ceil(len(v)*p)-1)]
def integer(row,key):return int(row[key])
def real(v):
    x=float(v);require(math.isfinite(x),"nonfinite measurement");return x
def qpc_ns(t,hz):return (int(t)*1_000_000_000)//hz

def join_present(native,pm):
    """PresentMon v1_metrics --qpc_time; match one ETW call within each
    native QPC bracket. No nearest-neighbor fallback or fabricated display.
    """
    identity=("pid","qpc_hz","adapter_luid","adapter_vendor","adapter_device","monitor_token","bits_per_color","hdr_color_space")
    for k in identity:require(len({x[k] for x in native})==1,"changed native identity "+k)
    hz=int(native[0]["qpc_hz"]);pid=int(native[0]["pid"])
    require(hz>0 and int(native[0]["bits_per_color"])>=10 and int(native[0]["hdr_color_space"])==12,"native HDR PQ output required")
    require(all(int(x["resident"])==1 for x in native),"nonresident presentation")
    require(all(int(x["dispatches_total"])>0 for x in native),"missing native GPU work")
    require(all(int(b["dispatches_total"])>=int(a["dispatches_total"]) for a,b in zip(native,native[1:])),"GPU counter regressed")
    require(all(int(b["frame"])>int(a["frame"]) and int(b["present_count"])==int(a["present_count"])+1 and int(b["qpc_begin"])>int(a["qpc_end"]) for a,b in zip(native,native[1:])),"native identity, present count or time discontinuity")
    rows=[x for x in pm if int(x["ProcessID"])==pid]
    require(len(rows)==len(native),"ETW/native present count mismatch; capture must include all calls")
    require(len({x["SwapChainAddress"] for x in rows})==1,"multiple swapchains")
    require(all(x["Application"].lower().endswith("edit-hdr-presenter.exe") for x in rows),"unexpected process")
    rows.sort(key=lambda x:int(x["QPCTime"]))
    lost=("EtwEventsLost","EtwBuffersLost","OverflowedPresents")
    require(all(k in x and int(x[k])==0 for x in rows for k in lost),"ETW loss counters missing or nonzero")
    displayed=[];dropped=0;api=[]
    for n,e in zip(native,rows):
        a,b,q=map(int,(n["qpc_begin"],n["qpc_end"],e["QPCTime"]))
        require(a<=q<=b,"ETW PresentStartTime outside native call bracket")
        require(e["Dropped"] in ("0","1"),"unknown ETW dropped state")
        api.append((b-a)*1000/hz)
        if e["Dropped"]=="1":dropped+=1;continue
        delay=Decimal(e["msUntilDisplayed"])
        require(delay.is_finite() and 0<=delay<=10000,"invalid displayed latency")
        time=qpc_ns(q,hz)+int(delay*1_000_000)
        displayed.append({"frame":int(n["frame"]),"displayed_ns":time,"present_to_display_ms":float(delay)})
    require(len(displayed)>1 and all(a["displayed_ns"]<b["displayed_ns"] for a,b in zip(displayed,displayed[1:])),"nonmonotone display evidence")
    return displayed,{"pid":pid,"adapter_luid":native[0]["adapter_luid"],"monitor_token":native[0]["monitor_token"],"dispatches":int(native[-1]["dispatches_total"]),"etw_dropped":dropped,"p99_present_api_ms":pct(api,.99)}

def make_reference(path,seconds):
    """Deterministic low-level nonrepeating broadband PCM timing probe.
    Use this WAV as the sole audio reference in the controlled sequence.
    """
    import numpy as np
    require(600<=seconds<=1200,"600–1200 second fixture")
    rng=np.random.default_rng(1132026)
    with wave.open(str(path),"wb") as w:
        w.setparams((2,2,48000,0,"NONE","not compressed"))
        for _ in range(seconds):
            # Independent 48k samples, -24 dBFS peak, mono duplicated.
            mono=rng.integers(-2048,2049,48000,dtype=np.int16)
            w.writeframes(np.repeat(mono[:,None],2,axis=1).astype("<i2").tobytes())

def align_audio(folder,reference,displayed):
    import numpy as np
    folder=pathlib.Path(folder)
    fmt=json.loads((folder/"format.json").read_text());done=json.loads((folder/"complete.json").read_text())
    packets=read_csv(folder/"packets.csv");rate=int(fmt["sample_rate"]);channels=int(fmt["channels"])
    require(fmt["qpc_units"]=="100ns" and rate==48000 and 1<=channels<=8,"physical gate requires endpoint configured to 48 kHz")
    require(fmt["sample_format"] in ("f32le","s16le") and done["timestamp_errors"]==0,"invalid endpoint format/timestamps")
    dtype="<f4" if fmt["sample_format"]=="f32le" else "<i2"
    raw=np.memmap(folder/"audio.raw",dtype=dtype,mode="r").reshape(-1,channels)
    require(len(raw)==int(done["frames"]),"truncated endpoint PCM")
    offsets=[int(p["offset_frames"]) for p in packets];counts=[int(p["frames"]) for p in packets];timestamps=[int(p["qpc_100ns"])*100 for p in packets]
    require(offsets[0]==0 and offsets[-1]+counts[-1]==len(raw) and all(a+n==b for a,n,b in zip(offsets,counts,offsets[1:])),"packet byte continuity")
    require(all(a<b for a,b in zip(timestamps,timestamps[1:])),"audio QPC not monotonic")
    with wave.open(str(reference),"rb") as w:
        require(w.getframerate()==rate and w.getsampwidth()==2 and w.getnchannels()==2,"reference must be 48k stereo PCM16")
        source=np.frombuffer(w.readframes(w.getnframes()),dtype="<i2").reshape(-1,2)[:,0]
    def correlate(needle,start,end):
        # FFT normalized cross-correlation over an explicitly bounded search.
        start=max(0,int(start));end=min(len(raw),int(end))
        x=np.asarray(raw[start:end,0],dtype=np.float64);y=np.asarray(needle,dtype=np.float64);m=len(y)
        require(len(x)>=m,"audio reference search outside capture")
        y-=y.mean();norm=np.linalg.norm(y);require(norm>0,"silent reference marker")
        size=1<<(len(x)+m-2).bit_length()
        cross=np.fft.irfft(np.fft.rfft(x,size)*np.fft.rfft(y[::-1],size),size)[m-1:len(x)]
        sums=np.concatenate(([0.],np.cumsum(x)));sq=np.concatenate(([0.],np.cumsum(x*x)))
        var=np.maximum(1e-30,sq[m:]-sq[:-m]-(sums[m:]-sums[:-m])**2/m)
        require(np.all(np.isfinite(x)) and np.max(var)>1e-20,"invalid or silent capture search")
        good=var>max(1e-20,float(np.max(var))*1e-8)
        scores=np.full(len(cross),-1.);scores[good]=cross[good]/(norm*np.sqrt(var[good]));i=int(np.argmax(scores));best=float(scores[i])
        require(best<=1.001,"numerically invalid correlation")
        mask=np.abs(np.arange(len(scores))-i)>rate*.002
        runner=float(np.max(scores[mask])) if np.any(mask) else -1
        require(best>=.55 and best-runner>=.15,"ambiguous or weak audio correlation")
        return start+i,best
    def timestamp(sample):
        i=bisect.bisect_right(offsets,sample)-1
        require(i>=0 and sample<offsets[i]+counts[i],"audio sample outside packets")
        return timestamps[i]+(sample-offsets[i])*1_000_000_000//rate
    # Search the first media marker near actual playback start, not arbitrary
    # offsets throughout the recording. Subsequent searches allow clock drift.
    first_display=displayed[0]["displayed_ns"];i=max(0,bisect.bisect_right(timestamps,first_display)-1)
    center=offsets[i];m=4096;anchors=[];last=None
    # Include the latest possible marker so tail loss cannot be concealed.
    last_sample=len(source)-m
    for sample in sorted(set(range(0,last_sample+1,rate//4))|{last_sample}):
        if last is None:lo=center-rate*2;hi=center+rate*2+m
        else:
            predicted=last[0]+sample-last[1];lo=predicted-rate//10;hi=predicted+rate//10+m
        found,score=correlate(source[sample:sample+m],lo,hi)
        ns=timestamp(found)
        require(last is None or (found>last[0] and ns>anchors[-1][0]),"audio media correlation reversed")
        anchors.append((ns,sample*1_000_000_000//rate,score));last=(found,sample)
    require(len(anchors)>=2,"insufficient audio anchors")
    t=[a[0] for a in anchors]
    require(t[0]<=displayed[0]["displayed_ns"]+20_000_000 and t[-1]>=displayed[-1]["displayed_ns"]-100_000_000,"audio anchors do not cover display")
    # Evaluate every packet overlapping measured playback. First discontinuity
    # before playback is harmless; one inside it is a failed gate.
    bad=sum(bool(int(p["flags"])&5) for p,ts in zip(packets,timestamps) if t[0]<=ts<=displayed[-1]["displayed_ns"])
    for i in range(1,len(packets)):
        if t[0]<=timestamps[i]<=displayed[-1]["displayed_ns"]:
            if int(packets[i]["device_position"])!=int(packets[i-1]["device_position"])+counts[i-1]:bad+=1
    for d in displayed:
        x=d["displayed_ns"];j=min(len(t)-2,max(0,bisect.bisect_right(t,x)-1))
        a,b=anchors[j],anchors[j+1]
        require(a[0]-20_000_000<=x<=b[0]+100_000_000,"audio clock extrapolation too far")
        d["audio_media_ns"]=a[1]+(x-a[0])*(b[1]-a[1])//(b[0]-a[0])
    return {"endpoint_token":fmt["endpoint_token"],"correlation_anchors":len(anchors),"min_correlation":min(a[2] for a in anchors),"audio_discontinuities":bad,"scope":"WASAPI endpoint PCM correlated to editorial reference; not acoustic speaker latency"}

def patch_targets():
    # D65 gray and P3-like primaries strictly inside Rec.2020. P3 red
    # (0.680, 0.320) is slightly outside the Rec.2020 triangle; use
    # (0.670, 0.320) rather than clipping or relaxing the gamut check.
    return {**{f"gray_{n}":(float(n),.3127,.3290) for n in (1,10,100,203,400,800)},"red":(100.,.670,.320),"green":(100.,.265,.690),"blue":(30.,.150,.060)}

def color_gate(rows):
    # Independent colorimeter measurements of a declared PQ patch set.
    # Luminance error and CIE 1976 u'v' chromaticity distance, not Delta E.
    def uv(x,y):
        d=-2*x+12*y+3;require(0<=x<=1 and 0<=y<=1 and x+y<=1 and d>0,"invalid chromaticity")
        return 4*x/d,9*y/d
    targets=patch_targets();required=set(targets)
    require({r["patch"] for r in rows}==required and len(rows)==len(required),"complete unique calibrated patch set required")
    results=[]
    for row in rows:
        n,m=real(row["target_nits"]),real(row["measured_nits"])
        require(0<n<=1000 and m>=0,"invalid luminance")
        target_n,x,y=targets[row["patch"]];require(abs(n-target_n)<1e-6 and abs(real(row["target_x"])-x)<1e-6 and abs(real(row["target_y"])-y)<1e-6,"wrong declared patch target")
        a=uv(x,y);b=uv(real(row["measured_x"]),real(row["measured_y"]))
        error=abs(m-n);chroma=math.hypot(a[0]-b[0],a[1]-b[1])
        results.append({"patch":row["patch"],"luminance_error_nits":error,"delta_uv":chroma,"pass":error<=max(.5,n*.05) and chroma<=.005})
    return {"pass":all(x["pass"] for x in results),"patches":results,"scope":"meter readings; requires calibration, actual patch source and monitor provenance review"}

def evaluate(meta,displayed,video,audio,color):
    require(meta["evidence_kind"]=="physical_capture","not a physical evidence manifest")
    import re
    require(re.fullmatch("[0-9a-f]{40}",meta["head_sha"]) is not None,"exact source head")
    for k in ("driver","adapter_name","monitor_id","meter_id","meter_calibration_id","audio_endpoint_id","presentmon_version"):
        require(isinstance(meta[k],str) and bool(meta[k].strip()),"missing "+k)
    require(meta["adapter_kind"] in ("integrated_gpu","discrete_gpu"),"physical adapter required")
    require(meta["adapter_luid"]==video["adapter_luid"] and meta["monitor_token"]==video["monitor_token"] and meta["audio_endpoint_token"]==audio["endpoint_token"],"hardware provenance mismatch")
    num,den,expected=meta["fps_num"],meta["fps_den"],meta["expected_frames"]
    require(type(num) is int and type(den) is int and type(expected) is int and 1<=den<=1001 and 20<=num/den<=120 and 0<expected<=1_000_000,"invalid planned extent")
    period=Fraction(1_000_000_000*den,num);planned=float(expected*period/1_000_000_000)
    ids=[d["frame"] for d in displayed];times=[d["displayed_ns"] for d in displayed]
    require(ids[0]>=0 and ids[-1]<expected and all(a<b for a,b in zip(ids,ids[1:])),"invalid displayed frame IDs")
    elapsed=(times[-1]-times[0])/1e9
    drops=expected-len(ids);intervals=[(b-a)/1e6 for a,b in zip(times,times[1:])]
    drift=[abs(float(d["audio_media_ns"]-d["frame"]*period))/1e6 for d in displayed]
    measured_fps=(len(ids)-1)/elapsed
    metrics={"planned_seconds":planned,"displayed_span_seconds":elapsed,"displayed_frames":len(ids),"expected_frames":expected,"dropped_frames":drops,"drop_fraction":drops/expected,"displayed_fps":measured_fps,"p99_interval_ms":pct(intervals,.99),"p99_present_to_display_ms":pct([d["present_to_display_ms"] for d in displayed],.99),"max_av_drift_ms":max(drift),"p99_av_drift_ms":pct(drift,.99),**video,**audio}
    budget=float(period/1_000_000)
    checks={"duration":planned>=600 and elapsed>=600-2*budget/1000,"rate":measured_fps>=.999*num/den and measured_fps<=1.001*num/den,"drop_fraction":drops/expected<=.001,"p99_interval":metrics["p99_interval_ms"]<=1.5*budget,"p99_present_to_display":metrics["p99_present_to_display_ms"]<=1.5*budget,"av_drift":max(drift)<=20,"audio_continuity":audio["audio_discontinuities"]==0,"resident_gpu":video["dispatches"]>0,"colorimeter":color["pass"]}
    return {"status":"PASS_EVIDENCE_THRESHOLDS" if all(checks.values()) else "FAIL_EVIDENCE_THRESHOLDS","head_sha":meta["head_sha"],"metrics":metrics,"checks":checks,"color":color,"scope":"physical evidence thresholds, independent provenance review still required; not photon/acoustic end-to-end certification"}

def main():
    if len(sys.argv)==4 and sys.argv[1]=="make-reference":
        p=pathlib.Path(sys.argv[2]);require(not p.exists(),"new reference required");make_reference(p,int(sys.argv[3]));return 0
    if len(sys.argv)!=8:raise SystemExit("usage: physical_evidence_r11.py META NATIVE.csv PRESENTMON.csv AUDIO_DIR REFERENCE.wav COLOR.csv OUT.json")
    meta_path,native,pm,audio,ref,color,out=map(pathlib.Path,sys.argv[1:])
    meta=json.loads(meta_path.read_text())
    paths={"native":native,"presentmon":pm,"reference":ref,"color":color,**{"audio_"+k:audio/k for k in ("format.json","complete.json","packets.csv","audio.raw")}}
    for k,p in paths.items():require(p.is_file() and p.stat().st_size>0 and sha(p)==meta["sha256"][k],"missing or mismatched evidence "+k)
    native_rows=read_csv(native);require(all(0<=int(x["frame"])<meta["expected_frames"] for x in native_rows),"native frames outside planned extent")
    displayed,video=join_present(native_rows,read_csv(pm))
    with wave.open(str(ref),"rb") as w:
        require(abs(w.getnframes()/w.getframerate()-meta["expected_frames"]*meta["fps_den"]/meta["fps_num"])<=1/48000,"reference duration does not match planned extent")
    audio_report=align_audio(audio,ref,displayed);result=evaluate(meta,displayed,video,audio_report,color_gate(read_csv(color)))
    result["sha256"]=meta["sha256"]
    with out.open("x") as f:json.dump(result,f,indent=2)
    print(json.dumps(result));return 0 if result["status"]=="PASS_EVIDENCE_THRESHOLDS" else 1
if __name__=="__main__":sys.exit(main())
