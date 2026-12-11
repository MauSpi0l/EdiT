"""Show fixed reference patches on the actual resident D3D11 HDR route.
Operator reads a calibrated external colorimeter; never auto-fills readings.
Use a separate presenter process/directory from the sustained playback run.
"""
import csv,math,os,pathlib,struct,subprocess,sys
from physical_evidence_r11 import patch_targets,require

def rgb_input(n,x,y):
    # BT.2020 RGB from D65 XYZ (absolute nits); undo the default shoulder
    # so the displayed gray 800-nit target is not mapped down to 640 nits.
    X=n*x/y;Z=n*(1-x-y)/y
    rgb=(1.716651188*X-.355670784*n-.253366281*Z,
         -.666684352*X+1.616481237*n+.015768546*Z,
         .017639857*X-.042770613*n+.942103121*Z)
    scale=1.
    if n>400:scale=(400+600*(n-400)/(1000-n))/n
    require(min(rgb)>=-1e-4 and max(rgb)<=1000,"patch outside target gamut")
    return tuple(max(0,c)*scale/10000 for c in rgb)+(1.,)

def main():
    if len(sys.argv)!=3:raise SystemExit("usage: hdr_meter_patches.py EDIT-HDR-PRESENTER.EXE NEW_COLOR.csv")
    exe,out=map(pathlib.Path,sys.argv[1:]);require(not out.exists(),"new meter report required")
    # Keep calibration separate from sustained playback QPC logs.
    env=os.environ.copy();env.pop("EDIT_HDR_TRACE_DIR",None)
    p=subprocess.Popen([str(exe.resolve()),"320","180"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env)
    def send(tag,frame,data=b""):
        p.stdin.write(struct.pack("<4sIQ",tag, len(data),frame)+data)
    def ack(tag,frame=None):
        want=tag if frame is None else tag+struct.pack("<Q",frame)
        require(p.stdout.read(len(want))==want,"native presenter handshake failed")
    rows=[]
    try:
        ack(b"OKAY")
        for i,(name,(n,x,y)) in enumerate(patch_targets().items()):
            send(b"GBEG",i,struct.pack("<Iff",0,400.,1000.))
            send(b"TILE",i,struct.pack("<IIII",0,0,320,180))
            send(b"SOLI",i,struct.pack("<ffff",*rgb_input(n,x,y)))
            send(b"TEND",i);send(b"GEND",i);p.stdin.flush();ack(b"RDY8",i)
            send(b"SHOW",i,struct.pack("<I",0));p.stdin.flush();ack(b"DONE",i)
            print(f"Patch {name}: target {n} nits, x={x}, y={y}. Measure the center of the native HDR window after settling.")
            v=[float(k) for k in input("Meter reading: nits,x,y (comma separated): ").split(",")]
            require(len(v)==3 and all(math.isfinite(k) for k in v),"invalid meter reading")
            rows.append([name,n,x,y,*v])
        with out.open("x",newline="") as f:
            writer=csv.writer(f);writer.writerow(["patch","target_nits","target_x","target_y","measured_nits","measured_x","measured_y"]);writer.writerows(rows)
    finally:
        p.terminate();p.wait(timeout=10)
if __name__=="__main__":main()
