import cv2 as cv,numpy as np,json,sys
from pathlib import Path
from regions import guided_mask,primary
def run():
    rows=[]
    for j in range(12):
        h,w=144,192;rng=np.random.default_rng(21+j);a=np.full((h,w,3),[35,75,115],np.uint8);truth=np.zeros((h,w),np.uint8);x=35+(j%4)*31;y=45+(j//4)*20
        cv.ellipse(truth,(x,y),(14+j%3*5,20),j*12,0,360,1,-1);a[truth>0]=[210,100,45];a=np.clip(a.astype(np.int16)+rng.integers(-6,7,a.shape),0,255).astype(np.uint8)
        r=guided_mask(a,[[x,y]],[[2,2],[189,140]]);p=np.zeros_like(truth)
        if r['polygon'] is not None:cv.fillPoly(p,[np.round(np.array(r['polygon'])*[w,h]).astype(np.int32)],1)
        i=float(np.count_nonzero(p&truth)/np.count_nonzero(p|truth));rows.append({'case':j,'state':r['state'],'mask_iou':i})
    assert min(r['mask_iou'] for r in rows)>.90
    flat=np.zeros((144,192,3),np.uint8)
    assert guided_mask(flat,[[80,80]],[[2,2]])['state']=='insufficient'
    assert primary(flat)['region'] is None
    return {'scope':'12 synthetic seed-guided ellipse fixtures; not unprompted region benchmark','rows':rows,'mean_iou':float(np.mean([r['mask_iou'] for r in rows]))}
if __name__=='__main__':
    r=run();print(json.dumps(r,indent=2));Path(sys.argv[1]).write_text(json.dumps(r,indent=2))
