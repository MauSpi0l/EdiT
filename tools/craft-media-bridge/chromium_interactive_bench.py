"""Persistent interactive HDR scene: real Chromium, nonmonotonic seeks,
native PQ/HLG sources and CPU resident-sink oracle, not physical display.
"""
import hashlib,json,pathlib,struct,subprocess,sys
exe,root,browser=map(lambda p:pathlib.Path(p).resolve(),sys.argv[1:4])
def run(*args,ok=True):
    p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=180)
    if not ok:
        assert p.returncode!=0,args
        return p.stderr.decode(errors="replace")
    assert p.returncode==0,(args,p.stderr.decode(errors="replace"))
    return json.loads(p.stdout)
journal=root/"journal";stamp=run("edit-status",journal)
q=json.loads((root/"scene.json").read_text())
frames=[0,16,61,1,31,16,0]
q.update(revision=stamp["revision"],document_sha256=stamp["document_sha256"],frames=frames)
g=q["bands"][-1]["graphics"][0];g["keys"].append({"frame":89,"rect":g["keys"][0]["rect"],"opacity":0.15})
scene=root/"interactive-scene.json";scene.write_text(json.dumps(q))
out=root/"interactive-monitor";ref=root/"interactive-pq16-reference"
p=run("chromium-monitor-probe",journal,scene,browser,out)
r=run("chromium-hdr",journal,scene,browser,root/"hdr.json",ref)
assert p["exact_surface_parity"] and p["chromium"]["browser_starts"]==1
assert p["chromium"]["persistent_browser"] and not p["chromium"]["static_scene"]
assert p["chromium"]["peak_cached_rgba_bytes"]<=32*1024*1024
assert len(p["frames"])==len(r["frames"])==len(frames)
delta=0;seen={}
for a,b,f in zip(p["frames"],r["frames"],frames):
    assert a["frame"]==b["frame"]==f
    raw=(out/a["file"]).read_bytes();pq=(ref/b["pq_file"]).read_bytes()
    assert len(raw)==q["width"]*q["height"]*4 and len(pq)==q["width"]*q["height"]*6
    assert hashlib.sha256(raw).hexdigest()==a["sha256"]
    assert seen.setdefault(f,a["sha256"])==a["sha256"]
    for (word,),rgb in zip(struct.iter_unpack("<I",raw),struct.iter_unpack("<HHH",pq)):
        assert word>>30==3
        for i,v in enumerate(rgb):
            delta=max(delta,abs(((word>>(10*i))&1023)-round(v*1023/65535)))
assert delta<=1,delta
assert len(set(seen.values()))>1
q["revision"]=max(0,stamp["revision"]-1);scene.write_text(json.dumps(q))
assert "revision" in run("chromium-monitor-probe",journal,scene,browser,root/"interactive-stale",ok=False)
assert not (root/"interactive-stale").exists()
assert run("edit-status",journal)==stamp
report={"status":"PASS","persistent_cdp":True,"browser_starts":1,"exact_resident_sink_parity":True,"max_pq10_delta_vs_offline_pq16":delta,"repeated_seek_identity":True,"stale_scene_rejected":True,"probe":p,"physical_present":False}
(root/"chromium-interactive-report.json").write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)
