"""Actual complete SDR/PQ/HLG 10-bit MP4 exports from the same graded mixed journal.
Independent decoded neutral-patch oracle; no reliance on output tags alone."""
import json,pathlib,sys,subprocess,hashlib,struct,math,array
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();browser=pathlib.Path(sys.argv[3]).resolve()
j=root/"journal";scene=root/"scene.json";cfg=root/"hdr.json"
def cmd(*a,ok=True):
 p=subprocess.run([str(exe),*map(str,a)],capture_output=True,timeout=600)
 if not ok:assert p.returncode!=0,a;return p.stderr.decode(errors="replace")
 assert p.returncode==0,(a,p.stderr.decode(errors="replace"));return json.loads(p.stdout)
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
q=json.loads(scene.read_text());q["frames"]=[0];scene.write_text(json.dumps(q));mix=root/"delivery-mix.json";mix.write_text("{}")
cache=root/"delivery-cache";cache.mkdir(exist_ok=True)
before=cmd("edit-status",j);sources={p:sha(p) for p in [*root.glob("*.mp4"),root/"tone.wav"]}
proof=cmd("chromium-hdr",j,scene,browser,cfg,root/"delivery-proof");ref=proof["frames"][0]["pq_sha256"]
def invpq(v):
 m1=2610/16384;m2=2523/32;c1=3424/4096;c2=2413/128;c3=2392/128
 x=v**(1/m2);return 10000*(max(0,x-c1)/(c2-c3*x))**(1/m1)
def hlg(v):return v*v/3 if v<=.5 else (math.exp((v-.55991073)/.17883277)+.28466892)/12
def inv709(v):return v/4.5 if v<.081 else ((v+.099)/1.099)**(1/.45)
def shoulder(n):return n if n<=400 else 400+600*(n-400)/(600+n-400)
r3=json.loads((root/"heterogeneous-report.json").read_text());grade=r3["hdr_grade_above_master_peak"]["expected_nits"]
expected=shoulder(grade);rows=[]
for target,prim,tr,mat in [("pq","bt2020","smpte2084","bt2020nc"),("hlg","bt2020","arib-std-b67","bt2020nc"),("sdr","bt709","bt709","bt709")]:
 out=root/(target+"-delivery.mp4");r=cmd("chromium-deliver",j,scene,browser,cfg,target,mix,out,cache)
 assert r["frames"]==90 and r["samples_per_channel"]==144000 and r["sha256"]==sha(out)
 assert r["graphics"]["static_scene"] and r["graphics"]["browser_starts"]==1 and r["graphics"]["window_hits"]==89,r["graphics"]
 assert r["max_pre_mapping_channel_nits"]>1000 and r["revision"]==before["revision"]
 if target=="pq":assert r["first_rgb48_sha256"]==ref
 info=json.loads(subprocess.check_output(["ffprobe","-v","error","-count_frames","-show_streams","-of","json",str(out)],timeout=90))
 v=next(x for x in info["streams"] if x["codec_type"]=="video");a=next(x for x in info["streams"] if x["codec_type"]=="audio")
 assert (v["color_primaries"],v["color_transfer"],v["color_space"],v["color_range"],v["pix_fmt"],v["nb_read_frames"])==(prim,tr,mat,"tv","yuv420p10le","90")
 assert a["sample_rate"]=="48000" and a["channels"]==2 and abs(float(a["duration"])-3)<.04
 pcm=array.array("f");pcm.frombytes(subprocess.check_output(["ffmpeg","-v","error","-i",str(out),"-map","0:a:0","-f","f32le","-"],timeout=90));assert abs(len(pcm)//2-144000)<=2048
 rms=math.sqrt(sum(x*x for x in pcm)/len(pcm));assert .001<rms<.9,rms
 raw=subprocess.check_output(["ffmpeg","-v","error","-i",str(out),"-an","-vf","select=eq(n\\,16)","-frames:v","1","-pix_fmt","yuv420p10le","-f","rawvideo","-"],timeout=90)
 assert len(raw)==320*180*3
 # Uniform interior neutral PQ patch above the graphics. Average 16 pixels.
 codes=[struct.unpack_from("<H",raw,2*(y*320+x))[0] for y in range(130,134) for x in range(235,239)];code=sum(codes)/len(codes)
 signal=(code-64)/876
 if target=="pq":observed=invpq(signal);want=expected;tol=20.
 elif target=="hlg":observed=1000*hlg(signal)**1.2;want=expected;tol=20.
 else:observed=inv709(signal);want=expected/(203+expected);tol=.035
 assert abs(observed-want)<=tol,(target,observed,want,codes)
 rows.append({"target":target,"decoded_value":observed,"expected":want,"units":"relative_linear" if target=="sdr" else "nits","absolute_error":abs(observed-want),"tolerance":tol,"decoded_y10":code,"decoded_audio_rms":rms,"decoded_audio_samples_per_channel":len(pcm)//2,"report":r})
assert len({x["report"]["linear_sequence_sha256"] for x in rows})==1
assert len({x["report"]["master_pcm_sha256"] for x in rows})==1
assert before==cmd("edit-status",j) and all(sha(p)==h for p,h in sources.items())
# A dynamic scene must cross several windows without restarting Chromium.
q["bands"][-1]["graphics"][0]["keys"].append({"frame":89,"rect":[0,0,.5,.5],"opacity":.25})
scene.write_text(json.dumps(q))
dynamic=cmd("chromium-deliver",j,scene,browser,cfg,"pq",mix,root/"dynamic-delivery.mp4",cache)
g=dynamic["graphics"]
assert g["persistent_browser"] and not g["static_scene"] and g["browser_starts"]==1 and g["window_frames"]<90,g
assert dynamic["frames"]==90 and dynamic["first_rgb48_sha256"]==ref
assert dynamic["linear_sequence_sha256"]!=rows[0]["report"]["linear_sequence_sha256"]
assert dynamic["master_pcm_sha256"]==rows[0]["report"]["master_pcm_sha256"]
q["revision"]=0;scene.write_text(json.dumps(q));bad=root/"stale-delivery.mp4";assert "Stale" in cmd("chromium-deliver",j,scene,browser,cfg,"pq",mix,bad,cache,ok=False);assert not bad.exists()
report={"status":"PASS","targets":rows,"same_linear_and_pcm":True,"pq_first_frame_exact_proof":True,"stale_rejected":True,"source_unchanged":True,"dynamic_persistent":dynamic}
(root/"universal-delivery-report.json").write_text(json.dumps(report,indent=2));print(json.dumps({"status":"PASS","targets":[{k:v for k,v in x.items() if k!="report"}|{"browser_starts":x["report"]["graphics"]["browser_starts"],"window_hits":x["report"]["graphics"]["window_hits"],"render_encode_ms":x["report"]["render_encode_ms"],"total_ms":x["report"]["total_ms"]} for x in rows]}),flush=True)
