"""Identical bounded raw fixture for optional learned provider comparison."""
import cv2 as cv,numpy as np,json
from pathlib import Path
from skimage import data
a=cv.resize(data.astronaut(),(192,192),interpolation=cv.INTER_AREA)
M=cv.getRotationMatrix2D((96,96),8,.85);b=cv.warpAffine(a,M,(192,192))
for name,x in [('a',a),('b',b)]:Path(name+'.ppm').write_bytes(b'P6\n192 192\n255\n'+x.tobytes())
Path('polygon.json').write_text(json.dumps([[20,20],[171,20],[171,171],[20,171]]))
Path('truth.json').write_text(json.dumps(cv.transform(np.float32([[[20,20],[171,20],[171,171],[20,171]]]),M)[0].tolist()))
