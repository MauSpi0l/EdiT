"""Measure benchmark process tree RSS, not physical playback or display."""
import json,pathlib,subprocess,time,sys,psutil
p=pathlib.Path('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')
out=pathlib.Path('e16-professional-receipt.json')
proc=subprocess.Popen([str(p.resolve()),'nodal-benchmark',str(out),'cpu'],stdout=subprocess.DEVNULL)
root=psutil.Process(proc.pid);peak=0
while proc.poll() is None:
    rss=0
    try:
        for q in [root]+root.children(recursive=True):
            try:rss+=q.memory_info().rss
            except (psutil.NoSuchProcess,psutil.AccessDenied):pass
    except psutil.NoSuchProcess:pass
    peak=max(peak,rss);time.sleep(.05)
assert proc.returncode==0
v=json.loads(out.read_text());v['peak_sampled_process_tree_rss_bytes']=peak
out.write_text(json.dumps(v,indent=2));print(json.dumps(v))
