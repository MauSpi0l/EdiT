"""Actual native monitor packet vs the preexisting PQ16 proof at random seeks.
Runs without a physical HDR monitor; does not claim DXGI display certification.
"""
import hashlib,json,pathlib,struct,subprocess,sys
exe,root,browser=map(lambda p:pathlib.Path(p).resolve(),sys.argv[1:4])
def run(*args):
    p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=180)
    assert p.returncode==0,(args,p.stderr.decode(errors="replace"))
    return json.loads(p.stdout)
journal=root/"journal"
stamp=run("edit-status",journal)
frames=[0,16,61,1,31,16,0]
q=json.loads((root/"scene.json").read_text())
q.update(revision=stamp["revision"],document_sha256=stamp["document_sha256"],frames=frames,bands=[{"after_video_track":None,"graphics":[]}])
scene=root/"monitor-transparent-scene.json";scene.write_text(json.dumps(q))
probe=root/"native-monitor-packets";ref=root/"native-monitor-reference"
p=run("sequence-hdr-monitor-probe",journal,probe,*frames)
r=run("chromium-hdr",journal,scene,browser,root/"hdr.json",ref)
assert p["width"]==r["width"] and p["height"]==r["height"]
assert len(p["frames"])==len(r["frames"])==len(frames)
max_code_delta=0;identity={}
for a,b,f in zip(p["frames"],r["frames"],frames):
    assert a["frame"]==b["frame"]==f
    raw=(probe/a["file"]).read_bytes();pq=(ref/b["pq_file"]).read_bytes()
    assert len(raw)==p["width"]*p["height"]*4 and len(pq)==p["width"]*p["height"]*6
    assert hashlib.sha256(raw).hexdigest()==a["sha256"]
    assert identity.setdefault(f,a["sha256"])==a["sha256"]
    for (word,),rgb in zip(struct.iter_unpack("<I",raw),struct.iter_unpack("<HHH",pq)):
        assert word>>30==3
        for i,v in enumerate(rgb):
            want=round(v*1023/65535)
            max_code_delta=max(max_code_delta,abs(((word>>(10*i))&1023)-want))
assert max_code_delta<=1,max_code_delta
assert run("edit-status",journal)==stamp
result={"status":"PASS","frames":frames,"max_10bit_code_delta_vs_pq16":max_code_delta,"repeat_seek_identity":True,"packed_bytes_per_pixel":4,"probe":p,"reference_scope":"transparent Chromium band + native PQ16 proof","physical_present":False}
(root/"native-hdr-monitor-report.json").write_text(json.dumps(result,indent=2))
print(json.dumps(result),flush=True)
