"""Real editing proof on non-709 sources and explicit conform derivatives."""
import pathlib, subprocess, sys, json, hashlib
exe=pathlib.Path(sys.argv[1]).resolve(); root=pathlib.Path(sys.argv[2]).resolve()
root.mkdir(parents=True,exist_ok=True)
def run(*args):
    return subprocess.check_output([str(x) for x in args],stderr=subprocess.STDOUT,timeout=180)
def ff(*args):run("ffmpeg","-v","error","-y",*args)
def cmd(*args):return run(exe,*args)
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def journal(source,name):
    v1=root/(name+"-v1.json");v2=root/(name+"-v2.json");j=root/(name+"-journal")
    cmd("plan",v1,"-","cine","",source)
    d=json.loads(v1.read_text());d["profile"]="test";d["video_backend"]="native";d["normalize"]=False;d["clean_dialogue"]=False
    v1.write_text(json.dumps(d))
    cmd("migrate",v1,v2);cmd("edit-init",v2,j)
    proof=root/(name+".ppm");cmd("sequence-proof",j,5,96,proof)
    assert proof.read_bytes().startswith(b"P6"),proof
    return j, digest(proof)
# Known 601 at 25fps: direct original decoding, no conform or assumption.
source=root/"601.mp4"
ff("-f","lavfi","-i","testsrc2=size=64x48:rate=25","-t","2","-c:v","libx264","-pix_fmt","yuv420p","-color_primaries","smpte170m","-color_trc","smpte170m","-colorspace","smpte170m","-color_range","tv","-x264-params","colorprim=smpte170m:transfer=smpte170m:colormatrix=smpte170m:range=tv",source)
before=digest(source);j,proof=journal(source,"direct-601");assert digest(source)==before
rows=[{"case":"direct_601","source_sha256":before,"proof_sha256":proof}]
# Legacy MPEG4 with absent color tags, non-square pixels and 25fps; explicit user policy.
source=root/"legacy.mp4"
ff("-f","lavfi","-i","testsrc2=size=64x48:rate=25","-f","lavfi","-i","sine=frequency=440:sample_rate=44100","-t","2","-vf","setsar=4/3","-c:v","mpeg4","-c:a","aac",source)
before=digest(source); strict=root/"strict-refusal"
p=subprocess.run([str(exe),"media-conform",str(source),str(strict),"0","1","strict"],capture_output=True,timeout=180)
assert p.returncode!=0 and not strict.exists(),"ambiguous color must not be assumed silently"
out=root/"conformed";receipt=json.loads(cmd("media-conform",source,out,0,1,"assume709"))
assert receipt["source_sha256"]==before and digest(source)==before
assert receipt["frames"]==60 and receipt["samples_per_channel"]==96000 and receipt["assumed_709"]
assert digest(out/"media.mov")==receipt["media_sha256"]
assert receipt["width"]>64 and receipt["height"]==48
j,proof=journal(out/"media.mov","conformed")
rows.append({"case":"legacy_conform","receipt":receipt,"proof_sha256":proof})
(root/"editorial-proof.json").write_text(json.dumps(rows,indent=2))
print(json.dumps(rows))
