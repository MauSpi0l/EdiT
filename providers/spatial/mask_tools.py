"""Selected SAM2 instance -> bounded polygon or soft alpha evidence, never journal mutation."""
import cv2 as cv,numpy as np,json,hashlib,argparse
from pathlib import Path
from matte import alpha_matte
def read_source(path):
    if path.stat().st_size>196800:raise ValueError('PPM budget')
    raw=path.read_bytes();magic,wh,maxval,pixels=raw.split(b'\n',3);w,h=map(int,wh.split())
    if magic!=b'P6' or maxval!=b'255' or not 16<=min(w,h) or max(w,h)>192 or len(pixels)!=3*w*h:raise ValueError('source raster')
    return np.frombuffer(pixels,np.uint8).reshape(h,w,3),hashlib.sha256(raw).hexdigest()
def select_mask(report,source,index):
    rgb,digest=read_source(source);h,w=rgb.shape[:2]
    if report.stat().st_size>1048576:raise ValueError('report budget')
    r=json.loads(report.read_text())
    if r.get('provider')!='sam2' or r.get('schema')!=1 or r.get('input_a_sha256')!=digest or r.get('grid')!=[w,h] or r.get('applied') is not False or not 0<=index<len(r['masks'])<=8:raise ValueError('SAM2 source identity or mask index')
    encoded=bytes.fromhex(r['masks'][index]['mask_png_hex'])
    if len(encoded)>196608 or encoded[:8]!=b'\x89PNG\r\n\x1a\n' or int.from_bytes(encoded[16:20],'big')!=w or int.from_bytes(encoded[20:24],'big')!=h:raise ValueError('mask PNG geometry')
    m=cv.imdecode(np.frombuffer(encoded,np.uint8),cv.IMREAD_GRAYSCALE)
    if m is None or m.shape!=(h,w) or not np.isin(m,[0,255]).all() or not 0<np.count_nonzero(m)<m.size:raise ValueError('binary mask')
    return rgb,np.uint8(m>0),dict(schema=1,provider='sam2',input_a_sha256=digest,grid=[w,h],applied=False,mask_index=index,checkpoint_sha256=r['checkpoint_sha256'])
def topology(mask,rgb=None):
    """Observed topology, pixel area and nested contour proposals.
    A vector approximation never replaces the binary evidence implicitly."""
    h,w=mask.shape
    if mask.dtype!=np.uint8 or not np.isin(mask,[0,1]).all() or not mask.any() or mask.all():raise ValueError('binary mask')
    n,labels,stats,centroids=cv.connectedComponentsWithStats(mask,connectivity=8)
    bg_n,bg_labels,bg_stats,_=cv.connectedComponentsWithStats(1-mask,connectivity=4)
    border=set(np.unique(np.concatenate([bg_labels[0],bg_labels[-1],bg_labels[:,0],bg_labels[:,-1]])).tolist())
    holes=[i for i in range(1,bg_n) if i not in border]
    # Complementary connectivity keeps diagonal foreground and background consistent.
    lab=cv.cvtColor(rgb,cv.COLOR_RGB2LAB).astype(np.float32) if rgb is not None else None
    parts=[]
    for i in sorted(range(1,n),key=lambda i:-stats[i,4])[:16]:
        x,y,bw,bh,area=map(int,stats[i]);yy,xx=np.nonzero(labels==i)
        q=dict(bbox=[x/w,y/h,bw/w,bh/h],pixels=area,centroid=[float(centroids[i,0]+.5)/w,float(centroids[i,1]+.5)/h])
        if lab is not None:
            inner=labels==i;ring=(cv.dilate(np.uint8(inner),np.ones((5,5),np.uint8))>0)&(mask==0)
            q['mean_lab_code']=lab[inner].mean(axis=0).tolist();q['ring_delta_lab_code']=float(np.linalg.norm(lab[inner].mean(axis=0)-lab[ring].mean(axis=0))) if ring.any() else None
        parts.append(q)
    cs,tree=cv.findContours(mask,cv.RETR_TREE,cv.CHAIN_APPROX_SIMPLE)
    loops=[];best=0.;best_loops=None
    if tree is not None and len(cs)<=16:
        parents=tree[0,:,3].tolist()
        for eps in (0.,.15,.25,.5,.75,1.,1.5,2.):
            polys=[cv.approxPolyDP(c,eps,True) for c in cs]
            if any(len(p)<3 or cv.contourArea(p)<=0 for p in polys) or sum(map(len,polys))>256:continue
            dst=np.zeros_like(mask);cv.drawContours(dst,polys,-1,1,cv.FILLED,hierarchy=tree)
            agreement=float(np.count_nonzero(dst&mask)/max(1,np.count_nonzero(dst|mask)))
            if agreement>best:best=agreement;best_loops=polys
        if best_loops is not None and best>=.98:
            for i,p in enumerate(best_loops):
                depth=0;j=parents[i]
                while j>=0:depth+=1;j=parents[j]
                loops.append(dict(parent=parents[i],depth=depth,role='hole' if depth%2 else 'foreground',points=(p[:,0]/[w,h]).tolist()))
    return dict(component_count=n-1,hole_count=len(holes),area_pixels=int(mask.sum()),hole_pixels=sum(int(bg_stats[i,4]) for i in holes),parts=parts,vector_loops=loops,vector_agreement=best if best_loops is not None else None,scope='binary mask topology; hole count measured with complementary connectivity; nested vector proposals not journal-ready')
def encode_alpha16(alpha):
    if alpha.dtype!=np.uint16 or alpha.ndim!=2 or min(alpha.shape)<3 or max(alpha.shape)>192:raise ValueError('alpha geometry')
    flat=alpha.ravel();edges=np.r_[0,np.flatnonzero(flat[1:]!=flat[:-1])+1,len(flat)]
    data=''.join(f'{int(b-a):04x}{int(flat[a]):04x}' for a,b in zip(edges[:-1],edges[1:]))
    if len(data)>56000:raise ValueError('raster journal budget; no lossy fallback')
    return data
def polygon(mask):
    """Search bounded simplification tolerances; preserve raster exactly on failure.
    Agreement is raster round-trip fidelity, never truth-mask accuracy."""
    h,w=mask.shape
    if mask.dtype!=np.uint8 or not np.isin(mask,[0,1]).all() or not mask.any() or mask.all():raise ValueError('binary mask')
    cs,tree=cv.findContours(mask,cv.RETR_CCOMP,cv.CHAIN_APPROX_SIMPLE)
    def raster(reason,agreement=None):
        # row-major run lengths, starts with zeros (possibly length zero).
        flat=mask.ravel();ends=np.r_[0,np.flatnonzero(flat[1:]!=flat[:-1])+1,len(flat)]
        runs=np.diff(ends).astype(int).tolist()
        if flat[0]:runs.insert(0,0)
        return dict(state='raster_candidate',polygon=None,reason=reason,polygon_agreement=agreement,raster_runs=runs,raster_agreement=1.,scope='lossless binary raster; not journal-ready')
    if len(cs)!=1:return raster('multiple_components_or_holes')
    c=cs[0];per=cv.arcLength(c,True);best=None
    for epsilon in [0.,.15,.25,.5,.75,1.,1.5,2.,.012*per,.02*per,.035*per]:
        poly=cv.approxPolyDP(c,epsilon,True)
        if not 3<=len(poly)<=64 or cv.contourArea(poly)<=0:continue
        filled=np.zeros_like(mask);cv.fillPoly(filled,[poly],1);agreement=float(np.count_nonzero(filled&mask)/max(1,np.count_nonzero(filled|mask)))
        if best is None or agreement>best[0] or agreement==best[0] and len(poly)<len(best[1]):best=(agreement,poly)
    if best is None:return raster('complex_contour')
    agreement,poly=best
    if agreement<.98:return raster('polygon_loss',agreement)
    return dict(state='mask_candidate',polygon=(poly[:,0]/[w,h]).tolist(),polygon_agreement=agreement,vertices=len(poly),scope='selected SAM2 instance; static source-space polygon, not alpha')
def matte_from_mask(rgb,mask,transfer='srgb'):
    k=cv.getStructuringElement(cv.MORPH_ELLIPSE,(7,7));inner=cv.erode(mask,k);outer=cv.dilate(mask,k);tri=np.full(mask.shape,128,np.uint8);tri[outer==0]=0;tri[inner>0]=255
    a,v=alpha_matte(rgb,tri,transfer);return a,v,tri
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('mode',choices=['polygon','matte','journal-raster','journal-alpha','journal-contours']);p.add_argument('source',type=Path);p.add_argument('report',type=Path);p.add_argument('index',type=int);p.add_argument('output',type=Path);p.add_argument('--transfer',choices=['srgb','bt709','linear']);a=p.parse_args();rgb,mask,r=select_mask(a.report,a.source,a.index)
    if a.mode=='polygon':r.update(polygon(mask));r['topology']=topology(mask,rgb)
    elif a.mode=='journal-contours':
        t=topology(mask,rgb)
        if not t['vector_loops'] or t['vector_agreement']<.98:raise ValueError('use exact raster instead')
        r.update(state='contour_journal_candidate',loops=[q['points'] for q in t['vector_loops']],vector_agreement=t['vector_agreement'],scope='nested even-odd vector proposal; static hold; preview required')
    elif a.mode=='journal-raster':r.update(state='raster_journal_candidate',runs_hex=encode_alpha16(mask.astype(np.uint16)*65535),unknown_pixels=0,scope='exact selected binary mask, static hold')
    elif a.mode=='journal-alpha':
        if a.transfer is None:raise ValueError('explicit transfer required')
        alpha,valid,_=matte_from_mask(rgb,mask,a.transfer)
        if not valid.all():raise ValueError('unresolved alpha; cannot apply')
        r.update(state='raster_journal_candidate',runs_hex=encode_alpha16(np.uint16(np.round(alpha*65535))),unknown_pixels=0,scope='static alpha coverage only; foreground color not unmixed')
    else:
        if a.transfer is None:raise ValueError('matte mode requires explicit --transfer')
        alpha,valid,tri=matte_from_mask(rgb,mask,a.transfer);paths=[a.output.with_suffix('.alpha.png'),a.output.with_suffix('.valid.png')]
        if any(x.exists() for x in [a.output,*paths]):raise ValueError('new outputs required')
        for path,pixels in zip(paths,[np.uint16(np.round(alpha*65535)),np.uint8(valid)*255]):
            ok,buf=cv.imencode('.png',pixels);assert ok
            with path.open('xb') as f:f.write(buf.tobytes())
        r.update(state='alpha_evidence',transfer=a.transfer,alpha_sha256=hashlib.sha256(paths[0].read_bytes()).hexdigest(),valid_sha256=hashlib.sha256(paths[1].read_bytes()).hexdigest(),unknown_pixels=int(np.count_nonzero(~valid)),uncertain_band_pixels=int(np.count_nonzero(tri==128)),scope='guided alpha; unresolved pixels must not be treated as transparent; not journal-ready')
    with a.output.open('x') as f:json.dump(r,f,indent=2)
    print(json.dumps(r))
