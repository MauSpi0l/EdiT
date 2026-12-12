"""CLI independent full-frame vs ROI, cross-frame static reuse and selective invalidation."""
import copy,hashlib,json,pathlib,struct,subprocess,tempfile,sys
P=pathlib.Path
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def run():
    exe=(P('target/release')/('douno-studio.exe' if sys.platform=='win32' else 'douno-studio')).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        d=P(tmp);w,h=95,67;n=w*h
        src=d/'a.raw';src.write_bytes(b''.join(struct.pack('<4f',i/1000.,-.125,.2,.7) for i in range(n)))
        source=dict(path=src.name,sha256=sha(src));g=dict(schema=1,width=w,height=h,domain='linear2020',output='out',nodes=[dict(id='src',op='source',source='a'),dict(id='bg',op='solid',rgb=[.1,.2,.3],alpha=1.),dict(id='shift',op='translate',input='src',offset=[.037,-.081]),dict(id='out',op='merge',background='bg',foreground='shift',opacity=.6)])
        roi=dict(x=3,y=5,w=77,h=59);j=dict(graph=g,frame=0,roi=roi,sources={'a':dict(offset=1,frames={'1':source,'2':source})})
        j2=copy.deepcopy(j);j2['frame']=1;j3=copy.deepcopy(j2);j3['graph']['nodes'][-1]['opacity']=.4
        opts=dict(tile=32,workers=2,cache_bytes=8*1024*1024,pixel_budget_bytes=64*1024*1024,provider='cpu')
        p=d/'batch.json';p.write_text(json.dumps(dict(options=opts,jobs=[j,j2,j3])));out=d/'batch';subprocess.run([str(exe),'nodal-batch',str(p),str(out)],check=True)
        r=json.loads((out/'receipt.json').read_text());a,b,c=[q['report'] for q in r['jobs']]
        assert b['cache']['misses']==0 and c['cache']['per_node']=={'out':c['tile_count']}
        assert r['jobs'][1]['source_frames']['a']['frame']==2
        m=d/'full.json';m.write_text(json.dumps(dict(graph=g,frame=0,pixel_budget_bytes=64*1024*1024,sources={'a':source})));full=d/'full';subprocess.run([str(exe),'nodal-render',str(m),str(full)],check=True)
        raw=(full/'frame.rgba32f').read_bytes();expected=b''.join(raw[((roi['y']+y)*w+roi['x'])*16:((roi['y']+y)*w+roi['x']+roi['w'])*16] for y in range(roi['h']))
        assert (out/'frame-0.rgba32f').read_bytes()==expected
        assert (out/'frame-1.rgba32f').read_bytes()==expected
        assert (out/'frame-2.rgba32f').read_bytes()!=expected
        result=dict(scope='CPU exact ROI vs E16.1 reference, two workers, static source identity across temporal frames, selective merge edit',cold=a,warm=b,edit=c);P('e16-incremental-receipt.json').write_text(json.dumps(result,indent=2));print(json.dumps(result))
if __name__=='__main__':run()
