import cv2 as cv,numpy as np,json,tempfile,hashlib,sys
from pathlib import Path
from mask_tools import select_mask,polygon,matte_from_mask
def run():
    with tempfile.TemporaryDirectory() as t:
        root=Path(t);source=root/'source.ppm';report=root/'sam.json'
        m=np.zeros((96,128),np.uint8);cv.ellipse(m,(62,46),(23,30),12,0,360,255,-1);a=np.full((96,128,3),[40,60,100],np.uint8);a[m>0]=[210,110,40]
        raw=b'P6\n128 96\n255\n'+a.tobytes();source.write_bytes(raw);ok,png=cv.imencode('.png',m);assert ok
        r=dict(schema=1,provider='sam2',input_a_sha256=hashlib.sha256(raw).hexdigest(),grid=[128,96],applied=False,checkpoint_sha256='fixture',masks=[dict(mask_png_hex=png.tobytes().hex())]);report.write_text(json.dumps(r))
        rgb,binary,meta=select_mask(report,source,0);q=polygon(binary);assert q['state']=='mask_candidate' and q['polygon_agreement']>=.98
        hole=binary.copy();cv.circle(hole,(62,46),8,0,-1);fallback=polygon(hole);assert fallback['state']=='raster_candidate';runs=fallback['raster_runs'];decoded=np.repeat(np.arange(len(runs))%2,runs).reshape(hole.shape);assert np.array_equal(decoded,hole)
        alpha,valid,_=matte_from_mask(rgb,binary);assert alpha.shape==binary.shape and valid.shape==binary.shape
        r['input_a_sha256']='bad';report.write_text(json.dumps(r))
        try:select_mask(report,source,0)
        except ValueError:pass
        else:raise AssertionError('wrong source accepted')
        return dict(scope='synthetic binary mask adapter, not learned inference',polygon_agreement=q['polygon_agreement'],source_mismatch_rejected=True)
if __name__=='__main__':
    r=run();Path(sys.argv[1]).write_text(json.dumps(r,indent=2));print(json.dumps(r))
