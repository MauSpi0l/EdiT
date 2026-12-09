"""R17 paired benchmark: identical native evidence and pixels; compare
old second decode vs verified shared bundle, and exact Nano rank parity."""
import collections,hashlib,json,subprocess,sys,time,tempfile
from pathlib import Path
import numpy as np
from shared_composition_r17 import load_shared,verify_bundle
from selective_r17 import select
from intent_resolution import cascade
from regions import primary
from small_regions import iou
from yolox_provider import Detector

def call(exe,args):
    return json.loads(subprocess.run([exe,*args],capture_output=True,text=True,check=True,timeout=180).stdout)
def evidence(r):
    return {k:v for k,v in r.items() if k not in ('timings_ms','shared_offset','shared_length')}
def legacy(exe,source,frames):
    t=time.perf_counter();r=call(exe,['aesthetic-composition-batch',str(source),'sandwich-rank',*map(str,frames)])
    w,h=r['frames'][0]['grid'];rw,rh=2*w,2*h
    filt='fps=30,select='+'+'.join(f'eq(n\\,{i})' for i in frames)+f',scale={rw}:{rh}:flags=area,format=rgb24'
    raw=subprocess.run(['ffmpeg','-v','error','-noautorotate','-i',str(source),'-map','0:v:0','-an','-sn','-dn','-vf',filt,'-fps_mode','passthrough','-frames:v',str(len(frames)),'-threads','1','-f','rawvideo','pipe:1'],check=True,capture_output=True,timeout=60).stdout
    high=np.frombuffer(raw,np.uint8).reshape(len(frames),rh,rw,3)
    low=[((v.reshape(h,2,w,2,3).sum(axis=(1,3),dtype=np.uint16)+2)//4).astype(np.uint8) for v in high]
    with source.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest()!=r['source_sha256']:raise ValueError('source changed')
    for x,p in zip(r['frames'],low):
        if hashlib.sha256(p.tobytes()).hexdigest()!=x['analysis_raster_sha256']:raise ValueError('legacy raster')
    return r,low,(time.perf_counter()-t)*1000

def cache_probe(exe):
    with tempfile.TemporaryDirectory() as t:
        p=Path(t)/'constant.mp4'
        subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i','color=red:size=160x90:rate=30:duration=1','-pix_fmt','yuv420p','-c:v','libx264','-threads','1',str(p)],check=True,timeout=60)
        r,planes,_=load_shared(exe,p,list(range(10)))
        assert r['shared_raster']['unique_planes']==1 and r['analysis_cache_hits']==9
        assert all(np.array_equal(planes[0][1],q[1]) for q in planes)
        # Reject one-bit corruption and inconsistent range metadata.
        raw=planes[0][1].tobytes();bad=bytes([raw[0]^1])+raw[1:]
        for data in (bad,raw[:-1]):
            try:verify_bundle(r,data,list(range(10)))
            except ValueError:pass
            else:raise AssertionError('corrupt bundle accepted')
        import copy
        forged=copy.deepcopy(r);forged['frames'][1]['reused_from_frame']=9
        try:verify_bundle(forged,raw,list(range(10)))
        except ValueError:pass
        else:raise AssertionError('bad provenance accepted')
        existing=Path(t)/'existing.rgb';existing.write_bytes(b'keep')
        x=subprocess.run([exe,'aesthetic-composition-shared',str(p),str(existing),'0'],capture_output=True,timeout=60)
        assert x.returncode!=0 and existing.read_bytes()==b'keep'
        return dict(frames=10,unique_planes=1,reused=9,invalid_rejected=4,bytes=r['shared_raster']['bytes'])

class Replay:
    """Same detector outputs for exact ranking comparison, actual detector
    called by R17 only; no duplicate inference counted as a speedup."""
    def __init__(self,det):self.det=det;self.last=None
    def detect(self,rgb,digest):
        self.last=self.det.detect(rgb,digest)
        return self.last
class Cached:
    def __init__(self,result):self.result=result
    def detect(self,rgb,digest):
        if self.result is None:raise AssertionError('unexpected baseline inference')
        if digest!=self.result['pixel_sha256']:raise ValueError('replay identity')
        return self.result

def run(exe,manifest,nano):
    groups=collections.defaultdict(list)
    for c in json.loads(manifest.read_text())['cases']:groups[c['source']].append(c)
    rows=[];batches=[]
    for index,(name,cases) in enumerate(groups.items()):
        cases=sorted(cases,key=lambda c:c['frame']);frames=[c['frame'] for c in cases]
        source=(manifest.parent/name).resolve()
        if not source.is_relative_to(manifest.parent.resolve()):raise ValueError('source path')
        # Alternate execution order to mitigate systematic warm-cache bias.
        if index%2==0:
            old,old_planes,old_ms=legacy(exe,source,frames);new,planes,new_ms=load_shared(exe,source,frames)
        else:
            new,planes,new_ms=load_shared(exe,source,frames);old,old_planes,old_ms=legacy(exe,source,frames)
        if new['source_sha256']!=cases[0]['sha256'] or old['source_sha256']!=new['source_sha256']:raise ValueError('source identity')
        batches.append(dict(source=name,frames=len(frames),old_ms=old_ms,shared_ms=new_ms,bytes=new['shared_raster']['bytes']))
        for c,(r,p),o,op in zip(cases,planes,old['frames'],old_planes):
            if evidence(r)!=evidence(o) or not np.array_equal(p,op):raise AssertionError('transport parity')
            classical=primary(p)['proposals'];det=Replay(nano)
            t=time.perf_counter();q=select(p,r['ranked_regions'],classical,det);ms=(time.perf_counter()-t)*1000
            reference=cascade(p,r['ranked_regions'],classical,Cached(det.last),allow_recovery=False)
            if {k:v for k,v in q['selection'].items() if k!='search'}!={k:v for k,v in reference.items() if k not in ('calls','pixel_sha256','grid')} or q['calls']!=reference['calls']:raise AssertionError('R15 Nano parity')
            t=time.perf_counter();recovery=select(p,r['ranked_regions'],classical,Cached(det.last),recovery=True);rec_ms=(time.perf_counter()-t)*1000
            if recovery['selection']!=q['selection']:raise AssertionError('recovery changed protected ranking')
            truth=c['regions'][0];rank=q['selection']['regions'];extra=recovery['recovery_candidates']
            rows.append(dict(id=c['id'],pixel_sha256=r['analysis_raster_sha256'],top1=bool(rank and iou(rank[0]['bbox'],truth)>=.5),top8=bool(any(iou(v['bbox'],truth)>=.5 for v in rank)),top12=bool(any(iou(v['bbox'],truth)>=.5 for v in rank+extra)),nano_calls=len(q['calls']),mser_calls=int('mser_global' in recovery['calls']),extra=len(extra),select_ms=ms,recovery_replay_ms=rec_ms,rank_audit=q['rank_audit']))
    total=lambda k:sum(r[k] for r in rows)
    old=sum(b['old_ms'] for b in batches);new=sum(b['shared_ms'] for b in batches)
    return dict(scope='100 dependent variants; exact R15 Nano parity on same decoded raster; separate recovery shelf; alternating transport order',cases=len(rows),top1=total('top1'),top8=total('top8'),top12=total('top12'),nano_calls=total('nano_calls'),mser_calls=total('mser_calls'),extra=total('extra'),old_input_ms=old,shared_input_ms=new,input_speedup=old/new,median_select_ms=float(np.median([r['select_ms'] for r in rows])),cache=cache_probe(exe),batches=batches,rows=rows)
if __name__=='__main__':
    exe,manifest,nano,digest,out=sys.argv[1:6]
    r=run(str(Path(exe).resolve()),Path(manifest).resolve(),Detector(nano,digest,'nano'))
    Path(out).write_text(json.dumps(r,indent=2,allow_nan=False,default=lambda v:v.item() if isinstance(v,np.generic) else (_ for _ in ()).throw(TypeError(type(v).__name__))))
    print(json.dumps({k:v for k,v in r.items() if k not in ('rows','batches')}))
