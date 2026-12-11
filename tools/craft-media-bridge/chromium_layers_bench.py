"""Actual Chromium capture on a verified native journal. No mocked browser."""
import pathlib,sys,subprocess,json,hashlib,os
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();browser=pathlib.Path(sys.argv[3]).resolve();root.mkdir(parents=True,exist_ok=True)
def cmd(*args,ok=True):
 p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=180)
 if not ok:
  assert p.returncode!=0,args
  return p.stderr.decode(errors="replace")
 assert p.returncode==0,(args,p.stderr.decode(errors="replace"))
 return p.stdout
source=root/"native.mp4"
subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","color=red:s=64x48:r=30:d=2","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-use_editlist","0",str(source)],check=True,timeout=60)
v1=root/"v1.json";v2=root/"v2.json";j=root/"journal"
cmd("plan",v1,"-","cine","",source);p=json.loads(v1.read_text());p["profile"]="test";p["assume_sdr"]=True;p["shots"][0]["frames"]=60;v1.write_text(json.dumps(p))
cmd("migrate",v1,v2);cmd("edit-init",v2,j)
cmd("sequence-rate",j,0,"to60",60,1,"exact")
view=json.loads(cmd("media-library",j));stamp=view["status"];asset=p["shots"][0]["sha256"]
def shape(rgba,rect,start=0,end=120,keys=None):
 return {"shape":"rectangle","start":start,"end":end,"rgba":rgba,"keys":keys or [{"frame":start,"rect":rect,"opacity":1}]}
q={"revision":stamp["revision"],"document_sha256":stamp["document_sha256"],"width":64,"height":48,"bands":[{"after_video_track":None,"graphics":[shape([0,255,0,255],[0,0,0.5,0.5])]}, {"after_video_track":"V1","graphics":[shape([255,0,0,128],[0,0,0.25,0.25]),shape([0,0,255,255],[0.5,0.5,0.25,0.25],keys=[{"frame":0,"rect":[0.5,0.5,0.25,0.25],"opacity":1},{"frame":8,"rect":[0.75,0.5,0.25,0.25],"opacity":1}])]}],"frames":[0,1,8,9,0,8,0]}
req=root/"request.json";req.write_text(json.dumps(q))
def capture(name):
 dest=root/name;r=json.loads(cmd("chromium-capture",j,req,browser,dest));assert r==json.loads((dest/"manifest.json").read_text());return r,dest
r,dest=capture("capture-a");r2,dest2=capture("capture-b")
assert r["native_hdr_composited"] is False and r["fps"]=={"num":60,"den":1}
assert r["browser_starts"]==2 and r["window_hits"]==5,(r["browser_starts"],r["window_hits"],r["window_frames"])
assert r["peak_cached_rgba_bytes"]<=8*1024*1024
def pixel(raw,x,y):return list(raw[(y*64+x)*4:(y*64+x+1)*4])
for a,b in zip(r["frames"],r2["frames"]):
 f=a["frame"];assert a==b and a["sample_start"]==800*f and a["sample_end"]==800*(f+1)
 assert [x["kind"] for x in a["order"]]==["chromium_sdr","native_media","chromium_sdr"]
 assert a["order"][1]["source_sample"]==800*f and a["order"][1]["source_sha256"]==asset
 for l in a["layers"]:
  raw=(dest/l["file"]).read_bytes();assert len(raw)==64*48*4 and hashlib.sha256(raw).hexdigest()==l["sha256"]
  assert raw==(dest2/l["file"]).read_bytes()
  assert l["signal"]["route"]=="chromium_sdr_layer" and l["signal"]["bits"]==8
  if l["band"]==0:assert pixel(raw,2,2)==[0,255,0,255] and pixel(raw,63,47)==[0,0,0,0]
  else:assert pixel(raw,2,2)==[255,0,0,128] and pixel(raw,63,47)==[0,0,0,0]
assert pixel((dest/"frame-0-band-1.rgba").read_bytes(),35,25)==[0,0,255,255]
assert pixel((dest/"frame-8-band-1.rgba").read_bytes(),35,25)==[0,0,0,0]
assert pixel((dest/"frame-8-band-1.rgba").read_bytes(),50,25)==[0,0,255,255]
q["revision"]=0;req.write_text(json.dumps(q));assert "Stale" in cmd("chromium-capture",j,req,browser,root/"stale",ok=False);assert not (root/"stale").exists()
q["revision"]=stamp["revision"];q["bands"][0]["graphics"][0]["source"]="file:///secret";req.write_text(json.dumps(q));cmd("chromium-capture",j,req,browser,root/"arbitrary",ok=False);assert not (root/"arbitrary").exists()
report={"status":"PASS","scope":"real Chromium graphics only; native source slots are not decoded/composited by this stage","exact_repeat_capture":True,"seek_and_alpha":True,"native_slot_order":True,"stale_and_arbitrary_source_rejected":True,"browser_starts":r["browser_starts"],"window_hits":r["window_hits"],"window_frames":r["window_frames"],"cached_bytes":r["peak_cached_rgba_bytes"],"first_session_ms":r["elapsed_ms"],"second_session_ms":r2["elapsed_ms"],"manifest":r}
(root/"chromium-report.json").write_text(json.dumps(report,indent=2));print(json.dumps({k:v for k,v in report.items() if k!="manifest"}))
