"""Analyze an editor-exported source bundle through existing R21 and native tracker.
No project edits; select an identity and run timeline-track-request then edit-commit.
Requires existing pinned Nano/SAM providers. Association defaults to History for
explicit experimental review; baseline/T08 selectable. No automatic qualification."""
import argparse,json,tempfile
from pathlib import Path
import numpy as np
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,Replay,process,bind_candidates,sam_model,sha
from semantic_masks_r19 import gather,choose,verify_masked
from consolidated_r21 import partition
def main():
 p=argparse.ArgumentParser()
 for k in ('exe','bundle','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
 p.add_argument('--association',choices=['baseline','t08','history','partition_parallel'],default='history')
 p.add_argument('--provider',choices=['historical','requested'],default='historical');p.add_argument('--class-id',type=int,default=0);a=p.parse_args()
 if not 0<=a.class_id<80:raise ValueError('explicit COCO class')
 provider_stats=[]
 root=Path(a.bundle);m=json.loads((root/'manifest.json').read_text());w,h=m['width'],m['height'];n=len(m['raster_sha256'])
 if not (16<=w<=192 and 16<=h<=192 and 1<=n<=120):raise ValueError('bundle budget')
 raw=(root/'frames.rgb').read_bytes()
 if len(raw)!=n*w*h*3:raise ValueError('bundle length')
 planes=[];rows=[];reports=[];det=OrtDetector(a.model,a.sha,threads=2)
 if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
 model=sam_model(a.sam)
 for i,rgb in enumerate(np.frombuffer(raw,np.uint8).reshape(n,h,w,3)):
  d=digest(rgb)
  if d!=m['raster_sha256'][i]:raise ValueError('bundle identity')
  meta=dict(frame=i,analysis_raster_sha256=d,ranked_regions=[dict(bbox=b) for b in m['ranked_regions'][i]]);planes.append((meta,rgb))
  result=det.detect(rgb,d,threshold=.10);reports.append(result)
  rows.append(dict(frame=i,detections=[dict(x,appearance=appearance(rgb,x['bbox']),regions=regional(rgb,x['bbox'])) for x in result['regions'] if x['class_id']==a.class_id]))
 def provider(i,req):
  rgb=planes[i][1]
  if a.provider=='historical':
   r=process(rgb,[],[],Replay(det,rgb,reports[i]),None,{'class_id':a.class_id},model,'balanced')
   provider_stats.append(dict(frame=i,mode='historical',**r['stats']))
   return bind_candidates(r,rows[i]['detections'],w,h)
  # Rust owns scheduling: no extra prompts outside requested identities.
  indices=[v['detection_index'] for v in req]
  if not 1<=len(indices)<=8 or len(set(indices))!=len(indices) or any(not 0<=j<len(rows[i]['detections']) for j in indices):raise ValueError('invalid requested prompt binding')
  prompts=[rows[i]['detections'][j] for j in indices]
  raw,stats=gather(rgb,{'regions':prompts},model,'lazy',max_prompts=len(prompts))
  candidates,_=choose(raw,reports[i]['regions'],a.class_id)
  evidence,stats['masked_ms']=verify_masked(rgb,candidates,det,a.class_id)
  accepted,_=partition(candidates,'balanced',evidence);stats['masked_calls']=int(bool(candidates))
  result=[]
  for q in accepted:
   j=indices[q['prompt']];m=np.ascontiguousarray(q['mask'],dtype=np.uint8)
   result.append((dict(detection_index=j,mask_sha256=digest(m)),m))
  provider_stats.append(dict(frame=i,mode='requested',accepted=len(result),**stats))
  return result
 with tempfile.TemporaryDirectory() as tmp:
  result,_,_=native(str(Path(a.exe).resolve()),m['source_sha256'],planes,rows,provider,Path(tmp),'timeline',exact_reuse=True,exact_hold=True,association=a.association)
  result['provider_audit']=dict(mode=a.provider,class_id=a.class_id,frames=provider_stats)
  with open(a.output,'x') as f:json.dump(result,f,allow_nan=False)
 print(json.dumps(dict(frames=n,association=a.association,identities=sorted({x['id'] for f in result['frames'] for x in f['items']}),audit=result['audit'],applied=False)))
if __name__=='__main__':main()
