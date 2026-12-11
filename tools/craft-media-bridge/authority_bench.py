"""Check real native proof carries source color authority and vector CLI."""
import json, pathlib, subprocess, sys
exe=pathlib.Path(sys.argv[1]).resolve();root=pathlib.Path(sys.argv[2]).resolve();root.mkdir(parents=True,exist_ok=True)
def run(*args):
 p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=90)
 assert p.returncode==0,p.stderr.decode(errors="replace")
 return p.stdout
q=root/"vector.json"
q.write_text(json.dumps({"signal":{"matrix":"bt709","range":"limited","layout":"yuv444","bits":10,"alpha":"opaque","intent":"legacy709_scene","chroma":None,"peak_nits":None,"route":"native_high_depth"},"codes":[940,512,512],"alpha":1.0}))
v=json.loads(run("color-vector",q));assert all(abs(x-1)<1e-6 for x in v["rgb"]) and v["units"]=="relative_linear" and v["gamut"]=="Bt709"
src=root/"source.mp4";subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","color=green:s=64x48:r=30:d=1","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-use_editlist","0",str(src)],check=True,timeout=60)
v1=root/"v1.json";v2=root/"v2.json";j=root/"journal";run("plan",v1,"-","cine","",src);p=json.loads(v1.read_text());p["profile"]="test";p["assume_sdr"]=True;p["shots"][0]["frames"]=30;v1.write_text(json.dumps(p));run("migrate",v1,v2);run("edit-init",v2,j)
r=json.loads(run("sequence-proof",j,0,64,root/"proof.ppm"));a=r["proof"]["color_authority"];assert len(a)==1 and a[0]["raster"]=="legacy709_scene" and a[0]["original_tags"]["matrix"]=="bt709" and a[0]["source_sha256"]==p["shots"][0]["sha256"]
pixels=(root/"proof.ppm").read_bytes().split(b"\n",3)[3];means=[sum(pixels[i::3])/len(pixels[i::3]) for i in range(3)];assert means[1]>means[0]+40 and means[1]>means[2]+40,means
report={"status":"PASS","vector":v,"actual_proof_authority":a,"mean_rgb":means};(root/"authority-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report))
