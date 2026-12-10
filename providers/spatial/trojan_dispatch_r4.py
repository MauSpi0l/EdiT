"""TROJAN R4: bounded sequence-level dispatch, explicit authorization, no
downloads, no shell commands, no automatic journal mutation.
Reuses combined recognition/masks and existing depth/projective adapters.
"""
import argparse,hashlib,json,subprocess,sys,time,math
from pathlib import Path
from scene_composition_r1 import read,require,digest,run as correlate,attach_depth
from scene_composition_r3 import validate_intent,develop_prepared,geometry_rows,av_rows
from focus_rank_r4 import compare

ROOT=Path(__file__).resolve().parents[1]
STAGES=('recognition_masks','depth','geometry')
def filehash(p):
    h=hashlib.sha256()
    with Path(p).open('rb') as f:
        for b in iter(lambda:f.read(1024*1024),b''):h.update(b)
    return h.hexdigest()
def resolve_file(p):
    p=Path(p).resolve();require(p.is_file(),'local file required');return p
def write_new(p,v):
    with Path(p).open('x',encoding='utf8') as f:json.dump(v,f,allow_nan=False,indent=2)
def checked_run(args):
    subprocess.run([str(x) for x in args],check=True,timeout=1800)
def bundle_contract(b):
    m,h=read(b/'manifest.json',2*1024*1024);w,hh=m['width'],m['height'];n=len(m['raster_sha256'])
    require(type(w)==type(hh)==int and 16<=min(w,hh)<=max(w,hh)<=192 and 1<=n<=120 and digest(m['source_sha256']) and len(m['ranked_regions'])==n,'bundle contract')
    raw=b/'frames.rgb';size=w*hh*3;require(raw.stat().st_size==size*n,'bundle size')
    with raw.open('rb') as f:
        for key in m['raster_sha256']:require(digest(key) and hashlib.sha256(f.read(size)).hexdigest()==key,'raster identity')
    return m,h
def exact_config(cfg,keys):
    require(isinstance(cfg,dict) and set(cfg)==set(keys),'provider configuration schema')
def run(bundle,intent,config,out,runner=checked_run):
    b=Path(bundle).resolve();out=Path(out).resolve();require(not out.exists(),'new output directory required')
    m,mh=bundle_contract(b);n=len(m['raster_sha256']);validate_intent(intent,n)
    exact_config(config,('exe','authorize','sequence_budget','association','imports','tracking','depth','geometry','av'))
    require(config['association'] in ('baseline','t08','history','partition_parallel'),'association')
    authorized=config['authorize'];budget=config['sequence_budget']
    require(isinstance(authorized,list) and len(set(authorized))==len(authorized) and set(authorized)<=set(STAGES),'authorization')
    require(type(budget)==int and 0<=budget<=3,'sequence execution budget')
    require(isinstance(config['imports'],dict) and set(config['imports'])<=set(STAGES),'import schema')
    exe=resolve_file(config['exe']);exe_hash=filehash(exe)
    imports={k:resolve_file(v) for k,v in config['imports'].items()}
    input_hashes={k:filehash(v) for k,v in imports.items()}
    # Inputs may not be overwritten. Execute exclusively inside fresh output.
    out.mkdir(parents=False);audit=[];used=0
    demanded=set(intent['demand']);need=bool(demanded) or bool(intent['roles'])
    def dispatch(stage,args,requested,eligible=True):
        nonlocal used
        if stage in imports:
            audit.append(dict(stage=stage,state='imported',sha256=input_hashes[stage]));return imports[stage]
        if not requested or not eligible:
            audit.append(dict(stage=stage,state='not_requested' if not requested else 'blocked_no_measured_surface'));return None
        if stage not in authorized or used>=budget:
            audit.append(dict(stage=stage,state='deferred_authorization' if stage not in authorized else 'deferred_budget'));return None
        path=out/(stage+'.json');used+=1;t=time.perf_counter()
        runner([*args,'--output',str(path)])
        require(path.is_file(),'provider returned no receipt')
        audit.append(dict(stage=stage,state='executed',sha256=filehash(path),wall_ms=(time.perf_counter()-t)*1000));return path
    track=config['tracking'];args=[]
    if 'recognition_masks' not in imports and 'recognition_masks' in authorized and need and budget:
        exact_config(track,('model','sha','sam','sam_sha','class_id','provider'))
        require(type(track['class_id'])==int and 0<=track['class_id']<80 and track['provider'] in ('historical','context_safe'),'tracking config')
        for p,key in [('model','sha'),('sam','sam_sha')]:require(digest(track[key]) and filehash(resolve_file(track[p]))==track[key],'tracking model identity')
        args=[sys.executable,ROOT/'tracking/timeline_track.py','--exe',exe,'--bundle',b,'--model',resolve_file(track['model']),'--sha',track['sha'],'--sam',resolve_file(track['sam']),'--sam-sha',track['sam_sha'],'--association',config['association'],'--class-id',track['class_id'],'--provider',track['provider'],'--cuts',*intent['cuts']]
    masks=dispatch('recognition_masks',args,need)
    if masks is None:
        result=dict(applied=False,source_sha256=m['source_sha256'],manifest_sha256=mh,dispatch=audit,sequence_executions=used,state='blocked_masks')
        write_new(out/'receipt.json',result);return result
    r=correlate(b,masks,imports.get('depth'));require(r['association']==config['association'],'association binding')
    mask_receipt,mask_hash=read(masks)
    recorded_cuts=mask_receipt.get('provider_audit',{}).get('explicit_cuts')
    require(mask_hash==r['mask_report_sha256'] and (recorded_cuts==sorted(intent['cuts']) or recorded_cuts is None and not intent['cuts']),'tracking cut receipt mismatch')
    mh_mask=r['mask_report_sha256'];require(mh_mask==next(x['sha256'] for x in audit if x['stage']=='recognition_masks'),'mask receipt changed');has_surface=any(f['measured_objects'] for f in r['frames'])
    dep=config['depth'];args=[]
    if 'depth' not in imports and 'depth' in demanded and has_surface and 'depth' in authorized and used<budget:
        exact_config(dep,('repo','revision','weights','sha'))
        require(isinstance(dep['revision'],str) and len(dep['revision'])==40 and all(c in '0123456789abcdef' for c in dep['revision']) and digest(dep['sha']) and filehash(resolve_file(dep['weights']))==dep['sha'],'depth model identity')
        root=Path(dep['repo']).resolve();require(root.is_dir(),'depth repo')
        args=[sys.executable,ROOT/'tracking/scene_depth_r1.py','--exe',exe,'--bundle',b,'--mask-report',masks,'--repo',root,'--revision',dep['revision'],'--weights',resolve_file(dep['weights']),'--sha',dep['sha'],'--input-size',350,'--temporal','--cuts',*intent['cuts']]
    depth=dispatch('depth',args,'depth' in demanded,has_surface)
    if depth is not None and depth!=imports.get('depth'):r=attach_depth(r,depth)
    g=config['geometry'];args=[]
    if 'geometry' not in imports and 'geometry' in demanded and has_surface and 'geometry' in authorized and used<budget:
        exact_config(g,('track','anchor','corners'))
        require(type(g['track'])==int and g['track']>0 and type(g['anchor'])==int and 0<=g['anchor']<n and len(g['corners'])==8 and all(type(x) in (int,float) and math.isfinite(x) for x in g['corners']),'geometry anchor')
        args=[sys.executable,ROOT/'tracking/scene_projective_r3.py','--bundle',b,'--mask-report',masks,'--track',g['track'],'--anchor',g['anchor'],'--corners',*g['corners'],'--cuts',*intent['cuts']]
    geo=dispatch('geometry',args,'geometry' in demanded,has_surface)
    if geo is not None:geometry_rows(read(geo)[0],r,intent['cuts'])
    av=resolve_file(config['av']) if config['av'] else None
    if av:av_rows(read(av)[0],r)
    require(bundle_contract(b)[1]==mh and filehash(masks)==mh_mask and filehash(exe)==exe_hash and all(filehash(v)==input_hashes[k] for k,v in imports.items()),'source or imported evidence changed')
    # Provider receipts are verified again inside R3. Do not spend its frame
    # request budget after actual sequence dispatch; defer unresolved requests.
    effective=dict(intent,provider_budget=0,provider_configs={k:hashlib.sha256(json.dumps([k,exe_hash,config['association'],[(x['stage'],x.get('sha256'),x['state']) for x in audit if x['stage']==({'recognition':'recognition_masks','masks':'recognition_masks'}.get(k,k))]],sort_keys=True).encode()).hexdigest() for k in intent['provider_configs']})
    review=develop_prepared(r,masks,effective,depth,geo,av)
    primary=next(x['id'] for x in intent['roles'] if x['role']=='primary')
    review=compare(review,primary)
    require(review['manifest_sha256']==mh and review['mask_report_sha256']==mh_mask,'review source changed')
    require(bundle_contract(b)[1]==mh and filehash(masks)==mh_mask,'source changed during review')
    for stage,path,key in [('depth',depth,'depth_report_sha256'),('geometry',geo,'geometry_report_sha256')]:
        if path is not None:require(filehash(path)==review[key] and filehash(path)==next(x['sha256'] for x in audit if x['stage']==stage),'provider receipt changed')
    write_new(out/'review.json',review)
    result=dict(applied=False,state='review_ready',source_sha256=m['source_sha256'],manifest_sha256=mh,executable_sha256=exe_hash,dispatch=audit,sequence_executions=used,sequence_budget=budget,review_sha256=filehash(out/'review.json'),focus=review['focus_audit'],narrative=review['narrative_audit'],scope='sequence invocations, not internal inference count; local explicit authorization; no project edits')
    write_new(out/'receipt.json',result);return result

def main():
    p=argparse.ArgumentParser()
    for k in ('bundle','intent','config','output'):p.add_argument('--'+k,required=True)
    a=p.parse_args();v=run(a.bundle,read(a.intent,65536)[0],read(a.config,65536)[0],a.output);print(json.dumps(v,allow_nan=False))
if __name__=='__main__':main()
