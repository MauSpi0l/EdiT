"""Exact RGB measurement reuse, independent of temporal association.
Cache only pure detector outputs and descriptors, never a track ID or mask.
One instance per model/class/configuration/sequence; bounded LRU."""
from collections import OrderedDict
from copy import deepcopy
import hashlib,time
import numpy as np

class MeasurementCache:
    def __init__(self,detector,appearance,regional,class_id,capacity=4):
        if type(capacity)!=int or not 0<=capacity<=16 or type(class_id)!=int or not 0<=class_id<80:
            raise ValueError('measurement cache contract')
        self.detector=detector;self.appearance=appearance;self.regional=regional;self.class_id=class_id
        self.capacity=capacity;self.cache=OrderedDict()
        self.audit=dict(detector_calls=0,exact_reuses=0,descriptor_sets=0,evicted=0,detector_ms=0.,descriptor_ms=0.)
    def get(self,rgb,key):
        if rgb.dtype!=np.uint8 or rgb.ndim!=3 or rgb.shape[2]!=3 or hashlib.sha256(rgb.tobytes()).hexdigest()!=key:
            raise ValueError('measurement raster identity')
        if key in self.cache:
            pixels,report,rows=self.cache[key]
            if not np.array_equal(rgb,pixels):raise ValueError('measurement digest collision')
            self.cache.move_to_end(key);self.audit['exact_reuses']+=1
            return dict(deepcopy(report),ms=0.),deepcopy(rows)
        t=time.perf_counter();report=self.detector.detect(rgb,key,threshold=.10);self.audit['detector_ms']+=(time.perf_counter()-t)*1000
        self.audit['detector_calls']+=1
        if report['pixel_sha256']!=key or report['grid']!=[rgb.shape[1],rgb.shape[0]]:raise ValueError('detector receipt')
        t=time.perf_counter();rows=[dict(x,appearance=self.appearance(rgb,x['bbox']),regions=self.regional(rgb,x['bbox'])) for x in report['regions'] if x['class_id']==self.class_id]
        self.audit['descriptor_sets']+=len(rows);self.audit['descriptor_ms']+=(time.perf_counter()-t)*1000
        if self.capacity:
            self.cache[key]=(rgb.copy(),deepcopy(report),deepcopy(rows))
            if len(self.cache)>self.capacity:self.cache.popitem(last=False);self.audit['evicted']+=1
        return report,rows
