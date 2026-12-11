"""Color path diagnostic, deliberately separate from qualification.
Compare actual decoded YUV planes with a scalar Rec.709 oracle and each
candidate RGBA64 conversion. Optional real Studio source and composed proof.
Every failure is preserved, not treated as a passing quality gate."""
import sys,pathlib,subprocess,struct,json,hashlib,time,collections,platform
root=pathlib.Path(sys.argv[1]).resolve();root.mkdir(parents=True,exist_ok=True)
studio=pathlib.Path(sys.argv[2]).resolve() if len(sys.argv)>2 else None
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=90)
    if p.returncode:raise RuntimeError(p.stderr.decode(errors="replace")[-4000:])
    return p.stdout
def ff(args,data=None):return run(["ffmpeg","-v","error","-nostdin",*args],data)
def sha(b):return hashlib.sha256(b).hexdigest()
def scalar(y,u,v,depth,full):
    scale=1<<(depth-8);maxv=(1<<depth)-1
    l=y/maxv if full else (y-16*scale)/(219*scale)
    cb=(u-128*scale)/(maxv if full else 224*scale)
    cr=(v-128*scale)/(maxv if full else 224*scale)
    return tuple(round(max(0,min(1,z))*65535) for z in (l+1.5748*cr,l-.187324*cb-.468124*cr,l+1.8556*cb))+(65535,)
def summarize(raw,ref,w,h):
    assert len(raw)==w*h*8,(len(raw),w,h)
    px=list(struct.iter_unpack("<4H",raw));n=len(px)
    diffs=[abs(p[c]-ref[c]) for p in px for c in range(3)]
    sums=[sum(p[c] for p in px)/n for c in range(4)]
    return {"sha256":sha(raw),"mean_rgba16":sums,"max_rgb_error":max(diffs),"mae_rgb16":sum(diffs)/len(diffs),"alpha_min":min(p[3] for p in px),"alpha_max":max(p[3] for p in px),"distinct_pixels":len(set(px)),"common_pixels":[[list(p),n] for p,n in collections.Counter(px).most_common(4)],"row_head":[list(px[i*w]) for i in range(min(8,h))]}
def ppm(path):
    magic,geom,depth,pix=path.read_bytes().split(b"\n",3);w,h=map(int,geom.split());assert magic==b"P6" and depth==b"255" and len(pix)==w*h*3
    return {"size":[w,h],"sha256":sha(pix),"mean_rgb8":[sum(pix[c::3])/(w*h) for c in range(3)]}
def cli(*args):return run([studio,*args])
patches={"black":(16,128,128),"gray":(126,128,128),"white":(235,128,128),"red":(63,102,240),"green":(173,42,26),"blue":(32,240,118),"cyan":(188,154,16),"magenta":(78,214,230),"yellow":(219,16,138)}
cases=[]
for w,h in [(64,48),(160,90)]:
 for depth in (8,10):
  for full in (False,True):
   fmt="yuv420p" if depth==8 else "yuv420p10le"
   for name,(y,u,v) in patches.items():
    # In full range preserve equivalent normalized legal YUV values.
    if full:y=round((y-16)*255/219);u=round((u-128)*255/224+128);v=round((v-128)*255/224+128)
    y,u,v=(min((1<<depth)-1,max(0,x<<(depth-8))) for x in (y,u,v))
    raw=b"".join(struct.pack("<B" if depth==8 else "<H",z)*n for z,n in [(y,w*h),(u,w*h//4),(v,w*h//4)])
    ref=scalar(y,u,v,depth,full);range_= "pc" if full else "tv"
    # Feed raw identical planes rather than letting an encoder change the oracle.
    src=["-f","rawvideo","-pix_fmt",fmt,"-s",f"{w}x{h}","-r","30","-i","pipe:0"]
    setp=f"setparams=range={range_}:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
    scale=f"scale={w}:{h}:in_color_matrix=bt709:out_range=pc:flags=bilinear"
    options={"legacy":(scale+",format=rgba64le",[]),"explicit_range":(scale+f":in_range={range_},format=rgba64le",[]),"planar16":(scale+",format=gbrp16le,format=rgba64le",[]),"scalar_cpu":(scale+",format=rgba64le",["-cpuflags","0"]),"accurate_bitexact":(scale.replace("flags=bilinear","flags=bilinear+accurate_rnd+bitexact")+",format=rgba64le",[]),"zscale16":(f"zscale=w={w}:h={h}:matrixin=709:rangein={'full' if full else 'limited'}:range=full:matrix=gbr:filter=bilinear,format=gbrp16le,format=rgba64le",[])}
    results={}
    for label,(vf,flags) in options.items():
     try:
      t=time.perf_counter();out=ff([*flags,"-threads","1",*src,"-filter_threads","1","-vf",setp+","+vf,"-frames:v","1","-threads","1","-f","rawvideo","pipe:1"],raw)
      results[label]=summarize(out,ref,w,h);results[label]["ms"]=(time.perf_counter()-t)*1000
     except Exception as e:results[label]={"error":str(e)}
    cases.append({"size":[w,h],"depth":depth,"range":range_,"patch":name,"yuv": [y,u,v],"oracle_rgba16":ref,"routes":results})
# Actual compressed source + same FFmpeg filter + native untransformed raster + proof.
actual=[]
for name in ("red","green","blue","gray"):
    path=root/(name+".mp4")
    ff(["-y","-f","lavfi","-i",f"color={name}:s=64x48:r=30:d=1","-c:v","libx264","-threads","1","-bf","0","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-use_editlist","0",path])
    decoded=ff(["-i",path,"-frames:v","1","-pix_fmt","yuv420p","-f","rawvideo","pipe:1"]);n=64*48
    ref=scalar(decoded[n//2],decoded[n+n//8],decoded[n+n//4+n//8],8,False)
    old=ff(["-threads","1","-copyts","-noautorotate","-i",path,"-map","0:v:0","-an","-sn","-dn","-filter_threads","1","-vf","showinfo,scale=64:48:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=rgba64le","-fps_mode","passthrough","-frames:v","1","-threads","1","-f","rawvideo","pipe:1"])
    record={"patch":name,"source_sha256":sha(path.read_bytes()),"decoded_yuv_sha256":sha(decoded),"oracle_rgba16":ref,"external_rgba64":summarize(old,ref,64,48)}
    if studio:
     try:
      v1=root/(name+"-v1.json");v2=root/(name+"-v2.json");j=root/(name+"-journal")
      cli("plan",v1,"-","cine","",path);p=json.loads(v1.read_text());p["profile"]="test";p["assume_sdr"]=True;p["shots"][0]["frames"]=30;v1.write_text(json.dumps(p))
      cli("migrate",v1,v2);cli("edit-init",v2,j)
      raster=root/(name+"-source.ppm");proof=root/(name+"-proof.ppm")
      cli("mask-source-proof",j,"v:"+p["shots"][0]["id"],0,raster);cli("sequence-proof",j,0,64,proof)
      record["native_source"]=ppm(raster);record["composed_proof"]=ppm(proof)
      record["native_source_equals_external_rgb8"]=raster.read_bytes().split(b"\n",3)[3]==bytes(v for px in struct.iter_unpack("<4H",old) for v in [px[0]>>8,px[1]>>8,px[2]>>8])
     except Exception as e:record["studio_error"]=str(e)
    fixed=ff(["-threads","1","-i",path,"-filter_threads","1","-vf","scale=64:48:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=gbrp16le,format=rgba64le","-frames:v","1","-threads","1","-f","rawvideo","pipe:1"]);record["planar_rgba64"]=summarize(fixed,ref,64,48)
    if studio and "native_source" in record:record["native_source_equals_planar_rgb8"]=raster.read_bytes().split(b"\n",3)[3]==bytes(v for px in struct.iter_unpack("<4H",fixed) for v in [px[0]>>8,px[1]>>8,px[2]>>8])
    actual.append(record)
summary={}
for label in options:
    valid=[c["routes"][label] for c in cases if "error" not in c["routes"][label]]
    summary[label]={"valid":len(valid),"cases":len(cases),"worst_rgb16":max((v["max_rgb_error"] for v in valid),default=None),"max_mae_rgb16":max((v["mae_rgb16"] for v in valid),default=None),"alpha_opaque":all(v["alpha_min"]==65535 for v in valid)}
result={"scope":"diagnostic only, uniform known planes; no quality certification or throughput comparison","platform":platform.platform(),"ffmpeg":run(["ffmpeg","-version"]).decode().splitlines()[0],"summary":summary,"actual":actual,"cases":cases}
(root/"color-path-audit.json").write_text(json.dumps(result,indent=2));print(json.dumps({k:v for k,v in result.items() if k!="cases"}),flush=True)
# Production gate: old path is kept only as diagnostic, not used for qualification.
assert summary["planar16"]["valid"]==len(cases) and summary["planar16"]["worst_rgb16"]<=257 and summary["planar16"]["alpha_opaque"],summary
assert all(x["planar_rgba64"]["max_rgb_error"]<=257 and x["planar_rgba64"]["alpha_min"]==65535 for x in actual),actual
if studio:assert all(x.get("native_source_equals_planar_rgb8") is True and "composed_proof" in x for x in actual),actual
