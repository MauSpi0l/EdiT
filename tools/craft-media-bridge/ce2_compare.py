#!/usr/bin/env python3
"""Reproducible CE2 external comparison. Standard library, little-endian interleaved RGB FP32.
Operator-supplied exports and timing logs; no claim of physical certification from JSON alone."""
import argparse, array, hashlib, json, math, pathlib, statistics, struct, sys
def digest(p):
    h=hashlib.sha256()
    with open(p,'rb') as f:
        for b in iter(lambda:f.read(1048576),b''): h.update(b)
    return h.hexdigest()
def floats(path):
    with open(path,'rb') as f:
        while True:
            b=f.read(262144)
            if not b: break
            if len(b)%4: raise ValueError("unaligned FP32")
            a=array.array('f');a.frombytes(b)
            if sys.byteorder!='little': a.byteswap()
            yield from a
def generate(path):
    with open(path,'xb') as f:
        for i in range(4096):
            x=-0.25+16.25*i/4095
            f.write(struct.pack('<fff',x,0.18,x*0.5))
    return {"file":str(path),"sha256":digest(path),"samples":4096,"format":"interleaved RGB32f little endian","domain":"relative linear Rec709; no display transform"}
def compare(a,b):
    if pathlib.Path(a).stat().st_size!=pathlib.Path(b).stat().st_size: raise ValueError("geometry/byte length mismatch")
    n=0;maxerr=0.;sum2=0.;bad=0
    for x,y in zip(floats(a),floats(b)):
        if not (math.isfinite(x) and math.isfinite(y)): raise ValueError("nonfinite export")
        d=abs(x-y);n+=1;maxerr=max(maxerr,d);sum2+=d*d;bad+=d>2e-5*max(1,abs(x))
    if not n or n%3: raise ValueError("RGB geometry")
    return {"components":n,"max_abs":maxerr,"rmse":math.sqrt(sum2/n),"outside_scaled_tolerance":bad}
def report(m):
    for k in ('hardware','settings','source','reference','runs'):
        if k not in m: raise ValueError("missing "+k)
    if not m['hardware'] or not m['settings']: raise ValueError("explicit hardware and settings required")
    if digest(m['source']['path'])!=m['source']['sha256']: raise ValueError("source digest mismatch")
    ref=m['reference']['path']
    if digest(ref)!=m['reference']['sha256']: raise ValueError("reference digest mismatch")
    rows=[];seen=set()
    for r in m['runs']:
        for k in ('editor','version','output','sha256','timing_ms','settings','hardware','source_sha256'):
            if k not in r: raise ValueError("missing run field "+k)
        if r['editor'] in seen: raise ValueError("duplicate editor")
        seen.add(r['editor'])
        if r['settings']!=m['settings'] or r['hardware']!=m['hardware'] or r['source_sha256']!=m['source']['sha256']:raise ValueError("unmatched run contract")
        if digest(r['output'])!=r['sha256']:raise ValueError("export digest mismatch")
        times=sorted(r['timing_ms'])
        if len(times)<30 or any(not math.isfinite(v) or v<=0 for v in times):raise ValueError("at least 30 finite positive timing samples")
        rows.append({"editor":r['editor'],"version":r['version'],"accuracy":compare(ref,r['output']),"median_ms":statistics.median(times),"p99_ms":times[math.ceil(.99*len(times))-1],"timing_source":"operator supplied"})
    if seen!={'EdiT','Premiere','DaVinci'}:raise ValueError("three editor runs required")
    return {"source_sha256":m['source']['sha256'],"hardware":m['hardware'],"settings":m['settings'],"results":rows,"physical_certified":False,"monitor_certified":False,"scope":"digital matched exports and supplied timing only"}
def main():
    p=argparse.ArgumentParser();s=p.add_subparsers(dest='cmd',required=True)
    g=s.add_parser('generate');g.add_argument('path')
    c=s.add_parser('compare');c.add_argument('reference');c.add_argument('candidate')
    r=s.add_parser('report');r.add_argument('manifest')
    a=p.parse_args()
    v=generate(a.path) if a.cmd=='generate' else compare(a.reference,a.candidate) if a.cmd=='compare' else report(json.loads(pathlib.Path(a.manifest).read_text()))
    print(json.dumps(v,indent=2,allow_nan=False))
if __name__=='__main__':main()
