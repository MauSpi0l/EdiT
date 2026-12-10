"""TROJAN R3 provider planning contract. Import results, do not impersonate
providers or execute inference. One job per source/frame/stage/config/parents.
No cross-frame reuse of association, temporal masks or poses.
"""
from trojan_evidence import evidence_key
from scene_composition_r1 import require,digest

DEPS={'recognition':(), 'masks':('recognition',), 'depth':('masks',), 'geometry':('masks',)}
ORDER=tuple(DEPS)

class ProviderPlan:
    def __init__(self,source,grid,association,budget,configs):
        require(digest(source) and type(budget)==int and 0<=budget<=480,'provider budget')
        require(len(grid)==2 and all(type(x)==int and 16<=x<=192 for x in grid),'provider grid')
        require(set(configs)==set(ORDER) and all(digest(v) for v in configs.values()),'provider config digests')
        self.source=source;self.grid=grid;self.association=association;self.budget=budget;self.configs=configs.copy()
        self.jobs={};self.receipts={};self.used=0
    def frame(self,index,raster,available,demand,identity_context):
        require(type(index)==int and 0<=index<120 and digest(raster) and digest(identity_context),'provider frame')
        require(set(available)<=set(ORDER) and set(demand)<=set(ORDER),'provider stages')
        required=set(demand)
        for s in reversed(ORDER):
            if s in required:required.update(DEPS[s])
        rows={}
        for stage in ORDER:
            parents=[rows[p].get('receipt') for p in DEPS[stage]]
            bound=dict(source=self.source,grid=self.grid,association=self.association,frame=index,raster=raster,identity_context=identity_context,config=self.configs[stage],parents=parents)
            key=evidence_key(stage,'provider-contract-v1',bound)
            if stage in available:
                require(all(parents),'available evidence without parent')
                payload=available[stage];require(isinstance(payload,dict) and digest(payload.get('report_sha256')),'provider receipt')
                receipt=evidence_key(stage,'imported-v1',[key,payload])
                require(key not in self.receipts or self.receipts[key]==receipt,'conflicting provider receipt')
                self.receipts[key]=receipt
                rows[stage]=dict(state='imported',job=key,receipt=receipt,parents=parents,evidence=payload)
            elif stage not in required:rows[stage]=dict(state='not_requested',job=key,parents=parents)
            elif not all(parents):rows[stage]=dict(state='blocked_dependency',job=key,parents=parents)
            elif stage in ('depth','geometry') and rows['masks'].get('evidence',{}).get('count')==0:rows[stage]=dict(state='blocked_no_measured_surface',job=key,parents=parents)
            elif key in self.jobs:rows[stage]=dict(state=self.jobs[key],job=key,parents=parents,reused_request=True)
            elif self.used>=self.budget:rows[stage]=dict(state='deferred_budget',job=key,parents=parents)
            else:
                self.used+=1;self.jobs[key]='provider_requested';rows[stage]=dict(state='provider_requested',job=key,parents=parents,inputs=bound)
        return rows
