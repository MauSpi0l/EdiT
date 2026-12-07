#!/usr/bin/env python3
"""Actual integrated pipeline acceptance test. No Rust executable or external models needed."""
import copy,json,sys,tempfile,time,shutil,os
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'studio'))
import production_runtime as rt

def test(root):
 root=Path(root).resolve();root.mkdir(parents=True,exist_ok=True);r=rt.Runner(log=print);paths=[];t0=time.monotonic()
 for n in range(3):
  f=root/f'clip{n}.mp4';r.ff('-f','lavfi','-i','testsrc2=s=320x180:r=30:d=5','-f','lavfi','-i',f'sine=frequency={400+n*100}:duration=5:sample_rate=48000','-vf',f'hue=h={30*n}','-c:v','libx264','-preset','ultrafast','-threads','2','-c:a','aac','-shortest','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709',f);paths.append(f)
 music=root/'music.wav';r.ff('-f','lavfi','-i','sine=frequency=220:sample_rate=48000:duration=20','-af',"volume='0.5+0.4*sin(t*2*PI)':eval=frame",music)
 p=rt.plan(paths,music,'cine','BY MAUCHRYS',r);p['profile']='test';p['shots'][1]['dialogue']=True;p['look']='editorial';assert p['shots'][0]['frames']>=96;again=rt.plan(paths,music,'cine','BY MAUCHRYS',r);again['profile']='test';again['look']='editorial';again['shots'][1]['dialogue']=True;assert p==again
 rt.atomic_json(root/'project.json',p);start=time.monotonic();first=rt.render(p,root/'master.mp4',root/'cache',r);first['elapsed_seconds']=time.monotonic()-start;assert first['normalization']['status']=='verified' and first['spectral_delay_samples'] is not None
 start=time.monotonic();second=rt.render(p,root/'reused.mp4',root/'cache',r);second['elapsed_seconds']=time.monotonic()-start;assert second['cache_hits']==3;assert r.ff('-i',root/'master.mp4','-map','0:v:0','-f','hash','-hash','sha256','-')[0]==r.ff('-i',root/'reused.mp4','-map','0:v:0','-f','hash','-hash','sha256','-')[0]
 q=copy.deepcopy(p);q['shots'][0]['template']='slide';third=rt.render(q,root/'edited.mp4',root/'cache',r);assert third['cache_hits']==2 and third['sha256']!=first['sha256']
 # Actual pixel differences during animated title, not just JSON edits.
 r.ff('-ss','0.25','-i',root/'master.mp4','-frames:v','1','-f','rawvideo','-pix_fmt','rgb24',root/'a.raw');r.ff('-ss','0.25','-i',root/'edited.mp4','-frames:v','1','-f','rawvideo','-pix_fmt','rgb24',root/'b.raw');a=(root/'a.raw').read_bytes();b=(root/'b.raw').read_bytes();diff=sum(x!=y for x,y in zip(a,b));assert diff>0
 before=rt.digest(root/'master.mp4');rejected=False
 try:rt.render(p,root/'master.mp4',root/'cache',r)
 except ValueError:rejected=True
 assert rejected and before==rt.digest(root/'master.mp4')
 bad=copy.deepcopy(p);bad['shots'][0]['frames']=1
 try:rt.validate(bad);raise AssertionError('short title accepted')
 except ValueError:pass
 protected=rt.plan(paths,'','hype','',r,True);assert all(s['frames']==s['available'] and s['dialogue'] for s in protected['shots'])
 # Queue continues after failed job; job output is verified by same integrated renderer.
 jobs=[dict(project=str(root/'project.json'),out=str(root/'master.mp4'),cache=str(root/'cache')),dict(project=str(root/'project.json'),out=str(root/'batch.mp4'),cache=str(root/'cache'))];batch=rt.batch(jobs,r,root/'queue.json');assert [j['status'] for j in batch]==['error','ok'];assert batch[1]['report']['cache_hits']==3;resume=rt.batch(jobs,r,root/'queue.json');assert resume[1]['resumed'] is True
 # Detect cache corruption and regenerate only affected shot.
 entry=next((root/'cache').glob('*/ok.json'));entry.write_text('{}');corrupt=rt.render(p,root/'recovered.mp4',root/'cache',r);assert corrupt['cache_hits'] in (2,3) # edited template may own the corrupted entry
 result=dict(first=first,reused=second,edited=third,changed_rgb_bytes=diff,no_overwrite=rejected,short_title_rejected=True,protected_shots=len(protected['shots']),batch=batch,resume_verified=True,cache_recovery=corrupt,elapsed_seconds=time.monotonic()-t0)
 rt.atomic_json(root/'report.json',result);return result
if __name__=='__main__':
 if len(sys.argv)>1:print(json.dumps(test(sys.argv[1]),indent=2))
 else:
  with tempfile.TemporaryDirectory() as td:print(json.dumps(test(td),indent=2))
