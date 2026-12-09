"""Independent numerical comparison against PyMatting, no learned model."""
import json,time,subprocess,sys,tempfile
from pathlib import Path
import numpy as np
from pymatting import estimate_alpha_cf
def run(exe):
    rows=[]
    with tempfile.TemporaryDirectory() as t:
        root=Path(t)
        for i in range(6):
            h,w=48,64;y,x=np.mgrid[:h,:w]
            a=np.clip((x-12+3*np.sin(y/9+i))/36,0,1)
            F=np.array([.7,.2,.12]);B=np.array([.08,.3,.65]);rgb=a[:,:,None]*F+(1-a[:,:,None])*B
            rgb16=np.uint16(np.round(rgb*65535));trimap=np.where(a==0,0,np.where(a==1,255,128)).astype(np.uint8)
            inp=root/f'in-{i}.json';out=root/f'out-{i}.json'
            inp.write_text(json.dumps(dict(width=w,height=h,transfer='linear',rgb16=rgb16.reshape(-1,3).tolist(),trimap=trimap.ravel().tolist())))
            start=time.perf_counter();subprocess.run([exe,'matte-cf',str(inp),str(out)],check=True,timeout=60,capture_output=True,text=True);ms=(time.perf_counter()-start)*1000
            result=json.loads(out.read_text());native=np.asarray(result['alpha16']).reshape(h,w)/65535.
            start=time.perf_counter();ref=estimate_alpha_cf(rgb16.astype(np.float64)/65535.,trimap.astype(np.float64)/255.,laplacian_kwargs={'epsilon':1e-6},cg_kwargs={'maxiter':2000});ref_ms=(time.perf_counter()-start)*1000
            u=trimap==128
            profile=json.loads(subprocess.run([exe,'matte-cf-profile',str(inp)],check=True,timeout=120,capture_output=True,text=True).stdout)
            strategies=[]
            for q in profile['strategies']:
                r=q['estimate']
                if r is None:strategies.append(dict(requested=q['requested'],error=q['error']));continue
                alpha=np.asarray(r['alpha16']).reshape(h,w)/65535.
                strategies.append(dict(requested=q['requested'],actual=r['preconditioner'],median_ms=float(np.median(q['compute_ms'])),samples_ms=q['compute_ms'],iterations=r['iterations'],residual=r['relative_residual'],mae=float(np.mean(abs(alpha[u]-a[u]))),difference_mae=float(np.mean(abs(alpha[u]-native[u])))))
            # Match the native compute boundary: array conversion, construction,
            # preconditioning, solving and output quantization. Exclude I/O and first call.
            ref_compute=[]
            for rep in range(4):
                t0=time.perf_counter()
                q=estimate_alpha_cf(rgb16.astype(np.float64)/65535.,trimap.astype(np.float64)/255.,laplacian_kwargs={'epsilon':1e-6},cg_kwargs={'maxiter':300,'rtol':1e-6})
                q=np.rint(np.clip(q,0,1)*65535).astype(np.uint16)
                if rep:ref_compute.append((time.perf_counter()-t0)*1000)
            assert all(q.get('mae',1)<.02 and q.get('difference_mae',1)<.002 for q in strategies)
            rows.append(dict(strategies=strategies,reference_compute_ms=ref_compute,reference_compute_median_ms=float(np.median(ref_compute)),case=i,native_mae=float(np.mean(abs(native[u]-a[u]))),reference_mae=float(np.mean(abs(ref[u]-a[u]))),difference_mae=float(np.mean(abs(ref[u]-native[u]))),native_ms=ms,reference_ms=ref_ms,iterations=result['iterations'],residual=result['relative_residual']))
    return dict(scope='six synthetic linear RGB mixtures; legacy timings unequal; additional warm compute-only profiles have matched input/output boundaries; convergence convention and matrix implementations differ; not hair or video',rows=rows)
if __name__=='__main__':
    r=run(str(Path(sys.argv[1]).resolve()));Path(sys.argv[2]).write_text(json.dumps(r,indent=2));print(json.dumps(r));assert all(q['native_mae']<.02 and q['difference_mae']<.02 for q in r['rows'])
