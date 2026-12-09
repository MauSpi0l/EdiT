import numpy as np,json,sys
from pathlib import Path
from matte import alpha_matte
def run():
    rows=[]
    for i in range(16):
        h,w=144,192;y,x=np.mgrid[:h,:w];cx=65+i*3;cy=72
        alpha=np.clip((1-((x-cx)/36)**2-((y-cy)/44)**2)*3,0,1)
        for j in range(9):
            strand=(np.abs(x-(cx-28+j*6+4*np.sin(y/13+j)))<.8)&(y>20)&(y<52)
            alpha=np.maximum(alpha,strand*(.25+.04*j))
        F=np.array([.62,.18,.08]);B=np.array([.06,.22,.45]);linear=alpha[:,:,None]*F+(1-alpha[:,:,None])*B
        srgb=np.where(linear<=.0031308,12.92*linear,1.055*linear**(1/2.4)-.055)
        rgb=np.uint8(np.round(srgb*255));trimap=np.full((h,w),128,np.uint8);trimap[alpha==0]=0;trimap[alpha==1]=255
        a,v=alpha_matte(rgb,trimap);u=trimap==128;rows.append(dict(mae=float(np.mean(np.abs(a[u]-alpha[u]))),coverage=float(v[u].mean())))
    trimap=np.full((32,32),128,np.uint8);trimap[:,0:4]=0;trimap[:,28:]=255
    _,v=alpha_matte(np.full((32,32,3),100,np.uint8),trimap);assert not v[trimap==128].any()
    return dict(scope='synthetic known-color compositing with exact trimap; not automatic hair/person recognition',cases=len(rows),mean_mae=float(np.mean([r['mae'] for r in rows])),mean_coverage=float(np.mean([r['coverage'] for r in rows])),rows=rows)
if __name__=='__main__':
    r=run();Path(sys.argv[1]).write_text(json.dumps(r,indent=2));print(json.dumps(r));assert r['mean_mae']<.01 and r['mean_coverage']>.99
