"""High precision matte profile; fixed analytic mixture and no real hair claim."""
import json,subprocess,sys,tempfile
from pathlib import Path
import numpy as np
def run(exe):
    rows=[]
    with tempfile.TemporaryDirectory() as t:
        root=Path(t)
        for w,h in ((64,48),(192,144),(384,216)):
            yy,xx=np.mgrid[:h,:w]
            a=np.clip((xx-w/3+2*np.sin(yy/9))/(w/3),0,1)
            F=np.array([.7,.2,.12]);B=np.array([.08,.3,.65])
            rgb16=np.rint((a[:,:,None]*F+(1-a[:,:,None])*B)*65535).astype(np.uint16)
            tri=np.where(a==0,0,np.where(a==1,255,128)).astype(np.uint8)
            p=root/'input.json';q=root/f'out-{w}.json'
            p.write_text(json.dumps(dict(width=w,height=h,transfer='linear',rgb16=rgb16.reshape(-1,3).tolist(),trimap=tri.ravel().tolist())))
            result=subprocess.run([exe,'matte-cf-large',str(p),str(q)],capture_output=True,text=True,timeout=180)
            if result.returncode:
                rows.append(dict(width=w,height=h,state='rejected',error=result.stderr[-1000:]));continue
            v=json.loads(q.read_text());alpha=np.array(v['alpha16']).reshape(h,w)/65535.;mae=float(np.mean(abs(alpha[tri==128]-a[tri==128])))
            assert v['relative_residual']<=1e-8 and np.isfinite(alpha).all() and mae<.02
            rows.append(dict(width=w,height=h,state='converged',mae=mae,**json.loads(result.stdout)))
    return dict(scope='analytic linear RGB, pre-quantization true residual; no real-alpha or full-resolution claim',rows=rows)
if __name__=='__main__':
    r=run(str(Path(sys.argv[1]).resolve()));Path(sys.argv[2]).write_text(json.dumps(r,indent=2));print(json.dumps(r));raise SystemExit(any(x['state']!='converged' for x in r['rows']))
