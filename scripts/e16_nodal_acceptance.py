"""Actual CLI; independent FP64 Porter-Duff oracle, exact frame and reject tests."""
import hashlib,json,pathlib,struct,subprocess,tempfile,time,sys
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def run():
    exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);w,h=320,180;n=w*h
        bg=[(0.1,0.2,0.3,1.)]*n;fg=[(1.25,-.125,.375,.5)]*n
        sources={}
        for name,v in [('bg',bg),('fg',fg)]:
            p=d/(name+'.raw');p.write_bytes(b''.join(struct.pack('<4f',*x) for x in v));sources[name]=dict(path=p.name,sha256=sha(p))
        g=dict(schema=1,width=w,height=h,domain='linear2020',output='merge',nodes=[
            dict(id='merge',op='merge',background='b',foreground='graded',mask='mask',opacity=.8,keys=[dict(frame=0,value=.2,ease='linear'),dict(frame=10,value=.8,ease='linear')]),
            dict(id='graded',op='grade',input='f',program={}),dict(id='b',op='source',source='bg'),dict(id='f',op='source',source='fg'),
            dict(id='mask',op='shape',mask=dict(shape='rectangle',center=[.5,.5],size=[.5,.5],feather=0.,invert=False)),
            dict(id='dead',op='solid',rgb=[1.,1.,1.],alpha=1.)])
        m=dict(graph=g,frame=5,pixel_budget_bytes=64*1024*1024,sources=sources);p=d/'manifest.json';p.write_text(json.dumps(m))
        plan=json.loads(subprocess.check_output([str(exe),'nodal-plan',str(p)]));assert plan['pruned_nodes']==1 and len(plan['order'])==5
        out=d/'out';start=time.perf_counter();subprocess.run([str(exe),'nodal-render',str(p),str(out)],check=True);elapsed=time.perf_counter()-start
        r=json.loads((out/'receipt.json').read_text());raw=out/'frame.rgba32f';assert sha(raw)==r['output_sha256'];assert raw.stat().st_size==n*16
        err=0.
        for i,v in enumerate(struct.iter_unpack('<4f',raw.read_bytes())):
            u=(i%w+.5)/w;t=(i//w+.5)/h;mask=1. if abs(u-.5)<=.25 and abs(t-.5)<=.25 else 0.;a=.5*mask
            expected=[fg[i][j]*a+bg[i][j]*(1.-fg[i][3]*a) for j in range(3)]+[1.]
            err=max(err,*[abs(a-b) for a,b in zip(v,expected)])
        assert err<=1e-6
        def reject(label):
            p.write_text(json.dumps(m));q=d/label;assert subprocess.run([str(exe),'nodal-render',str(p),str(q)],capture_output=True).returncode!=0 and not q.exists()
        m['pixel_budget_bytes']=plan['total_pixel_bytes']-1;reject('budget');m['pixel_budget_bytes']=64*1024*1024
        sources['fg']['sha256']='0'*64;reject('hash');sources['fg']['sha256']=sha(d/'fg.raw')
        g['nodes'][-1]=dict(id='dead',op='invert',input='dead');reject('dead-cycle')
        g['nodes'][-1]=dict(id='dead',op='solid',rgb=[1.,1.,1.],alpha=1.);g['nodes'][0]['mask']='f';reject('type')
        result=dict(scope='320x180 FP64 independent normal over oracle, signed relative Rec2020 and neutral CE2, not GPU or timeline',max_error=err,wall_seconds=elapsed,receipt=r);P('e16-nodal-receipt.json').write_text(json.dumps(result,indent=2,allow_nan=False));print(json.dumps(result))
if __name__=='__main__':run()
