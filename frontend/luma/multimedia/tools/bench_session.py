"""Loopback native session throughput benchmark; not physical display or audio latency.
Use an existing session URL with its token fragment. Never logs the token.
Python standard library. No edits performed.
"""
import argparse,json,time,statistics,urllib.request,urllib.parse,struct,hashlib
def main():
 p=argparse.ArgumentParser();p.add_argument("url");p.add_argument("--batches",type=int,default=24);p.add_argument("--mode",choices=["video","av"],default="av");p.add_argument("--batch",type=int,default=8,choices=range(1,9));p.add_argument("--execution",choices=["adaptive","serial","parallel"],default=None);a=p.parse_args()
 u=urllib.parse.urlsplit(a.url)
 if u.scheme!="http" or u.hostname!="127.0.0.1" or not u.port or u.path!="/" or u.query or u.username or len(u.fragment)!=64 or not all(c in "0123456789abcdefABCDEF" for c in u.fragment):raise SystemExit("Expected local native session URL")
 if not 1<=a.batches<=2250:raise SystemExit("1–2250 batches required")
 origin=f"http://127.0.0.1:{u.port}";headers={"Content-Type":"application/json","Origin":origin,"X-Luma-Token":u.fragment}
 # Disable proxy configuration and reject redirects, so token cannot leave loopback.
 class NoRedirect(urllib.request.HTTPRedirectHandler):
  def redirect_request(self,*args,**kwargs):return None
 opener=urllib.request.build_opener(urllib.request.ProxyHandler({}),NoRedirect())
 def rpc(x,binary=False):
  req=urllib.request.Request(origin+"/rpc",data=json.dumps(x).encode(),headers=headers)
  with opener.open(req,timeout=180) as f:
   data=f.read(8*1024*1024+1)
  if len(data)>8*1024*1024:raise RuntimeError("Response limit")
  return data if binary else json.loads(data)
 state=rpc({"method":"view"});status=state["status"];total=state["frames"]
 def fetch(start,count):
  req={"method":"av_batch" if a.mode=="av" else "preview_batch","revision":status["revision"],"document_sha256":status["document_sha256"],"start":start,"count":count}
  if a.mode=="av":
   req["mix"]={"raw_dialogue":True,"master_gain":.65}
   if a.execution is not None:req["execution"]=a.execution
  t=time.perf_counter();data=rpc(req,True);ms=(time.perf_counter()-t)*1000
  magic,w,h,n,at,hits,opens=struct.unpack_from("<4sIIIQII",data)
  if magic!=(b"LAV1" if a.mode=="av" else b"LMB1") or n!=count or at!=start or not 1<=w<=480 or not 1<=h<=480 or len(data)!=32+w*h*3*n+(n*12800 if a.mode=="av" else 0):raise RuntimeError("Invalid batch")
  return ms,hits,hashlib.sha256(data[32:]).hexdigest()
 rows=[]
 for start in range(0,min(total,a.batches*a.batch),a.batch):
  n=min(a.batch,total-start);ms,hits,sha=fetch(start,n);rows.append({"start":start,"frames":n,"ms":ms,"rgb_hits":hits,"sha256":sha})
 warm=[];last=rows[-1]
 for _ in range(5):
  ms,hits,sha=fetch(last["start"],last["frames"])
  if sha!=last["sha256"]:raise RuntimeError("Warm parity mismatch")
  warm.append(ms)
 times=[r["ms"] for r in rows];frames=sum(r["frames"] for r in rows)
 def p95(values):return sorted(values)[max(0,(__import__("math").ceil(.95*len(values))-1))]
 print(json.dumps({"schema":1,"scope":"Serial loopback batch transport incl decode, not physical playback","provider":state.get("preview_provider"),"mode":a.mode,"batch_frames":a.batch,"execution":a.execution,"frames":frames,"first_request_ms":times[0],"median_ms":statistics.median(times),"p95_ms":p95(times),"warm_median_ms":statistics.median(warm),"warm_p95_ms":p95(warm),"throughput_fps":frames*1000/sum(times),"deadline_misses":sum(r["ms"]>r["frames"]*1000/30 for r in rows),"rows":rows,"audio_stats":rpc({"method":"av_stats"})},indent=2))
if __name__=="__main__":main()
