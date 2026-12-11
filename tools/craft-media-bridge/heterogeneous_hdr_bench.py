"""Real Chromium + PQ/HLG/SDR native mixed frames and independent nits oracle."""
import json, pathlib, sys, subprocess, hashlib, struct, math
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();browser=pathlib.Path(sys.argv[3]).resolve();root.mkdir(parents=True,exist_ok=True)
def cmd(*a,ok=True):
 p=subprocess.run([str(exe),*map(str,a)],capture_output=True,timeout=180)
 if not ok:assert p.returncode!=0,a;return p.stderr.decode(errors="replace")
 assert p.returncode==0,(a,p.stderr.decode(errors="replace"))
 return p.stdout
def pq(n):
 m1=2610/16384;m2=2523/32;c1=3424/4096;c2=2413/128;c3=2392/128
 x=(n/10000)**m1;return ((c1+c2*x)/(1+c3*x))**m2
def invpq(v):
 m1=2610/16384;m2=2523/32;c1=3424/4096;c2=2413/128;c3=2392/128
 x=v**(1/m2);return 10000*(max(0,x-c1)/(c2-c3*x))**(1/m1)
def hlg(v):return v*v/3 if v<=.5 else (math.exp((v-.55991073)/.17883277)+.28466892)/12
def source(name,transfer,prim,matrix,code):
 w,h=64,36;y=round(64+876*code);raw=struct.pack("<H",y)*(w*h)+struct.pack("<H",512)*(w*h//2)
 inp=root/(name+".yuv");inp.write_bytes(raw*33);out=root/(name+".mp4")
 subprocess.run(["ffmpeg","-v","error","-y","-f","rawvideo","-pixel_format","yuv420p10le","-video_size",f"{w}x{h}","-framerate","30","-i",str(inp),"-c:v","libx265","-preset","ultrafast","-threads","1","-x265-params",f"lossless=1:pools=1:frame-threads=1:bframes=0:colorprim={prim}:transfer={transfer}:colormatrix={matrix}:range=limited","-tag:v","hvc1","-use_editlist","0","-pix_fmt","yuv420p10le","-color_primaries",prim,"-color_trc",transfer,"-colorspace",matrix,"-color_range","tv",str(out)],check=True,timeout=90)
 info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_streams","-of","json",str(out)]))["streams"][0]
 assert (info.get("color_primaries"),info.get("color_transfer"),info.get("color_space"),info.get("color_range"))==(prim,transfer,matrix,"tv"),info
 return out,(y-64)/876
p,pc=source("pq","smpte2084","bt2020","bt2020nc",pq(800))
h,hc=source("hlg","arib-std-b67","bt2020","bt2020nc",.75)
s,sc=source("sdr","bt709","bt709","bt709",1.)
expected={"pq":invpq(pc),"hlg":1000*hlg(hc)**1.2,"sdr":203.}
v1=root/"v1.json";v2=root/"v2.json";j=root/"journal"
music=root/"tone.wav";subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=3","-c:a","pcm_s16le",str(music)],check=True,timeout=60)
cmd("plan-hdr",v1,music,"cine","",p,h,s);v=json.loads(v1.read_text());v["profile"]="test";v["look"]="neutral";v["fit"]="contain"
for shot in v["shots"]:shot["frames"]=30;shot["start"]=0;shot["title"]="";shot["template"]="none";shot["dialogue"]=False;shot["locked"]=False
v1.write_text(json.dumps(v));cmd("migrate",v1,v2);cmd("edit-init",v2,j)
request=root/"edit.json";request.write_text(json.dumps({"expected_revision":0,"request_id":"native-overlay","change":{"action":"edit","ops":[{"op":"add_video_track","id":"V2"},{"op":"insert_media","id":"hlg-top","asset":v["shots"][1]["sha256"],"video_track":"V2","dialogue_track":None,"start_frame":0,"frames":15,"source_start":0}]}}));cmd("edit-commit",j,request)
stamp=json.loads(cmd("media-library",j))["status"]
def rect(rgba,box):
 return {"shape":"rectangle","start":0,"end":90,"rgba":rgba,"keys":[{"frame":0,"rect":box,"opacity":1}]}
q={"revision":stamp["revision"],"document_sha256":stamp["document_sha256"],"width":320,"height":180,"bands":[{"after_video_track":None,"graphics":[rect([255,0,255,255],[0,0,1,1])]}, {"after_video_track":"V1","graphics":[rect([255,255,255,255],[.5,0,.5,.5])]}, {"after_video_track":"V2","graphics":[rect([255,255,255,128],[0,0,.5,.5])]}],"frames":[0,1,16,31,61,0]}
req=root/"scene.json";req.write_text(json.dumps(q));cfg=root/"hdr.json";cfg.write_text(json.dumps({"peak_nits":1000,"knee_nits":400,"white_nits":203,"mode":"pq"}))
out=root/"composed";r=json.loads(cmd("chromium-hdr",j,req,browser,cfg,out))
assert r==json.loads((out/"manifest.json").read_text()) and r["native_hdr_composited"]
assert r["frames"][0]==r["frames"][-1]
assert {x["raster"] for x in r["native_sources"]}=={"pq2020","hlg2020","linear2020_relative"}
def pixel(raw,x,y):return [v*10000 for v in struct.unpack_from("<3f",raw,(y*320+x)*12)]
observed={}
for record in r["frames"]:
 f=record["frame"];raw=(out/record["linear_file"]).read_bytes();assert len(raw)==320*180*12
 assert hashlib.sha256(raw).hexdigest()==record["linear_sha256"]
 assert record["sample_start"]==1600*f and record["sample_end"]==1600*(f+1)
 base=expected["hlg" if f<15 or 30<=f<60 else "pq" if f<30 else "sdr"]
 untouched=pixel(raw,240,135);half=pixel(raw,40,40);middle=pixel(raw,240,40)
 want_half=base*(127/255)+203*(128/255);want_middle=base if f<15 else 203
 for label,actual,want in [("native",untouched,base),("half",half,want_half),("middle",middle,want_middle)]:
  assert max(abs(x-want) for x in actual)<=4,(f,label,actual,want)
 pqraw=(out/record["pq_file"]).read_bytes();assert len(pqraw)==320*180*6 and hashlib.sha256(pqraw).hexdigest()==record["pq_sha256"]
 assert (out/record["proof_file"]).read_bytes().startswith(b"P6\n320 180\n255\n")
 observed[str(f)]={"native_nits":untouched,"half_nits":half,"middle_nits":middle,"expected_native":base,"expected_half":want_half,"expected_middle":want_middle}
q["revision"]=0;req.write_text(json.dumps(q));assert "Stale" in cmd("chromium-hdr",j,req,browser,cfg,root/"stale",ok=False);assert not (root/"stale").exists()
report={"status":"PASS","independent_expected_nits":expected,"observed":observed,"max_allowed_error_nits":4,"native_decoder_opens":r["native_decoder_opens"],"browser_starts":r["browser_starts"],"browser_window_hits":r["browser_window_hits"],"composition_ms":r["composition_ms"],"exact_duplicate":True,"stale_rejected":True,"scope":"actual mixed frame artifacts, not sustained FPS or encoded delivery"}
(root/"heterogeneous-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)

# Input 4 regression: a keyed HDR grade is applied before graphics and does
# not clamp to SDR white or master peak in the linear artifact.
grade={"expected_revision":stamp["revision"],"request_id":"hdr-grade","change":{"action":"edit","ops":[{"op":"set_color_program","id":"v:"+v["shots"][0]["id"],"source_sha256":v["shots"][0]["sha256"],"program":{"domain":"hdr","exposure_milli_ev":0,"exposure_keys":[{"frame":15,"value":1000},{"frame":16,"value":1000}]}}]}}
request.write_text(json.dumps(grade));cmd("edit-commit",j,request)
newstamp=json.loads(cmd("media-library",j))["status"];q["revision"]=newstamp["revision"];q["document_sha256"]=newstamp["document_sha256"];q["frames"]=[16];req.write_text(json.dumps(q))
graded=root/"graded";g=json.loads(cmd("chromium-hdr",j,req,browser,cfg,graded));gr=g["frames"][0];raw=(graded/gr["linear_file"]).read_bytes();actual=pixel(raw,240,135);target=2*expected["pq"];assert max(abs(x-target) for x in actual)<=8,(actual,target);assert min(actual)>1000
half=pixel(raw,40,40);assert max(abs(x-(target*127/255+203*128/255)) for x in half)<=8
report["hdr_grade_above_master_peak"]={"expected_nits":target,"observed_nits":actual,"half_overlay_nits":half};(root/"heterogeneous-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)
