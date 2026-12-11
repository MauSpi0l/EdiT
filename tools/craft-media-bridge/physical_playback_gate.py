"""Evaluate normalized physical playback evidence; never acquire or fabricate it.
Frame IDs must be correlated to actual displayed events (ETW/PresentMon), and
audio_media_ns must be sampled from the audio-device clock at displayed_ns.
The raw capture and adapter/display provenance must be retained independently.
"""
import csv, hashlib, json, math, pathlib, re, sys

def sha(path):
    h=hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda:f.read(1024*1024),b""):h.update(chunk)
    return h.hexdigest()

def percentile(values,p):
    return sorted(values)[max(0,math.ceil(p*len(values))-1)]

def evaluate(meta, rows):
    required=("head_sha","adapter_name","adapter_luid","driver","monitor_id",
              "capture_source","swapchain_color_space")
    if any(not isinstance(meta.get(k),str) or not meta[k].strip() for k in required):
        raise ValueError("missing hardware or capture identity")
    if not re.fullmatch("[0-9a-f]{40}",meta["head_sha"]):raise ValueError("invalid head")
    if meta.get("adapter_kind") not in ("integrated_gpu","discrete_gpu"):raise ValueError("physical GPU required")
    if meta["capture_source"]!="etw_displayed_and_audio_device_clock":raise ValueError("actual presentation/audio clock correlation required")
    if meta.get("hdr_active") is not True or meta["swapchain_color_space"] not in ("DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709","DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020"):
        raise ValueError("HDR presentation evidence required")
    num,den=meta["fps_num"],meta["fps_den"]
    if type(num) is not int or type(den) is not int or not (1<=den<=1001 and 1<=num<=120000 and 20<=num/den<=120):
        raise ValueError("invalid rational frame rate")
    if len(rows)<2 or len(rows)>1000000:raise ValueError("invalid trace size")
    ids=[int(x["frame"]) for x in rows];times=[int(x["displayed_ns"]) for x in rows];audio=[int(x["audio_media_ns"]) for x in rows]
    if ids[0]!=0 or times[0]<0 or any(a>=b for a,b in zip(ids,ids[1:])) or any(a>=b for a,b in zip(times,times[1:])):
        raise ValueError("trace must be monotone and begin at editorial frame zero")
    if any(a>b for a,b in zip(audio,audio[1:])):raise ValueError("audio clock not monotone")
    period=1e9*den/num
    duration=(times[-1]-times[0])/1e9
    drops=ids[-1]+1-len(ids)
    intervals=[(b-a)/1e6 for a,b in zip(times,times[1:])]
    drift=[abs(a-i*period)/1e6 for a,i in zip(audio,ids)]
    metrics={"seconds":duration,"displayed_frames":len(ids),"dropped_frames":drops,
             "drop_fraction":drops/(ids[-1]+1),"displayed_fps":(len(ids)-1)/duration,
             "p99_interval_ms":percentile(intervals,.99),"max_av_drift_ms":max(drift),
             "p99_av_drift_ms":percentile(drift,.99)}
    checks={"duration_600s":duration>=600,"rate":metrics["displayed_fps"]>=.999*num/den,
            "drops":metrics["drop_fraction"]<=.001,"p99":metrics["p99_interval_ms"]<=1.5*period/1e6,
            "av_drift":metrics["max_av_drift_ms"]<=20,"no_audio_underruns":meta.get("audio_underruns")==0,
            "gpu_dispatch":type(meta.get("gpu_dispatches")) is int and meta["gpu_dispatches"]>0,
            "no_gpu_fallback":meta.get("gpu_fallbacks")==0}
    return {"status":"PASS_EVIDENCE_THRESHOLDS" if all(checks.values()) else "FAIL_EVIDENCE_THRESHOLDS",
            "head_sha":meta["head_sha"],"metrics":metrics,"checks":checks,
            "scope":"provided evidence only; provenance and display calibration require independent review"}

def main():
    if len(sys.argv)!=6:raise SystemExit("usage: physical_playback_gate.py META.json TRACE.csv DISPLAY_RAW AUDIO_RAW OUT.json")
    meta_path,trace_path,display,audio,out=map(pathlib.Path,sys.argv[1:])
    meta=json.loads(meta_path.read_text())
    for key,path in (("trace_sha256",trace_path),("display_raw_sha256",display),("audio_raw_sha256",audio)):
        if not path.is_file() or path.stat().st_size==0 or sha(path)!=meta.get(key):raise ValueError("missing or mismatched raw evidence: "+key)
    with trace_path.open(newline="") as f:
        rows=list(csv.DictReader(f))
    result=evaluate(meta,rows)
    with out.open("x") as f:json.dump(result,f,indent=2)
    print(json.dumps(result))
    return 0 if result["status"]=="PASS_EVIDENCE_THRESHOLDS" else 1

if __name__=="__main__":sys.exit(main())
