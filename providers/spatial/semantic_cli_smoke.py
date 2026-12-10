"""Actual Rust integration smoke: high raster, shared low, exact cache isolation."""
import json,sys,tempfile
from pathlib import Path
import numpy as np
from semantic_composition import run
def main(exe):
    with tempfile.TemporaryDirectory() as t:
        rng=np.random.default_rng(2026)
        a=np.full((96,128,3),60,np.uint8);a[20:68,40:88]=rng.integers(30,220,(48,48,3),dtype=np.uint8)
        b=a.copy();b[0,0,0]+=1;b[0,1,0]-=1
        p,q=Path(t)/'a.ppm',Path(t)/'b.ppm'
        header=b'P6\n128 96\n255\n'
        p.write_bytes(header+a.tobytes());q.write_bytes(header+b.tobytes())
        r=run(exe,[p,p,q,q])
        rows=r['frames']
        assert [v['exact_cache_hit'] for v in rows]==[False,True,False,True]
        assert len({v['pixel_sha256'] for v in rows})==1
        assert len({v['high_pixel_sha256'] for v in rows})==2
        assert rows[0]['native']==rows[1]['native'] and rows[2]['native']==rows[3]['native']
        assert all(not v['primary_evidence']['all_three'] for v in rows)
        assert not r['applied']
        print(json.dumps({'frames':4,'exact_hits':2,'same_low_distinct_high_rejected_for_reuse':True,'applied':False}))
if __name__=='__main__':main(Path(sys.argv[1]).resolve())
