"""Independent optical measurement assistant. No ICC/OS changes, no simulated
readings, no EBU grade claim. Uses the existing native PQ10 presenter.
Window area is relative to the rendered frame, NOT physical display area.
"""
import argparse,csv,hashlib,json,math,pathlib,struct,subprocess,sys
M=((.6369580483012914,.1446169035862083,.1688809751641721),(.2627002120112671,.6779980715188708,.0593017164698620),(0.,.0280726930490874,1.060985057710791))
INV=((1.716651187971268,-.355670783776392,-.253366281373660),(-.666684351832489,1.616481236634939,.015768545813911),(.017639857445311,-.042770613257809,.942103121235474))
def mul(m,v):return [sum(a*b for a,b in zip(row,v)) for row in m]
def pq(n):
    if not 0<=n<=10000:raise ValueError("luminance outside PQ range")
    p=(n/10000)**(2610/16384)
    return round(1023*((3424/4096+2413/128*p)/(1+2392/128*p))**(2523/32))
def decode(c):
    p=(c/1023)**(32/2523)
    return 10000*(max(p-3424/4096,0)/(2413/128-2392/128*p))**(16384/2610)
def patch(name,Y,x,y,area):
    xyz=[Y*x/y,Y,Y*(1-x-y)/y] if Y else [0.,0.,0.]
    rgb=mul(INV,xyz)
    if min(rgb)<-1e-6 or max(rgb)>10000:raise ValueError("patch outside Rec.2020")
    codes=[pq(max(0,v)) for v in rgb];actual=mul(M,[decode(c) for c in codes]);s=sum(actual)
    return {"id":name,"area":area,"target_nits":Y,"target_xy":[x,y],"pq10":codes,"quantized_nits":actual[1],"quantized_xy":[actual[0]/s,actual[1]/s] if s else None}
def plan(max_nits,area):
    if max_nits not in (100,203,400,600,800,1000):raise ValueError("choose supported peak")
    if area not in (10,25,100):raise ValueError("choose area 10/25/100")
    levels=sorted({v for v in (0,1,10,50,100,203,400,600,800,1000,max_nits) if v<=max_nits})
    patches=[patch(f"gray_{n}",n,.3127,.329,area) for n in levels]
    patches += [patch("red",100,.670,.320,area),patch("green",100,.265,.690,area),patch("blue",30,.150,.060,area)]
    return patches
def word(rgb):return struct.pack("<I",rgb[0]|rgb[1]<<10|rgb[2]<<20|3<<30)
def pixels(p,w,h):
    scale=math.sqrt(p["area"]/100);pw=max(1,round(w*scale));ph=max(1,round(h*scale))
    left=(w-pw)//2;top=(h-ph)//2;black=word([0,0,0]);bar=black*left+word(p["pq10"])*pw+black*(w-left-pw)
    return black*w*top+bar*ph+black*w*(h-top-ph)
def identity(patches,w,h):
    return hashlib.sha256(json.dumps({"patches":patches,"geometry":[w,h]},sort_keys=True,separators=(",",":")).encode()).hexdigest()
def show(presenter,patches,w,h,folder,instrument,monitor,driver):
    if sys.platform!="win32":raise ValueError("physical Windows HDR output required")
    folder.mkdir(parents=True,exist_ok=False)
    sha=identity(patches,w,h)
    meta={"plan_sha256":sha,"geometry":[w,h],"instrument":instrument,"monitor":monitor,"driver":driver,
          "presenter_sha256":hashlib.sha256(presenter.read_bytes()).hexdigest(),"scope":"windowed PQ10; manual independent meter readings, not automatic calibration"}
    (folder/"plan.json").write_text(json.dumps({"meta":meta,"patches":patches},indent=2))
    with (folder/"presenter.log").open("wb") as log, (folder/"measurements.csv").open("x",newline="") as f:
        writer=csv.DictWriter(f,fieldnames=["id","measured_nits","x","y","payload_sha256"]);writer.writeheader()
        with subprocess.Popen([str(presenter.resolve()),str(w),str(h)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log) as proc:
            try:
                if proc.stdout.read(4)!=b"OKAY":raise RuntimeError("HDR presenter not admitted")
                for i,p in enumerate(patches):
                    input(f"Enter para mostrar {p['id']} ({p['target_nits']} nits Y, ventana {p['area']}% del cuadro). Ctrl+C para cancelar: ")
                    payload=pixels(p,w,h);proc.stdin.write(struct.pack("<4sIQ",b"PQ10",len(payload),i));proc.stdin.write(payload);proc.stdin.flush()
                    if proc.stdout.read(12)!=struct.pack("<4sQ",b"DONE",i):raise RuntimeError("presentación no confirmada")
                    raw=input("Estabiliza el patrón, mide con colorímetro. Escribe Y x y (separados por espacios), o omite con Enter: ").strip()
                    if raw:
                        n,x,y=map(float,raw.split());validate_reading(n,x,y)
                        writer.writerow({"id":p["id"],"measured_nits":n,"x":x,"y":y,"payload_sha256":hashlib.sha256(payload).hexdigest()});f.flush()
            finally:
                proc.stdin.close()
                try:proc.wait(timeout=5)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
def validate_reading(n,x,y):
    if not all(map(math.isfinite,(n,x,y))) or n<0 or n>10000 or x<0 or y<0 or x+y>1:raise ValueError("invalid colorimeter reading")
def uv(x,y):
    d=-2*x+12*y+3
    if d<=0:raise ValueError("invalid xy")
    return 4*x/d,9*y/d
def evaluate(folder):
    data=json.loads((folder/"plan.json").read_text());meta=data["meta"];patches=data["patches"];w,h=meta["geometry"]
    if identity(patches,w,h)!=meta["plan_sha256"]:raise ValueError("plan identity mismatch")
    rows={}
    with (folder/"measurements.csv").open(newline="") as f:
        for row in csv.DictReader(f):
            if row["id"] in rows:raise ValueError("duplicate measurement")
            rows[row["id"]]=row
    if not rows.keys()<= {p["id"] for p in patches}:raise ValueError("unknown patch")
    out=[]
    for p in patches:
        row=rows.get(p["id"])
        if not row:continue
        if hashlib.sha256(pixels(p,w,h)).hexdigest()!=row["payload_sha256"]:raise ValueError("patch payload mismatch")
        n,x,y=map(float,(row["measured_nits"],row["x"],row["y"]));validate_reading(n,x,y)
        q=p["quantized_nits"];target=p["quantized_xy"]
        out.append({"id":p["id"],"measured_nits":n,"reference_nits":q,"error_nits":n-q,
                    "relative_error":(n-q)/q if q>0 else None,"delta_uv":math.dist(uv(x,y),uv(*target)) if target and n>0 else None})
    return {"status":"MEASUREMENTS_REPORTED_NOT_CERTIFIED","complete":len(out)==len(patches),"patches":out,"meta":meta,
            "scope":"Independent manual measurements; no instrument authentication, full-screen qualification, ICC application, or EBU grade."}
def self_test():
    assert pq(0)==0 and pq(10000)==1023
    assert abs(decode(pq(100))-100)<2
    p=patch("gray",100,.3127,.329,25);assert p["pq10"][0]==p["pq10"][1]==p["pq10"][2]
    raw=pixels(p,8,8);assert len(raw)==256
    words=list(struct.iter_unpack("<I",raw));assert all(x[0]>>30==3 for x in words);assert sum(x[0]!=3<<30 for x in words)==16
    assert len({p["id"] for p in plan(400,10)})==len(plan(400,10))
    print("PASS digital pattern math, no physical evidence")
if __name__=="__main__":
    ap=argparse.ArgumentParser(description=__doc__);ap.add_argument("--self-test",action="store_true");ap.add_argument("--presenter",type=pathlib.Path);ap.add_argument("--folder",type=pathlib.Path);ap.add_argument("--evaluate",action="store_true");ap.add_argument("--max-nits",type=int,default=400);ap.add_argument("--area",type=int,default=10);ap.add_argument("--width",type=int,default=1920);ap.add_argument("--height",type=int,default=1080);ap.add_argument("--instrument");ap.add_argument("--monitor");ap.add_argument("--driver")
    args=ap.parse_args()
    if args.self_test:self_test()
    elif args.evaluate:
        if not args.folder:ap.error("--folder required")
        print(json.dumps(evaluate(args.folder),indent=2))
    elif args.presenter:
        if not all((args.folder,args.instrument,args.monitor,args.driver)):ap.error("folder and measurement provenance required")
        if not (2<=args.width<=3840 and 2<=args.height<=2160):ap.error("invalid geometry")
        show(args.presenter,plan(args.max_nits,args.area),args.width,args.height,args.folder,args.instrument,args.monitor,args.driver)
    else:print(json.dumps(plan(args.max_nits,args.area),indent=2))
