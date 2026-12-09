import json
from pathlib import Path
import cv2 as cv
import numpy as np
from features import flow,evaluate_pair,classify

def run():
    rng=np.random.default_rng(17);a=np.zeros((144,192),np.uint8)+25
    points=[[30,30],[65,30],[100,30],[30,85],[65,85],[100,85]]
    for x,y in points:a[y-10:y+11,x-10:x+11]=rng.integers(45,250,(21,21),dtype=np.uint8)
    d=np.array([33.4,7.65]);b=cv.warpAffine(a,np.float32([[1,0,d[0]],[0,1,d[1]]]),(192,144),borderValue=25);b[24:50,50:77]=25
    r=flow(a,b,points,(np.array(points)+[33,8]).tolist());err=[float(np.linalg.norm(np.asarray(o['point_px'])-p-d)) for p,o in zip(points,r) if o];rgb=lambda g:cv.cvtColor(g,cv.COLOR_GRAY2RGB)
    poly=[[14,14],[115,14],[115,101],[14,101]]
    none=evaluate_pair(rgb(a),None,rgb(a),poly,points);flat=evaluate_pair(rgb(a),rgb(np.full_like(a,40)),rgb(a),poly,points)
    shapes=np.full((144,192,3),20,np.uint8);cv.rectangle(shapes,(10,12),(48,50),(230,230,230),-1);cv.rectangle(shapes,(67,10),(115,35),(230,230,230),-1);cv.circle(shapes,(151,35),15,(230,230,230),-1);cv.fillPoly(shapes,[np.array([[20,80],[8,125],[50,125]])],(230,230,230));cv.ellipse(shapes,(110,100),(27,12),0,0,360,(230,230,230),-1)
    q=classify(shapes);classes=[x['kind'] for x in q['regions']]
    assert r[0] is None and len(err)==5 and max(err)<.25
    assert none['state']=='no_frame' and flat['state']=='insufficient_visual_evidence'
    assert {'square','rectangle','ellipse_candidate','circle_candidate'}.issubset(classes)
    return {'opencv':cv.__version__,'guided_motion_px':d.tolist(),'accepted':len(err),'occluded_rejected':r[0] is None,'max_error_px':max(err),'mean_error_px':float(np.mean(err)),'no_frame':none['state'],'flat_frame':flat['state'],'shape_candidates':classes,'area_union':q['area_union'],'scope':'synthetic raw raster tests'}
if __name__=='__main__':
    import sys
    r=run();print(json.dumps(r,indent=2));Path(sys.argv[1]).write_text(json.dumps(r,indent=2))
