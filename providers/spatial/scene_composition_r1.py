"""PR017 R1: correlate already measured spatial evidence with native region ranking.
Read-only, no new detector, mask, depth inference or journal edits. The original
region order is immutable; descriptors are observations, not aesthetic probabilities.
"""
import argparse,hashlib,json,math,time
from pathlib import Path
from collections import OrderedDict
import numpy as np

def sha(b):return hashlib.sha256(b).hexdigest()
def read(p,limit=16*1024*1024):
    with Path(p).open('rb') as f:b=f.read(limit+1)
    if len(b)>limit:raise ValueError('report budget')
    return json.loads(b),sha(b)
def require(ok,msg):
    if not ok:raise ValueError(msg)
def digest(s):return isinstance(s,str) and len(s)==64 and all(x in '0123456789abcdef' for x in s)
def bbox(b):
    require(isinstance(b,list) and len(b)==4 and all(type(v) in (int,float) and math.isfinite(v) for v in b),'box contract')
    x,y,w,h=b;require(x>=-1e-6 and y>=-1e-6 and w>0 and h>0 and x+w<=1.000001 and y+h<=1.000001,'box range')
    return b
def mask(runs,n):
    a=np.zeros(n,np.uint8);end=0
    for s,l in runs:
        require(type(s)==int and type(l)==int and s>=end and l>0 and s+l<=n,'mask intervals')
        a[s:s+l]=1;end=s+l
    return a
def describe(a,w,h):
    y,x=np.nonzero(a.reshape(h,w));count=len(x)
    if count==0:return None
    cx=float((x.mean()+.5)/w);cy=float((y.mean()+.5)/h)
    # One-pixel raster contact is evidence, not a judgment that a crop is bad.
    contacts=[bool((x==0).any()),bool((y==0).any()),bool((x==w-1).any()),bool((y==h-1).any())]
    d=min(math.hypot(cx-u,cy-v) for u in (1/3,2/3) for v in (1/3,2/3))
    return dict(area_fraction=count/(w*h),centroid=[cx,cy],bbox=[int(x.min())/w,int(y.min())/h,int(x.max()-x.min()+1)/w,int(y.max()-y.min()+1)/h],frame_contact=contacts,thirds_distance=d,pixels=count)
def depth_binding(d,source,association,n):
    require(d['applied'] is False and d['source_sha256']==source and d['association']==association and d['convention'].startswith('relative_inverse_depth_larger_nearer;') and len(d['frames'])==n,'depth binding')

def depth_relations(dr,i,raster,surfaces):
    relations=[]
    require(dr['frame']==i and dr['raster_sha256']==raster,'depth raster')
    require(dr['map_sha256'] is None or digest(dr['map_sha256']),'depth map digest')
    require(len(dr['objects'])<=32 and len(dr['relations'])<=496,'depth relation budget')
    objs={}
    for o in dr['objects']:
        require(type(o['id'])==int and o['id']>0 and o['id'] not in objs,'duplicate depth identity');objs[o['id']]=o
        if o['state']=='relative_inverse_depth':
            require(digest(dr['map_sha256']) and all(type(o.get(k)) in (int,float) and math.isfinite(o[k]) and 0<=o[k]<=1 for k in ('q10','q90')) and o['q10']<=o['q90'],'depth quantile order')
        if o['id'] in surfaces:
            s=surfaces[o['id']];require(o['mask_sha256']==s['mask_sha256'] and o['measured_index']==s['measured_index'],'depth mask mismatch')
    seen=set()
    for e in dr['relations']:
        a,b=e['a'],e['b'];require(a<b and (a,b) not in seen,'depth pair contract');seen.add((a,b))
        if a not in surfaces or b not in surfaces or a not in objs or b not in objs:continue
        if e['state']!='separated_relative_depth' or e['nearer'] not in (a,b) or not digest(dr['map_sha256']):continue
        near=e['nearer'];far=b if near==a else a
        u,v=objs[near],objs[far]
        require(u['state']==v['state']=='relative_inverse_depth' and all(type(z) in (float,int) and math.isfinite(z) for z in (u['q10'],v['q90'],e['margin'])),'depth evidence')
        gap=u['q10']-v['q90'];require(gap>=.05-1e-12 and abs(gap-e['margin'])<=1e-9,'depth order mismatch')
        relations.append(dict(nearer=near,farther=far,margin=gap))
    return relations

def attach_depth(report,path):
    """Attach only newly arrived depth; never rescan masks or recompute geometry.
    Caller must hold the verified source/report snapshot in memory."""
    t=time.perf_counter();d,dh=read(path);frames=report['frames']
    require(report['applied'] is False and report['depth_report_sha256'] is None,'depth attachment requires unmodified base')
    depth_binding(d,report['source_sha256'],report['association'],len(frames))
    out=[]
    for i,f in enumerate(frames):
        require(f['frame']==i,'depth frame order')
        surfaces={o['id']:o for o in f['measured_objects']}
        require(len(surfaces)==len(f['measured_objects']),'duplicate measured surface')
        out.append(dict(f,relative_depth_relations=depth_relations(d['frames'][i],i,f['raster_sha256'],surfaces)))
    audit=dict(report['audit'],depth_pairs=sum(len(f['relative_depth_relations']) for f in out),depth_attachment_ms=(time.perf_counter()-t)*1000,depth_attachment_reused_surfaces=sum(len(f['measured_objects']) for f in out),depth_attachment_new_descriptor_computations=0)
    return dict(report,frames=out,audit=audit,depth_report_sha256=dh)

def run(bundle,masks,depth=None):
    t=time.perf_counter();p=Path(bundle);m,mh=read(p/'manifest.json');r,rh=read(masks)
    w,h=m['width'],m['height'];hashes=m['raster_sha256'];n=len(hashes)
    require(type(w)==int and type(h)==int and 16<=min(w,h) and max(w,h)<=192 and 1<=n<=120,'raster budget')
    require(digest(m['source_sha256']) and all(digest(x) for x in hashes),'source digest')
    require(r['applied'] is False and all(r[k]==m[k] for k in ('source_sha256','width','height','raster_sha256')) and r['association'] in ('baseline','t08','history','partition_parallel'),'mask binding')
    require(len(r['frames'])==len(r['measured'])==len(m['ranked_regions'])==n,'frame count')
    raw=(p/'frames.rgb')
    require(raw.stat().st_size==n*w*h*3,'raster length')
    d,dh=read(depth) if depth else (None,None)
    if d is not None:
        depth_binding(d,m['source_sha256'],r['association'],n)
    cache=OrderedDict();out=[];audit=dict(descriptor_computations=0,descriptor_reuses=0,measured_surfaces=0,depth_pairs=0,unresolved_masks=0,new_detector_calls=0,new_segmentation_calls=0,new_depth_calls=0)
    with raw.open('rb') as f:
        for i in range(n):
            require(sha(f.read(w*h*3))==hashes[i],'raster digest')
            row,measured=r['frames'][i],r['measured'][i];require(row['frame']==measured['frame']==i,'frame binding')
            require(len(row['items'])<=32 and len(measured['observations'])<=32 and len(m['ranked_regions'][i])<=8,'object budget')
            ids=set();surfaces={};owner=np.zeros(w*h,np.uint8)
            observations=measured['observations'];obs={(o['id'],o.get('detection_index')) for o in observations}
            indices=[o['detection_index'] for o in observations if o.get('detection_index') is not None]
            require(len({o['id'] for o in observations})==len(observations) and len(set(indices))==len(indices) and all(type(j)==int and j>=0 for j in indices),'measured identity partition')
            for x in row['items']:
                id=x['id'];require(type(id)==int and id>0 and id not in ids,'duplicate identity');ids.add(id)
                require(type(x['uncertainty']) in (int,float) and 0<=x['uncertainty']<=1,'uncertainty')
                if x.get('mask_runs') is None:audit['unresolved_masks']+=1;continue
                a=mask(x['mask_runs'],w*h);require(not np.any(a&owner),'overlap ownership');owner|=a
                if x.get('measured_index') is None or (id,x['measured_index']) not in obs or x['uncertainty']>.38 or x['state'] not in ('semantic_anchor','measured_supported_mask_estimate','partial_visible_estimate'):
                    audit['unresolved_masks']+=1;continue
                key=sha(a.tobytes())
                if key in cache:v=cache[key];cache.move_to_end(key);audit['descriptor_reuses']+=1
                else:
                    v=describe(a,w,h);cache[key]=v;audit['descriptor_computations']+=1
                    if len(cache)>64:cache.popitem(last=False)
                if v is None:audit['unresolved_masks']+=1;continue
                surfaces[id]=dict(id=id,measured_index=x['measured_index'],mask_sha256=key,**v)
                audit['measured_surfaces']+=1
            # Original ordering and coordinates retained, no inferred new detection.
            ranked=m['ranked_regions'][i];correlations=[]
            for j,b in enumerate(ranked):
                x,y,bw,bh=bbox(b);hits=[]
                for id,o in surfaces.items():
                    a,c,aw,ch=o['bbox'];inter=max(0,min(x+bw,a+aw)-max(x,a))*max(0,min(y+bh,c+ch)-max(y,c));iou=inter/(bw*bh+aw*ch-inter)
                    if iou>=.1:hits.append(dict(id=id,bbox_iou=iou))
                correlations.append(dict(rank=j+1,bbox=b,matches=sorted(hits,key=lambda v:(-v['bbox_iou'],v['id']))))
            relations=depth_relations(d['frames'][i],i,hashes[i],surfaces) if d is not None else []
            audit['depth_pairs']+=len(relations)
            out.append(dict(frame=i,raster_sha256=hashes[i],original_ranked_regions=ranked,region_correlations=correlations,measured_objects=list(surfaces.values()),relative_depth_relations=relations,unassigned_pixel_fraction=float(1-owner.mean())))
    audit['elapsed_ms']=(time.perf_counter()-t)*1000
    return dict(source_sha256=m['source_sha256'],grid=[w,h],association=r['association'],manifest_sha256=mh,mask_report_sha256=rh,depth_report_sha256=dh,frames=out,audit=audit,applied=False,scope='measured composition descriptors, not subjective aesthetics or automatic reframing')
def main():
    p=argparse.ArgumentParser()
    for k in ('bundle','masks','output'):p.add_argument('--'+k,required=True)
    p.add_argument('--depth');a=p.parse_args();v=run(a.bundle,a.masks,a.depth)
    with open(a.output,'x') as f:json.dump(v,f,allow_nan=False,indent=2)
    print(json.dumps(v['audit'],allow_nan=False))
if __name__=='__main__':main()
