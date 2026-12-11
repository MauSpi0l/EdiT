"""Real grade proof, scoped agent, journal replay and deterministic output."""
import json,pathlib,subprocess,sys,hashlib
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();root.mkdir(parents=True,exist_ok=True)
def cmd(*args,ok=True):
 p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=180)
 if not ok:assert p.returncode!=0,args;return p.stderr.decode(errors="replace")
 assert p.returncode==0,(args,p.stderr.decode(errors="replace"));return p.stdout
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
source=root/"gray.mp4"
subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","color=gray:s=64x36:r=30:d=2","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-use_editlist","0",str(source)],check=True,timeout=90)
v1=root/"v1.json";v2=root/"v2.json";j=root/"journal";cmd("plan",v1,"-","cine","",source);d=json.loads(v1.read_text());d["profile"]="test";d["look"]="neutral";d["shots"][0]["frames"]=60;v1.write_text(json.dumps(d));cmd("migrate",v1,v2);cmd("edit-init",v2,j)
baseline=sha(j/"baseline.json");source_hash=sha(source);item="v:"+d["shots"][0]["id"];asset=d["shots"][0]["sha256"]
cube="LUT_3D_SIZE 2\n"+"".join(f"{r} {g} {b}\n" for b in range(2) for g in range(2) for r in range(2))
grade={"domain":"sdr","nodes":[{"op":"grade","input":0,"exposure_milli_ev":1000,"saturation_ppm":1000000,"contrast_ppm":1000000,"strength_ppm":1000000,"strength_keys":[{"frame":0,"value":0},{"frame":10,"value":1000000}],"region":{"center_ppm":[250000,500000],"size_ppm":[500000,1000000],"feather_ppm":0},"master_curve_ppm":[[0,0],[1000000,1000000]]},{"op":"mix","a":0,"b":1,"weight_ppm":1000000}],"output":2,"lut_cube":cube}
q={"expected_revision":0,"request_id":"grade-1","change":{"action":"edit","ops":[{"op":"set_color_program","id":item,"source_sha256":asset,"program":grade}]}}
req=root/"grade.json";req.write_text(json.dumps(q))
def status():return json.loads(cmd("edit-status",j))
before=status();preview=json.loads(cmd("color-preview",j,req,10));assert not preview["applied"] and status()==before and preview["before_sha256"]!=preview["after_sha256"]
assert all(k in preview["before"] and k in preview["after"] for k in ["channels","histogram","waveform","vectorscope"])
# Real scoped MCP measurement, then preview token for the exact journal operation.
with subprocess.Popen([str(exe),"mcp-stdio",str(j),"--allow-edits"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as proc:
 def rpc(method,params=None,i=1):
  v={"jsonrpc":"2.0","method":method}
  if i is not None:v["id"]=i
  if params is not None:v["params"]=params
  proc.stdin.write(json.dumps(v)+"\n");proc.stdin.flush()
  if i is not None:return json.loads(proc.stdout.readline())["result"]
 rpc("initialize",{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"color-bench","version":"1"}});rpc("notifications/initialized",i=None)
 def call(name,args,i):
  r=rpc("tools/call",{"name":name,"arguments":args},i);assert not r["isError"],r;return json.loads(r["content"][0]["text"])
 actual=call("project_color_preview",{"request":q,"frame":10},2);assert actual["after_sha256"]==preview["after_sha256"]
 proposed=call("project_preview",q,3);assert not proposed["applied"] and status()==before
 committed=call("project_commit",{"preview_token":proposed["preview_token"]},4);assert committed["applied"] and committed["receipt"]["document_sha256"]==preview["proposed_document_sha256"]
 proc.stdin.close();assert proc.wait(timeout=10)==0
def proof(f,name):
 p=root/(name+".ppm");cmd("sequence-proof",j,f,480,p);return p
after=proof(10,"after");assert sha(after)==preview["after_sha256"]
raw=after.read_bytes().split(b"\n",3)[3]
def pixel(x,y):return list(raw[(y*320+x)*3:(y*320+x+1)*3])
left,right=pixel(40,80),pixel(280,80);assert all(a>b+20 for a,b in zip(left,right)),(left,right)
q={"expected_revision":1,"request_id":"undo-grade","change":{"action":"undo"}};req.write_text(json.dumps(q));cmd("edit-commit",j,req);assert sha(proof(10,"undo"))==preview["before_sha256"]
q={"expected_revision":2,"request_id":"redo-grade","change":{"action":"redo"}};req.write_text(json.dumps(q));cmd("edit-commit",j,req);assert sha(proof(10,"redo"))==preview["after_sha256"]
assert sha(j/"baseline.json")==baseline and sha(source)==source_hash
report={"status":"PASS","before_sha256":preview["before_sha256"],"after_sha256":preview["after_sha256"],"masked_left_rgb":left,"ungraded_right_rgb":right,"mcp_exact_commit":True,"undo_redo_exact":True,"source_unchanged":True}
(root/"professional-color-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)
