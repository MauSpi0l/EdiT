"""Local annotated-media benchmark. No downloads, no model APIs, no training.
Manifest: {"cases":[{"id":"...", "source":"relative.mp4", "sha256":"...",
"frame":0, "regions":[[x,y,w,h]], "split":"test"}]}.
Regions are manually annotated contrast targets, not semantic class labels.
"""
import argparse
import hashlib
import json
import math
import statistics
import subprocess
import time
from pathlib import Path

def box(b):
    if len(b)!=4 or not all(isinstance(x,(int,float)) and math.isfinite(x) for x in b):
        raise ValueError("Invalid box")
    x,y,w,h=b
    if min(x,y)<0 or min(w,h)<=0 or x+w>1.00001 or y+h>1.00001:
        raise ValueError("Box outside normalized image")
    return b

def iou(a,b):
    x=max(0,min(a[0]+a[2],b[0]+b[2])-max(a[0],b[0]))
    y=max(0,min(a[1]+a[3],b[1]+b[3])-max(a[1],b[1]))
    i=x*y
    return i/(a[2]*a[3]+b[2]*b[3]-i)

def match(truth,pred,threshold):
    # Exact maximum-cardinality bipartite matching; at most 24 predictions.
    edges=[[j for j,p in enumerate(pred) if iou(t,p)>=threshold] for t in truth]
    owners={}
    def augment(i,seen):
        for j in edges[i]:
            if j in seen: continue
            seen.add(j)
            if j not in owners or augment(owners[j],seen):
                owners[j]=i
                return True
        return False
    return sum(augment(i,set()) for i in range(len(truth)))

def dedup(boxes):
    out=[]
    for b in boxes:
        if all(iou(b,p)<0.70 for p in out):
            out.append(b)
    return out

def run(exe,manifest,selective=False,experimental=False,sandwich=False):
    root=manifest.resolve().parent
    cases=json.loads(manifest.read_text(encoding="utf-8"))["cases"]
    if not 1<=len(cases)<=1000: raise ValueError("Case count budget")
    ids=set();rows=[]
    for c in cases:
        if c["id"] in ids or c["split"]!="test": raise ValueError("Duplicate ID or non-test case")
        ids.add(c["id"])
        source=(root/c["source"]).resolve()
        if not source.is_relative_to(root) or not source.is_file(): raise ValueError("Source outside corpus")
        with source.open("rb") as f:
            digest=hashlib.file_digest(f,"sha256").hexdigest()
        if digest!=c["sha256"]: raise ValueError("Corpus hash mismatch")
        truth=[box(b) for b in c["regions"]]
        if len(truth)>32: raise ValueError("Annotation budget")
        start=time.perf_counter()
        try:
            raw=subprocess.run([str(exe),"aesthetic-composition",str(source),str(c["frame"])]+(["--sandwich"] if sandwich else ["--experimental-r12"] if experimental else ["--selective"] if selective else []),check=True,capture_output=True,text=True,timeout=120).stdout
            report=json.loads(raw)
            if report["source_sha256"]!=digest or report["frame"]!=c["frame"]: raise ValueError("Report identity mismatch")
            base=[box(r["bbox"]) for r in report["analysis"]["regions"]]
            multi=dedup(base+[box(r["bbox"]) for scale in report["scales"] for r in scale["regions"]])
            counts={}
            ranked=[box(r["bbox"]) for r in report["ranked_regions"]]
            for name,p in [("global",base),("multiscale",multi),("ranked_top1",ranked[:1]),("ranked_top8",ranked)]:
                tp=match(truth,p,0.5)
                counts[name]={"tp":tp,"fp":len(p)-tp,"fn":len(truth)-tp,"mean_best_iou":statistics.mean(max((iou(t,q) for q in p),default=0) for t in truth) if truth else None}
            rows.append({"id":c["id"],"sha256":digest,"frame":c["frame"],"ms":(time.perf_counter()-start)*1000,"counts":counts,"stages_ms":report.get("timings_ms",{}),"tiles":report.get("refined_tiles",0),"truth":truth,"ranked":report["ranked_regions"],"analysis_raster_sha256":report["analysis_raster_sha256"],"grid":report["grid"]})
        except (subprocess.SubprocessError,ValueError,KeyError) as e:
            rows.append({"id":c["id"],"truth_count":len(truth),"error":str(e)[:500],"stderr":str(getattr(e,"stderr","") or "")[:1000]})
    valid=[r for r in rows if "counts" in r]
    metrics={}
    for name in ("global","multiscale","ranked_top1","ranked_top8"):
        counts=[r["counts"][name] for r in valid]
        tp,fp,fn=(sum(c[k] for c in counts) for k in ("tp","fp","fn"))
        fn+=sum(r["truth_count"] for r in rows if "error" in r)
        vals=[c["mean_best_iou"] for c in counts if c["mean_best_iou"] is not None]
        metrics[name]={"tp":tp,"fp":fp,"fn":fn,"precision":tp/(tp+fp) if tp+fp else None,"recall":tp/(tp+fn) if tp+fn else None,"mean_best_iou_per_positive_frame":statistics.mean(vals) if vals else None}
    times=sorted(r["ms"] for r in valid)
    stages={k:statistics.median(r["stages_ms"][k] for r in valid) for k in ("input_verify_decode","rank","atlas") if valid and all(k in r["stages_ms"] for r in valid)}
    return {"rank_mode":"sandwich_r13" if sandwich else "experimental_r12" if experimental else "selective" if selective else "full","median_stage_ms":stages,"failed_cases_count_as_false_negatives":True,"scope":"annotated contrast boxes, IoU >= 0.5; end-to-end wall time includes process/FFmpeg; no semantic segmentation claim","cases":len(rows),"valid":len(valid),"failures":len(rows)-len(valid),"metrics":metrics,"median_ms":statistics.median(times) if times else None,"p95_ms":times[math.ceil(.95*len(times))-1] if times else None,"rows":rows}

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("executable",type=Path);p.add_argument("manifest",type=Path);p.add_argument("output",type=Path)
    p.add_argument("--selective",action="store_true");p.add_argument("--experimental-r12",action="store_true");p.add_argument("--sandwich",action="store_true");a=p.parse_args();result=run(a.executable.resolve(),a.manifest,a.selective,a.experimental_r12,a.sandwich)
    with a.output.open("x",encoding="utf-8") as f:json.dump(result,f,indent=2,allow_nan=False)
    print(json.dumps({k:v for k,v in result.items() if k!="rows"},indent=2))
    raise SystemExit(1 if result["failures"] else 0)
