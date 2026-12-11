"""Real journal import of three media kinds without modifying baseline.
Checks actual proof/audio delivery, undo/redo, duplicate and mutation refusal."""
import pathlib,subprocess,sys,json,hashlib,struct,os
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();root.mkdir(parents=True,exist_ok=True)
def cmd(*args,ok=True):
    p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=180)
    if ok:
        assert p.returncode==0,(args,p.stderr.decode(errors="replace"))
        return json.loads(p.stdout) if p.stdout.strip() and args[0] not in ('plan','migrate') else None
    assert p.returncode!=0,args
    return p.stderr.decode(errors="replace")
def ff(*args):
    subprocess.run(["ffmpeg","-v","error","-y",*map(str,args)],check=True,timeout=90)
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
base=root/"base.mp4";video=root/"new.mp4";still=root/"still.png";audio=root/"sound.wav"
def make(p,c):
    ff("-f","lavfi","-i",f"color={c}:s=64x48:r=30:d=1","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-use_editlist","0",p)
make(base,"red");make(video,"green")
ff("-f","lavfi","-i","color=blue:s=64x48","-frames:v","1","-threads","1","-pix_fmt","rgb24",still)
ff("-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=1","-c:a","pcm_s16le",audio)
originals={str(p):sha(p) for p in [base,video,still,audio]}
v1=root/"v1.json";v2=root/"v2.json";j=root/"journal"
cmd("plan",v1,"-","cine","",base);p=json.loads(v1.read_text());p["profile"]="test";p["assume_sdr"]=True;p["shots"][0]["frames"]=30;v1.write_text(json.dumps(p))
cmd("migrate",v1,v2);cmd("edit-init",v2,j)
baseline=sha(j/"baseline.json");initial=cmd("media-library",j);assert initial["status"]["revision"]==0
a=cmd("media-ingest",j,0,"video-import","video",video);b=cmd("media-ingest",j,1,"still-import","image",still,12);c=cmd("media-ingest",j,2,"audio-import","audio",audio)
assert [x["receipt"]["revision"] for x in [a,b,c]]==[1,2,3]
assert a["media"]["media_sha256"]==sha(video) and b["media"]["frames"]==12 and c["media"]["has_audio"]
assert cmd("media-ingest",j,3,"duplicate","video",video)["duplicate"]
assert cmd("media-library",j)["status"]["revision"]==3
def edit(rev,name,change,ok=True):
    path=root/(name+".json");path.write_text(json.dumps({"expected_revision":rev,"request_id":name,"change":change}))
    return cmd("edit-commit",j,path,ok=ok)
ops=[{"op":"add_video_track","id":"V2"},{"op":"add_dialogue_track","id":"A3"},{"op":"insert_media","id":"new-video","asset":a["asset"],"video_track":"V2","dialogue_track":None,"start_frame":0,"frames":10,"source_start":0},{"op":"insert_media","id":"new-still","asset":b["asset"],"video_track":"V2","dialogue_track":None,"start_frame":10,"frames":12,"source_start":0},{"op":"insert_audio","id":"new-audio","asset":c["asset"],"track":"A3","start_frame":5,"frames":15,"source_start":0}]
edit(3,"insert",{"action":"edit","ops":ops});assert cmd("media-library",j)["status"]["revision"]==4
def rgb(frame,name):
    path=root/(name+".ppm");cmd("sequence-proof",j,frame,64,path)
    data=path.read_bytes();magic,geom,depth,pix=data.split(b"\n",3);w,h=map(int,geom.split());assert magic==b"P6" and depth==b"255" and len(pix)==w*h*3;return tuple(sum(pix[k::3])/len(pix[k::3]) for k in range(3))
green=rgb(2,"green");blue=rgb(12,"blue");red=rgb(25,"red")
# Independent single-source reference and decoded original, with the same proof geometry.
# Do not relax the visual gate on a platform-specific disagreement.
single=root/"green-single-v1.json";single2=root/"green-single-v2.json";singlej=root/"green-single-journal"
cmd("plan",single,"-","cine","",video);sp=json.loads(single.read_text());sp["profile"]="test";sp["assume_sdr"]=True;sp["shots"][0]["frames"]=30;single.write_text(json.dumps(sp))
cmd("migrate",single,single2);cmd("edit-init",single2,singlej);singleppm=root/"green-single.ppm";cmd("sequence-proof",singlej,2,64,singleppm)
gbytes=singleppm.read_bytes().split(b"\n",3)[3];singlemean=tuple(sum(gbytes[k::3])/len(gbytes[k::3]) for k in range(3))
direct=subprocess.check_output(["ffmpeg","-v","error","-i",str(video),"-frames:v","1","-f","rawvideo","-pix_fmt","rgb24","pipe:1"],timeout=30)
directmean=tuple(sum(direct[k::3])/len(direct[k::3]) for k in range(3))
diagnostic={"green":green,"blue":blue,"red":red,"single_green":singlemean,"direct_green":directmean,"green_proof_sha":sha(root/"green.ppm"),"single_proof_sha":sha(singleppm),"ffmpeg":subprocess.check_output(["ffmpeg","-version"],text=True).splitlines()[0]}
(root/"ingestion-color-diagnostic.json").write_text(json.dumps(diagnostic,indent=2));print(json.dumps(diagnostic),flush=True)
assert green[1]>green[0]+40 and green[1]>green[2]+40,green
assert sha(root/"green.ppm")==sha(singleppm),"multitrack proof differs from independent same-source proof"
assert blue[2]>blue[0]+80 and blue[2]>blue[1]+80,blue
assert red[0]>red[1]+80 and red[0]>red[2]+80,red
pcm=root/"master.raw";cmd("sequence-audio",j,pcm,root/"cache",0,48000)
raw=pcm.read_bytes();assert len(raw)==48000*8
assert not any(raw[:5*1600*8]) and any(raw[5*1600*8:20*1600*8]) and not any(raw[20*1600*8:])
cmd("sequence-render",j,root/"legacy.mp4",root/"legacy-cache",ok=False)
delivery=cmd("sequence-render-mixed",j,root/"mixed.mp4",root/"mix-cache",root/"blocks")
assert delivery["frames"]==30 and delivery["samples_per_channel"]==48000
edit(4,"undo-insert",{"action":"undo"});assert cmd("media-library",j)["status"]["revision"]==5
edit(5,"undo-audio",{"action":"undo"});assert c["asset"] not in cmd("media-library",j)["assets"]
edit(6,"redo-audio",{"action":"redo"});assert c["asset"] in cmd("media-library",j)["assets"]
edit(7,"redo-insert",{"action":"redo"});assert rgb(12,"redo-blue")==blue
assert sha(j/"baseline.json")==baseline
assert all(sha(pathlib.Path(p))==h for p,h in originals.items())
# Mutating direct imported video invalidates even a proof of another frame.
with video.open("ab") as f:f.write(b"mutation")
cmd("sequence-proof",j,12,64,root/"invalid.ppm",ok=False);assert not (root/"invalid.ppm").exists()
report={"status":"PASS","baseline_unchanged":True,"originals_unchanged_before_fault_injection":True,"final_revision":8,"registered_kinds":["video","image","audio"],"duplicate_idempotent":True,"proof_rgb_means":{"green":green,"blue":blue,"red":red},"audio_exact_samples":48000,"audio_region":[8000,32000],"mixed_export":delivery,"undo_redo":True,"mutation_rejected":True}
(root/"ingestion-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report))
