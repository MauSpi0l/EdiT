"""Fail-closed release qualification; no automatic selection or promotion.
Metrics in fractions, timing in ms. Historical six clips are regression
data, not an unseen holdout. Only the declared candidate may qualify."""
import argparse,json,math
from pathlib import Path
FLOORS={
'MOT17-02-FRCNN':(.4574697271855771,.5016393442622951),
'MOT17-05-FRCNN':(.4276448854790137,.5230110595790225),
'MOT17-04-FRCNN':(.6128988293070696,.6758760534820354),
'MOT17-10-FRCNN':(.4565136277886441,.524929685502429),
'MOT17-13-FRCNN':(.4521627472562474,.506082235850005),
'MOT17-09-FRCNN':(.5074,.6017)}
def finite(v):return isinstance(v,(int,float)) and not isinstance(v,bool) and math.isfinite(v)
def qualify(mot,mask,candidate):
    checks={}
    def add(k,ok,observed,required):checks[k]=dict(pass_=bool(ok),observed=observed,required=required)
    add('metric_parity',mot.get('metric_parity') is True,mot.get('metric_parity'),True)
    seq=mot.get('sequences',{});add('six_sequences',set(seq)==set(FLOORS),sorted(seq),sorted(FLOORS))
    for name,(h,i) in FLOORS.items():
        p=seq.get(name,{}).get('profiles',{}).get(candidate,{})
        for k,floor in [('hota',h),('idf1',i)]:
            v=p.get(k);strict=name=='MOT17-09-FRCNN'
            add(name+'_'+k,finite(v) and (v>floor if strict else v>=floor-1e-9),v,('>' if strict else '>=')+str(floor))
    r=mask.get('real',{});pairs=r.get('pairs',[])
    add('paired_runs',len(pairs)>=2,len(pairs),'>=2')
    for i,p in enumerate(pairs):
        f=p['full'];a=p['adaptive'];g=p['agreement'];n=g['reference'];prefix=f'pair_{i}_'
        add(prefix+'mask_metric_parity',bool(p.get('native_metric')) and all(finite(p['native_metric'].get(k)) and abs(p['native_metric'][k]-v)<=1e-12 for k,v in g.items()),bool(p.get('native_metric')),True)
        add(prefix+'same_raster',f['source_sha256']==a['source_sha256'] and f['pixel_sha256']==a['pixel_sha256'],len(f['pixel_sha256']),'identical')
        add(prefix+'coverage',n>0 and g['returned']/n>=.98,g['returned']/max(1,n),'>=0.98')
        add(prefix+'penalized_iou',g['coverage_penalized_iou']>=.98,g['coverage_penalized_iou'],'>=0.98')
        add(prefix+'extra_masks',g['extra_without_reference']==0,g['extra_without_reference'],0)
        add(prefix+'embeddings',f['embeddings']>0 and a['embeddings']<=.8*f['embeddings'],[a['embeddings'],f['embeddings']],'>=20% reduction')
        add(prefix+'wall',finite(f['wall_ms']) and finite(a['wall_ms']) and f['wall_ms']>0 and 0<a['wall_ms']<=.8*f['wall_ms'],[a['wall_ms'],f['wall_ms']],'>=20% reduction')
    add('exact_reuse_parity',mask.get('exact_reuse',{}).get('mask_parity') is True,mask.get('exact_reuse',{}).get('mask_parity'),True)
    e=mask.get('exact_reuse',{});add('exact_hold_controls',e.get('cut_reset') is True and e.get('changed_raster_refresh') is True and e.get('hold',{}).get('provider_calls')==1,e.get('hold',{}).get('provider_calls'),1)
    return dict(candidate=candidate,checks=checks,passed=all(v['pass_'] for v in checks.values()),scope='engineering qualification of historical association and warm mask pipeline; not full editor or independent GT mask certification; no main merge')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--mot',type=Path,required=True);p.add_argument('--mask',type=Path,required=True);p.add_argument('--candidate',choices=['temporal','local','global','conservative'],default='temporal');p.add_argument('--output',type=Path,required=True);p.add_argument('--require-pass',action='store_true');a=p.parse_args()
    r=qualify(json.loads(a.mot.read_text()),json.loads(a.mask.read_text()),a.candidate);a.output.write_text(json.dumps(r,indent=2,allow_nan=False));print(json.dumps(r));assert not a.require_pass or r['passed'],'qualification blocked'
