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
def polygon(mask):
    h,w=mask.shape;cs,_=cv.findContours(mask,cv.RETR_EXTERNAL,cv.CHAIN_APPROX_SIMPLE)
    if len(cs)!=1:return dict(state='complex_contour',polygon=None)
    c=cs[0];poly=cv.approxPolyDP(c,max(.75,.012*cv.arcLength(c,True)),True)
    if not 3<=len(poly)<=64:return dict(state='complex_contour',polygon=None)
    filled=np.zeros_like(mask);cv.fillPoly(filled,[poly],1);agreement=float(np.count_nonzero(filled&mask)/max(1,np.count_nonzero(filled|mask)))
    if agreement<.90:return dict(state='polygon_loss',polygon=None,polygon_agreement=agreement)
    return dict(state='mask_candidate',polygon=(poly[:,0]/[w,h]).tolist(),polygon_agreement=agreement,scope='selected SAM2 instance; static source-space polygon, not alpha')
def matte_from_mask(rgb,mask):
    k=cv.getStructuringElement(cv.MORPH_ELLIPSE,(7,7));inner=cv.erode(mask,k);outer=cv.dilate(mask,k);tri=np.full(mask.shape,128,np.uint8);tri[outer==0]=0;tri[inner>0]=255
    a,v=alpha_matte(rgb,tri);return a,v,tri
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('mode',choices=['polygon','matte']);p.add_argument('source',type=Path);p.add_argument('report',type=Path);p.add_argument('index',type=int);p.add_argument('output',type=Path);a=p.parse_args();rgb,mask,r=select_mask(a.report,a.source,a.index)
    if a.mode=='polygon':r.update(polygon(mask))
    else:
        alpha,valid,tri=matte_from_mask(rgb,mask);paths=[a.output.with_suffix('.alpha.png'),a.output.with_suffix('.valid.png')]
        if any(x.exists() for x in [a.output,*paths]):raise ValueError('new outputs required')
        for path,pixels in zip(paths,[np.uint16(np.round(alpha*65535)),np.uint8(valid)*255]):
            ok,buf=cv.imencode('.png',pixels);assert ok
            with path.open('xb') as f:f.write(buf.tobytes())
        r.update(state='alpha_evidence',alpha_sha256=hashlib.sha256(paths[0].read_bytes()).hexdigest(),valid_sha256=hashlib.sha256(paths[1].read_bytes()).hexdigest(),unknown_pixels=int(np.count_nonzero(~valid)),uncertain_band_pixels=int(np.count_nonzero(tri==128)),scope='guided alpha; unresolved pixels must not be treated as transparent; not journal-ready')
    with a.output.open('x') as f:json.dump(r,f,indent=2)
    print(json.dumps(r))
