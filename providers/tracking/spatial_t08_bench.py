"""T08 pixel-based visual/ROSI cooperation: controlled image test and
real-video smoke with the actual verified shared raster and native ranking.
A box-derived anchor is not an R21 semantic mask.
"""
import argparse,hashlib,json,subprocess,tempfile
from pathlib import Path
import numpy as np
from track_t03_bench import load
from ort_detector import OrtDetector
from temporal_sandwich_t03 import schedule
def sha(a):return hashlib.sha256(a.tobytes()).hexdigest()
def run(exe,identity,planes,rows,proposals,root,tag):
    h,w=planes[0][1].shape[:2];path=root/(tag+'.rgb');q=root/(tag+'.json');out=root/(tag+'-out.json')
    meta=[]
    with path.open('wb') as f:
        for (m,a),p in zip(planes,proposals):
            assert a.shape==(h,w,3) and sha(a)==m['analysis_raster_sha256']
            f.write(a.tobytes());meta.append(dict(frame=m['frame'],pixel_sha256=sha(a),proposals=p))
    q.write_text(json.dumps(dict(tracking=dict(source_sha256=identity,frames=rows,directional=True,multidirectional=True),width=w,height=h,spatial=meta),allow_nan=False))
    subprocess.run([exe,'multi-track-spatial',str(q),str(path),str(out)],check=True,timeout=120)
    r=json.loads(out.read_text());assert r['source_sha256']==identity and not r['applied']
    for a,b,c in zip(r['measured'],r['visual'],r['corroborated']):
        assert a['frame']==b['frame']==c['frame']
        for row in (b,c):
            assert row['observations'][:len(a['observations'])]==a['observations']
            for o in row['observations'][len(a['observations']):]:
                assert o['detection_index'] is None and o['confidence'] is None
    if tag=='synthetic':
        with path.open('r+b') as f:
            v=f.read(1);f.seek(0);f.write(bytes([v[0]^1]))
        bad=root/'bad.json';p=subprocess.run([exe,'multi-track-spatial',str(q),str(path),str(bad)],capture_output=True,text=True,timeout=120)
        assert p.returncode!=0 and not bad.exists() and 'raster hash' in p.stderr
    return r
def synthetic(exe,root):
    rng=np.random.default_rng(9);w=h=96;patch=rng.integers(32,256,(48,48,3),np.uint8)
    planes=[];rows=[];ps=[]
    for i in range(5):
        a=np.zeros((h,w,3),np.uint8);x=18+i*2;y=20;a[y:y+48,x:x+48]=patch
        b=[x/w,y/h,48/w,48/h];planes.append((dict(frame=i,analysis_raster_sha256=sha(a)),a))
        rows.append(dict(frame=i,detections=[] if i==2 else [dict(bbox=b,class_id=0,confidence=.9)]));ps.append([b])
    r=run(exe,'a'*64,planes,rows,ps,root,'synthetic')
    assert r['audit']['visual_accepted']==1 and r['audit']['rosi_accepted']==1,r['audit']
    box=r['corroborated'][2]['observations'][0]['bbox']
    from small_regions import iou
    assert iou(box,ps[2][0])>=.95
    neg=run(exe,'a'*64,planes,rows,[[] for _ in ps],root,'no_spatial')
    assert neg['audit']['visual_accepted']==1 and neg['audit']['rosi_accepted']==0
    return dict(positive=r['audit'],negative=neg['audit'],iou=iou(box,ps[2][0]),tamper_rejected=True)
def main():
    p=argparse.ArgumentParser()
    for k in ('exe','source','model','sha','output'):p.add_argument('--'+k,required=True)
    a=p.parse_args();exe=str(Path(a.exe).resolve())
    with tempfile.TemporaryDirectory() as td:
        root=Path(td);syn=synthetic(exe,root)
        planes,identity,ms=load(exe,a.source,60);det=OrtDetector(a.model,a.sha,threads=2)
        rows,stats=schedule(planes,det,0,0)
        ps=[[q['bbox'] for q in m['ranked_regions'][:32]] for m,_ in planes]
        r=run(exe,identity,planes,rows,ps,root,'actual_video')
        z=dict(scope='synthetic image GT and actual unannotated video smoke; no real tracking accuracy claim',synthetic=syn,actual=dict(source_sha256=identity,input_ms=ms,detector_calls=stats['detector_calls'],proposal_count=sum(map(len,ps)),audit=r['audit']))
        Path(a.output).write_text(json.dumps(z,indent=2));print(json.dumps(z))
if __name__=='__main__':main()
