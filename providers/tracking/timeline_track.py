"""Analyze an editor-exported source bundle through existing R21 and native tracker.
No project edits; select an identity and run timeline-track-request then edit-commit.
Requires existing pinned Nano/SAM providers. Association defaults to History for
explicit experimental review; baseline/T08 selectable. No automatic qualification."""
import argparse,json,tempfile
from pathlib import Path
import numpy as np
from mask_t10_bench import native,digest,OrtDetector,appearance,regional,Replay,process,bind_candidates,sam_model,sha,requested_candidates,ContextSafeProvider
def main():
 p=argparse.ArgumentParser()
 for k in ('exe','bundle','model','sha','sam','sam-sha','output'):p.add_argument('--'+k,required=True)
 p.add_argument('--association',choices=['baseline','t08','history','partition_parallel'],default='history')
 p.add_argument('--provider',choices=['historical','requested','context_fallback','context_safe'],default='context_safe');p.add_argument('--class-id',type=int,default=0);p.add_argument('--quality',action='store_true');a=p.parse_args()
 if not 0<=a.class_id<80:raise ValueError('explicit COCO class')
 provider_stats=[]
 root=Path(a.bundle);m=json.loads((root/'manifest.json').read_text());w,h=m['width'],m['height'];n=len(m['raster_sha256'])
 if not (16<=w<=192 and 16<=h<=192 and 1<=n<=120):raise ValueError('bundle budget')
 raw=(root/'frames.rgb').read_bytes()
 if len(raw)!=n*w*h*3:raise ValueError('bundle length')
 planes=[];rows=[];reports=[];det=OrtDetector(a.model,a.sha,threads=2)
 if sha(a.sam)!=a.sam_sha:raise ValueError('SAM identity')
 model=sam_model(a.sam);safe=ContextSafeProvider(det,model,a.class_id)
 for i,rgb in enumerate(np.frombuffer(raw,np.uint8).reshape(n,h,w,3)):
  d=digest(rgb)
  if d!=m['raster_sha256'][i]:raise ValueError('bundle identity')
  meta=dict(frame=i,analysis_raster_sha256=d,ranked_regions=[dict(bbox=b) for b in m['ranked_regions'][i]]);planes.append((meta,rgb))
  result=det.detect(rgb,d,threshold=.10);reports.append(result)
  rows.append(dict(frame=i,detections=[dict(x,appearance=appearance(rgb,x['bbox']),regions=regional(rgb,x['bbox'])) for x in result['regions'] if x['class_id']==a.class_id]))
 def provider(i,req):
  rgb=planes[i][1]
  if a.provider=='context_safe':
   result,stats=safe.get(rgb,req,rows[i]['detections'],reports[i]);provider_stats.append(dict(frame=i,mode='context_safe',**stats));return result
  if a.provider=='historical':
   r=process(rgb,[],[],Replay(det,rgb,reports[i]),None,{'class_id':a.class_id},model,'balanced')
   provider_stats.append(dict(frame=i,mode='historical',**r['stats']))
   return bind_candidates(r,rows[i]['detections'],w,h)
  result,stats=requested_candidates(rgb,req,rows[i]['detections'],reports[i]['regions'],det,model,a.class_id)
  provider_stats.append(dict(frame=i,mode='requested',**stats))
  if a.provider=='context_fallback' and len(result)<len(req):
   # Union-masked verification is context-dependent; restore the historical
   # full-context decision rather than lower thresholds or fabricate masks.
   r=process(rgb,[],[],Replay(det,rgb,reports[i]),None,{'class_id':a.class_id},model,'balanced')
   provider_stats.append(dict(frame=i,mode='context_fallback',**r['stats']))
   return bind_candidates(r,rows[i]['detections'],w,h)
  return result
 with tempfile.TemporaryDirectory() as tmp:
  result,_,_=native(str(Path(a.exe).resolve()),m['source_sha256'],planes,rows,provider,Path(tmp),'timeline',exact_reuse=True,exact_hold=True,association=a.association,quality=a.quality)
  result['provider_audit']=dict(mode=a.provider,class_id=a.class_id,frames=provider_stats)
  with open(a.output,'x') as f:json.dump(result,f,allow_nan=False)
 print(json.dumps(dict(frames=n,association=a.association,identities=sorted({x['id'] for f in result['frames'] for x in f['items']}),audit=result['audit'],applied=False)))
if __name__=='__main__':main()
