"""Production output resolution receipt. This is not a physical display benchmark."""
import json,os,platform,pathlib,subprocess,time,math
import psutil
P=pathlib.Path
out=P(os.environ.get("E234_RECEIPT_DIR","e234-receipts")).resolve()
out.mkdir(parents=True,exist_ok=True)
def pct(samples,p):
 s=sorted(samples)
 return s[max(0,math.ceil(p*len(s))-1)] if s else None
def run():
 meta=dict(commit=subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip(),os=platform.platform(),cpu=platform.processor() or platform.machine(),logical_cores=psutil.cpu_count(),ram_bytes=psutil.virtual_memory().total,physical_present=False,hardware_gpu_certified=False)
 (out/"host.json").write_text(json.dumps(meta,indent=2))
 build=subprocess.run(["cargo","+1.85.0","test","--release","--locked","-p","douno-studio","--test","commands","--no-run","--message-format=json"],text=True,stdout=subprocess.PIPE,check=False)
 (out/"build.jsonl").write_text(build.stdout,encoding="utf-8")
 if build.returncode:raise SystemExit(build.returncode)
 candidates=[j["executable"] for line in build.stdout.splitlines() if line.startswith("{") for j in [json.loads(line)] if j.get("reason")=="compiler-artifact" and j.get("target",{}).get("name")=="commands" and j.get("executable")]
 assert len(candidates)==1,candidates
 peak=0;cpu_seconds={};samples=0;start=time.monotonic()
 env=dict(os.environ,E234_RECEIPT_DIR=str(out))
 with (out/"production.log").open("w",encoding="utf-8") as log:
  proc=subprocess.Popen([candidates[0],"e234_production_graphics","--exact","--ignored","--nocapture","--test-threads=1"],stdout=log,stderr=subprocess.STDOUT,env=env)
  parent=psutil.Process(proc.pid)
  while proc.poll() is None:
   try:tree=[parent]+parent.children(recursive=True)
   except psutil.Error:tree=[]
   rss=0
   for p in tree:
    try:
     rss+=p.memory_info().rss
     c=p.cpu_times();key=(p.pid,p.create_time());cpu_seconds[key]=max(cpu_seconds.get(key,0),c.user+c.system)
    except psutil.Error:pass
   peak=max(peak,rss);samples+=1
   if time.monotonic()-start>1200:
    for p in reversed(tree):
     try:p.kill()
     except psutil.Error:pass
    proc.kill();break
   time.sleep(.05)
  code=proc.wait()
 result=dict(meta,exit_code=code,elapsed_s=time.monotonic()-start,process_tree_peak_sampled_rss_bytes=peak,observed_cpu_seconds_lower_bound=sum(cpu_seconds.values()),sampling_interval_ms=50,sample_count=samples,scope="release test process and observed children, excluding compilation; RSS sum can double-count shared pages")
 (out/"resources.json").write_text(json.dumps(result,indent=2))
 print((out/"production.log").read_text(encoding="utf-8",errors="replace"))
 if code:raise SystemExit(code)
 for name in ["fhd","uhd"]:
  p=out/f"e234-{name}.json";r=json.loads(p.read_text());assert r["exact_rgb"] and r["journal_isolation"]
  warm=[v["warm_ms"] for v in r["samples"]];cold=[v["cold_ms"] for v in r["samples"]]
  r["summary"]={"paired_sample_count":len(warm),"warm_median_ms":pct(warm,.5),"cold_median_ms":pct(cold,.5),"warm_max_ms":max(warm),"note":"small paired corpus, not sustained FPS or physical latency"}
  p.write_text(json.dumps(r,indent=2));print(json.dumps(r["summary"]))
if __name__=="__main__":run()
