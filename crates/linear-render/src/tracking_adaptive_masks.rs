//! T10 adaptive mask scheduler. Native decision loop with synchronous
//! provider callback only when evidence warrants an embedding.
use crate::{multi_tracking as m,tracking_sandwich as s,tracking_masks::{hash,valid,iou,geometry,runs},surface_tracking::Anchor};
use serde::{Deserialize,Serialize};
use std::{collections::{BTreeMap,BTreeSet},io::{Read,BufRead,Write},time::Instant};
#[derive(Deserialize)]pub struct Frame{pub frame:u64,pub pixel_sha256:String,#[serde(default)]pub proposals:Vec<m::Box4>}
#[derive(Deserialize)]pub struct Request{pub tracking:m::Request,pub width:usize,pub height:usize,pub frames:Vec<Frame>,#[serde(default)]pub exact_reuse:bool,#[serde(default)]pub exact_hold:bool,#[serde(default)]pub association:Option<String>,#[serde(default)]pub quality:bool,#[serde(default)]pub recent_surface:bool}
#[derive(Deserialize)]struct Candidate{detection_index:usize,mask_sha256:String}
#[derive(Deserialize)]struct Reply{frame:u64,masks:Vec<Candidate>}
#[derive(Serialize)]pub struct Refresh{pub detection_index:usize,pub id:u64,pub uncertainty:f64,pub reason:&'static str}
#[derive(Serialize)]pub struct Item{pub id:u64,pub state:&'static str,pub anchor_frame:u64,pub bbox:Option<m::Box4>,pub mask_runs:Option<Vec<[usize;2]>>,pub model:&'static str,pub uncertainty:f64,pub measured_index:Option<usize>}
#[derive(Serialize)]pub struct FrameOut{pub frame:u64,pub requested:Vec<Refresh>,pub items:Vec<Item>}
#[derive(Default,Serialize)]pub struct Audit{pub exact_holds:usize,pub exact_reuses:usize,pub provider_calls:usize,pub requested:usize,pub bound:usize,pub rejected:usize,pub propagated:usize,pub deformable:usize,pub partial_visible:usize,pub missing_measurement:usize,pub refresh_unresolved:usize,pub deferred:usize,pub semantic_conflicts:usize,pub patch_tests:u64,pub native_ms:f64,pub provider_ms:f64,pub recent_attempts:usize,pub recent_accepted:usize,pub recent_rejected:usize}
#[derive(Serialize)]pub struct Report{pub source_sha256:String,pub association:String,pub width:usize,pub height:usize,pub raster_sha256:Vec<String>,pub measured:Vec<s::Row>,pub frames:Vec<FrameOut>,pub audit:Audit,#[serde(skip_serializing_if="Option::is_none")]pub quality:Option<QualityAudit>,pub applied:bool}
struct Seed{at:u64,anchor:Anchor,boxx:m::Box4,pixel_sha256:String,mask:Vec<u8>,detector_box:m::Box4,exact_until:u64}
/// A short-range witness is never a new semantic seed. It can bridge one
/// missed refresh, with two independent directions and current measurement.
struct Recent {frame:u64,semantic_at:u64,gray:Vec<u8>,mask:Vec<u8>}
fn recent_witness(recent:&Recent,gray:&[u8],w:usize,h:usize,b:m::Box4,others:&[m::Box4],audit:&mut Audit)->Result<Option<(Vec<u8>,m::Box4)>,String>{
 audit.recent_attempts+=1;
 let (f,_)=Anchor::prepare_dense(&recent.gray,&recent.mask,w,h)?.propagate_adaptive(gray,12)?;
 audit.patch_tests+=f.tested_patches;
 let strong=|p:&crate::surface_tracking::Surface|p.selected>=6&&p.points.len()>=6&&p.points.len()*100>=80*p.selected&&p.inliers>=6&&p.points.iter().map(|v|v.error).sum::<f64>()/p.points.len()as f64<=5.;
 let result=(||->Result<Option<(Vec<u8>,m::Box4)>,String>{
 if !strong(&f){return Ok(None)}let Some(mask)=f.mask else{return Ok(None)};
 let Some((bb,inside))=geometry(&mask,w,h,b)else{return Ok(None)};
 if inside<0.90||iou(bb,b)<0.80||others.iter().any(|&x|iou(bb,x)>=0.35){return Ok(None)}
 let (back,_)=Anchor::prepare_dense(gray,&mask,w,h)?.propagate_adaptive(&recent.gray,12)?;
 audit.patch_tests+=back.tested_patches;
 if !strong(&back)||back.mask.as_ref().is_none_or(|m|mask_iou(m,&recent.mask)<0.95){return Ok(None)}
 Ok(Some((mask,bb)))
 })()?;
 if result.is_some(){audit.recent_accepted+=1}else{audit.recent_rejected+=1}Ok(result)
}
fn contains(b:m::Box4,x:f64,y:f64)->bool{x>=b[0]&&x<b[0]+b[2]&&y>=b[1]&&y<b[1]+b[3]}
/// Only remove pixels outside the measured target that are explained by
/// another measured box. This is a visible hypothesis, not inferred depth.
fn visible(mask:&mut[u8],w:usize,h:usize,b:m::Box4,others:&[m::Box4])->bool{
 let total=mask.iter().filter(|&&v|v!=0).count();let(mut outside,mut explained)=(0,0);
 for(i,&v)in mask.iter().enumerate(){if v==0{continue}let x=(i%w)as f64/w as f64+0.5/w as f64;let y=(i/w)as f64/h as f64+0.5/h as f64;
 if !contains(b,x,y){outside+=1;if others.iter().any(|&q|contains(q,x,y)){explained+=1}}}
 if outside*100<20*total||outside*100>70*total||explained*100<65*outside{return false}
 for(i,v)in mask.iter_mut().enumerate(){let x=(i%w)as f64/w as f64+0.5/w as f64;let y=(i/w)as f64/h as f64+0.5/h as f64;if !contains(b,x,y)&&others.iter().any(|&q|contains(q,x,y)){*v=0}}
 true
}
fn read_reply(input:&mut impl BufRead,frame:u64,n:usize)->Result<Vec<(Candidate,Vec<u8>)>,String>{
 let mut line=vec![];let read=(&mut *input).take(32769).read_until(b'\n',&mut line).map_err(|e|e.to_string())?;
 if read==0||read>32768||line.last()!=Some(&b'\n'){return Err("provider response budget".into())}
 let r:Reply=serde_json::from_slice(&line).map_err(|e|e.to_string())?;
 if r.frame!=frame||r.masks.len()>8{return Err("provider frame/count".into())}
 let mut out=vec![];for c in r.masks{let mut mask=vec![0;n];input.read_exact(&mut mask).map_err(|e|e.to_string())?;if hash(&mask)!=c.mask_sha256||mask.iter().any(|&v|v>1){return Err("provider mask identity".into())}out.push((c,mask))}Ok(out)
}
/// Shared mask association contract. The parallel R8 profile is published
/// under partition_panel, not its CLI execution alias.
pub fn association_profile(mode:&str)->Option<&'static str>{match mode{"baseline"=>Some("baseline"),"t08"=>Some("t08"),"history"=>Some("history"),"partition_parallel"=>Some("partition_panel"),_=>None}}
pub fn run(q:&Request,mut packed:impl Read,mut input:impl BufRead,mut output:impl Write)->Result<Report,String>{
 let start=Instant::now();let(w,h)=(q.width,q.height);if !(16..=192).contains(&w)||!(16..=192).contains(&h)||q.frames.is_empty()||q.frames.len()>120||q.frames.len()!=q.tracking.frames.len(){return Err("adaptive budget".into())}
 // Explicit opt-in R8 connector; never automatically replace existing IDs.
 let association=q.association.as_deref().unwrap_or("baseline");let profile=association_profile(association).ok_or("unsupported association")?;
 let measured=s::run_selected(&q.tracking,association)?.profiles.remove(profile).ok_or("missing association profile")?.frames;
 let(mut anchors,mut audit,mut out)=(BTreeMap::<u64,Seed>::new(),Audit::default(),vec![]);let mut last=None;let mut rgb=vec![0;w*h*3];let mut budget=0usize;let mut deferred_age=BTreeMap::<u64,usize>::new();let mut rasters=Vec::new();let mut recent=BTreeMap::<u64,Recent>::new();
 for(k,f)in q.frames.iter().enumerate(){
 let tf=&q.tracking.frames[k];if f.frame!=tf.frame||f.proposals.len()>32||f.proposals.iter().any(|&b|!valid(b)){return Err("frame contract".into())}
 if tf.cut||tf.flow_supported||last.is_some_and(|v|f.frame-v!=1){anchors.clear();deferred_age.clear();recent.clear()}last=Some(f.frame);
 packed.read_exact(&mut rgb).map_err(|e|e.to_string())?;if hash(&rgb)!=f.pixel_sha256{return Err("raster identity".into())}if q.quality{rasters.push(rgb.clone());}
 let can_hold=|id:u64,a:&Seed|q.exact_reuse&&q.exact_hold&&a.pixel_sha256==f.pixel_sha256&&a.exact_until.checked_add(1)==Some(f.frame)&&measured[k].observations.iter().any(|o|o.id==id&&o.bbox==a.detector_box&&o.confidence.unwrap_or(0.)>=0.50&&o.detection_index.is_some());
 anchors.retain(|id,a|f.frame-a.at<=6||can_hold(*id,a));
 let gray:Vec<_>=rgb.chunks_exact(3).map(|p|((77*p[0]as u32+150*p[1]as u32+29*p[2]as u32+128)>>8)as u8).collect();
 let mut items=BTreeMap::<u64,Item>::new();let mut requested=vec![];
 for(&id,a)in &anchors{
 let o=measured[k].observations.iter().find(|x|x.id==id);let age=f.frame-a.at;
 let hold=can_hold(id,a);let exact=q.exact_reuse&&a.pixel_sha256==f.pixel_sha256;
 if exact{audit.exact_reuses+=1;}
 let (p,model)=if exact{(crate::surface_tracking::Surface{points:vec![],selected:0,inliers:0,transform:None,mask:Some(a.mask.clone()),state:"propagated_estimate",tested_patches:0},"exact_raster")}else{a.anchor.propagate_adaptive(&gray,12)?};audit.patch_tests+=p.tested_patches;
 let mut item=Item{id,state:"refresh_required",anchor_frame:a.at,bbox:None,mask_runs:None,model,uncertainty:1.,measured_index:o.and_then(|x|x.detection_index)};
 if let Some(mut mask)=p.mask{if let Some((mut b,_))=geometry(&mask,w,h,a.boxx){
 let others:Vec<_>=measured[k].observations.iter().filter(|x|x.id!=id&&x.confidence.unwrap_or(0.)>=0.5).map(|x|x.bbox).collect();
 let mut partial=false;
 if let Some(x)=o{if iou(x.bbox,b)<0.65&&visible(&mut mask,w,h,x.bbox,&others){if let Some((z,_))=geometry(&mask,w,h,x.bbox){b=z;partial=true}}}
 let support=if let Some(x)=o{iou(x.bbox,b)}else{f.proposals.iter().map(|&z|iou(z,b)).fold(0.,f64::max)};
 let ratio=if exact{1.}else{p.points.len()as f64/p.selected.max(1)as f64};
 let err=p.points.iter().map(|v|v.error).sum::<f64>()/p.points.len().max(1)as f64;
 let u=(0.35*(1.-ratio)+0.40*(1.-support)+0.15*(err/15.).min(1.)+if hold{0.}else{0.10*age as f64/6.}).clamp(0.,1.);
 item.uncertainty=u;
 let conflict=others.iter().any(|&z|iou(z,b)>=0.5);
 if !conflict&&support>=if o.is_some(){0.50}else{0.45}&&u<=0.38&&(age<6||hold){
 item.state=if partial{"partial_visible_estimate"}else if o.is_some(){"measured_supported_mask_estimate"}else{"spatial_supported_mask_estimate"};
 item.bbox=Some(b);item.mask_runs=Some(runs(&mask));
 }
 }}
 // Only a prior directly measured, non-partial surface is eligible. A
 // recovered witness is never chained, and cannot extend semantic age.
 if q.recent_surface&&age<6&&!exact&&(item.mask_runs.is_none()||item.uncertainty>0.30){
 if let (Some(z),Some(o))=(recent.get(&id),o){if z.frame.checked_add(1)==Some(f.frame)&&z.semantic_at==a.at&&o.detection_index.is_some()&&o.confidence.unwrap_or(0.)>=0.50{
 let others:Vec<_>=measured[k].observations.iter().filter(|x|x.id!=id).map(|x|x.bbox).collect();
 if let Some((mask,b))=recent_witness(z,&gray,w,h,o.bbox,&others,&mut audit)?{item.state="measured_supported_mask_estimate";item.model="recent_bidirectional_witness";item.bbox=Some(b);item.mask_runs=Some(runs(&mask));item.uncertainty=0.30;}
 }} }
 items.insert(id,item);
 }
 // Detect cross-mask conflict before scheduling refresh, not afterward.
 let mut owner=vec![0u64;w*h];let mut conflict=BTreeSet::new();
 for x in items.values(){if let Some(rs)=&x.mask_runs{for &[s,n] in rs{for v in &mut owner[s..s+n]{if *v!=0&&*v!=x.id{conflict.insert(*v);conflict.insert(x.id);}else{*v=x.id}}}}}
 for id in conflict{if let Some(x)=items.get_mut(&id){x.state="refresh_required";x.mask_runs=None;x.bbox=None;x.uncertainty=1.;}}
 for o in &measured[k].observations{let Some(j)=o.detection_index else{continue};if tf.flow_supported||tf.detections[j].confidence<0.25{continue}
 let (u,reason)=match items.get(&o.id){None=>(1.,"new_or_expired"),Some(x) if x.mask_runs.is_none()=>(x.uncertainty.max(0.5),"insufficient_evidence"),Some(x) if x.uncertainty>0.30=>(x.uncertainty,"uncertain"),_=>continue};
 requested.push(Refresh{detection_index:j,id:o.id,uncertainty:u,reason});
 }
 let active:BTreeSet<_>=requested.iter().map(|r|r.id).collect();deferred_age.retain(|id,_|active.contains(id));
 requested.sort_by(|a,b|deferred_age.get(&b.id).unwrap_or(&0).cmp(deferred_age.get(&a.id).unwrap_or(&0)).then(b.uncertainty.total_cmp(&a.uncertainty)).then(a.id.cmp(&b.id)));
 let deferred=requested.split_off(requested.len().min(8));audit.deferred+=deferred.len();for r in &deferred{*deferred_age.entry(r.id).or_default()+=1}for r in &requested{deferred_age.remove(&r.id);}
 if !requested.is_empty(){
 audit.provider_calls+=1;audit.requested+=requested.len();let t=Instant::now();
 serde_json::to_writer(&mut output,&serde_json::json!({"frame":f.frame,"requested":requested})).map_err(|e|e.to_string())?;output.write_all(b"\n").and_then(|_|output.flush()).map_err(|e|e.to_string())?;
 let candidates=read_reply(&mut input,f.frame,w*h)?;audit.provider_ms+=t.elapsed().as_secs_f64()*1000.;
 let mut seen=BTreeSet::new();
 for(c,mask)in candidates{
 if !seen.insert(c.detection_index){return Err("duplicate candidate".into())}
 if !requested.iter().any(|v|v.detection_index==c.detection_index){return Err("unsolicited provider candidate".into())}
 let d=tf.detections.get(c.detection_index).ok_or("detector index")?;
 let Some(o)=measured[k].observations.iter().find(|x|x.detection_index==Some(c.detection_index))else{audit.rejected+=1;continue};
 let Some((b,inside))=geometry(&mask,w,h,d.bbox)else{audit.rejected+=1;continue};
 if d.confidence<0.25||inside<0.80||iou(b,d.bbox)<0.50||(!anchors.contains_key(&o.id)&&anchors.len()>=8){audit.rejected+=1;continue}
 anchors.insert(o.id,Seed{at:f.frame,anchor:Anchor::prepare_dense(&gray,&mask,w,h)?,boxx:b,pixel_sha256:f.pixel_sha256.clone(),mask:if q.exact_reuse{mask.clone()}else{vec![]},detector_box:d.bbox,exact_until:f.frame});audit.bound+=1;
 items.insert(o.id,Item{id:o.id,state:"semantic_anchor",anchor_frame:f.frame,bbox:Some(b),mask_runs:Some(runs(&mask)),model:"r21",uncertainty:0.,measured_index:Some(c.detection_index)});
 }
 }
 // A newly accepted seed can conflict with an earlier propagated mask.
 owner.fill(0);let mut conflict=BTreeSet::new();
 for x in items.values(){if let Some(rs)=&x.mask_runs{for &[s,n] in rs{for v in &mut owner[s..s+n]{if *v!=0&&*v!=x.id{conflict.insert(*v);conflict.insert(x.id);}else{*v=x.id}}}}}
 // Semantic/semantic overlap is unresolved, not a license to publish two owners.
 // Conservatively veto all conflicting masks; review is required.
 for id in conflict{if let Some(x)=items.get_mut(&id){if x.state=="semantic_anchor"{audit.semantic_conflicts+=1;anchors.remove(&id);}x.state="refresh_required";x.mask_runs=None;x.bbox=None;x.uncertainty=1.;}}
 for x in items.values(){if x.state!="semantic_anchor"&&x.mask_runs.is_some(){if let Some(a)=anchors.get_mut(&x.id){if can_hold(x.id,a)&&x.model=="exact_raster"{a.exact_until=f.frame;audit.exact_holds+=1;}}}}
 for x in items.values(){if x.state!="semantic_anchor"{if x.mask_runs.is_some(){audit.propagated+=1;audit.deformable+=usize::from(matches!(x.model,"affine"|"local_residual"));audit.partial_visible+=usize::from(x.state=="partial_visible_estimate");audit.missing_measurement+=usize::from(x.measured_index.is_none());}else{audit.refresh_unresolved+=1}}}
 // Explicitly record new measured objects that the provider did not bind.
 for r in requested.iter().chain(&deferred){if !items.contains_key(&r.id){audit.refresh_unresolved+=1;items.insert(r.id,Item{id:r.id,state:"refresh_required",anchor_frame:f.frame,bbox:None,mask_runs:None,model:if deferred.iter().any(|v|v.id==r.id){"deferred_budget"}else{"none"},uncertainty:1.,measured_index:Some(r.detection_index)});}}
 if q.recent_surface{recent.clear();for x in items.values(){if x.measured_index.is_some()&&x.uncertainty<=0.20&&matches!(x.state,"semantic_anchor"|"measured_supported_mask_estimate")&&x.model!="recent_bidirectional_witness"{if let Some(rs)=&x.mask_runs{recent.insert(x.id,Recent{frame:f.frame,semantic_at:x.anchor_frame,gray:gray.clone(),mask:dense(rs,w*h)});}}}}
 budget+=items.values().map(|x|x.mask_runs.as_ref().map_or(0,Vec::len)).sum::<usize>();if budget>1_000_000{return Err("mask output budget".into())}
 out.push(FrameOut{frame:f.frame,requested,items:items.into_values().collect()});
 }
 let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("trailing raster".into())}
 let quality=if q.quality{Some(quality_pass(q,&measured,&rasters,&mut out)?)}else{None};
 audit.native_ms=(start.elapsed().as_secs_f64()*1000.-audit.provider_ms).max(0.);
 Ok(Report{source_sha256:q.tracking.source_sha256.clone(),association:association.into(),width:w,height:h,raster_sha256:q.frames.iter().map(|f|f.pixel_sha256.clone()).collect(),measured,frames:out,audit,quality,applied:false})
}
// Offline, opt-in second pass: only bracketed holes are recoverable.
// Existing accepted masks and measured identity partitions are immutable.
#[derive(Default,Serialize)]
pub struct QualityAudit{
 pub holes:usize,pub bracketed:usize,pub recovered:usize,pub disagreement:usize,pub occlusion_veto:usize,pub patch_tests:u64,
 pub matte_attempts:usize,pub matte_accepted:usize,pub matte_reused:usize,pub matte_rejected:usize,pub matte_budget_skipped:usize,
 pub alpha:Vec<AlphaReceipt>,pub elapsed_ms:f64
}
#[derive(Clone,Serialize)]
pub struct AlphaReceipt{pub frame:u64,pub id:u64,pub binary_sha256:String,pub alpha_sha256:String,pub alpha16:Vec<u16>,pub unknown_count:usize,pub residual:f64}
fn dense(rs:&[[usize;2]],n:usize)->Vec<u8>{let mut a=vec![0;n];for &[s,l] in rs{a[s..s+l].fill(1)}a}
fn mask_iou(a:&[u8],b:&[u8])->f64{
 let(mut inter,mut union)=(0,0);for (&x,&y) in a.iter().zip(b){inter+=usize::from(x==1&&y==1);union+=usize::from(x==1||y==1)}inter as f64/union.max(1)as f64
}
fn trimap(a:&[u8],w:usize,h:usize)->Vec<u8>{
 // Radius one, preserve certain foreground/background. Edge pixels are
 // unknown only if their in-frame neighbors disagree.
 (0..a.len()).map(|i|{let(x,y)=(i%w,i/w);let v=a[i];if (y.saturating_sub(1)..=(y+1).min(h-1)).any(|j|(x.saturating_sub(1)..=(x+1).min(w-1)).any(|k|a[j*w+k]!=v)){128}else{v*255}}).collect()
}
fn quality_pass(q:&Request,measured:&[s::Row],rgb:&[Vec<u8>],out:&mut[FrameOut])->Result<QualityAudit,String>{
 let t=Instant::now();let(w,h)=(q.width,q.height);let n=w*h;let mut audit=QualityAudit::default();
 let gray:Vec<Vec<u8>>=rgb.iter().map(|r|r.chunks_exact(3).map(|p|((77*p[0]as u32+150*p[1]as u32+29*p[2]as u32+128)>>8)as u8).collect()).collect();
 let mut seeds=BTreeMap::<u64,Vec<(usize,Vec<u8>)>>::new();
 for(i,f)in out.iter().enumerate(){for x in &f.items{if x.state=="semantic_anchor"{if let Some(rs)=&x.mask_runs{seeds.entry(x.id).or_default().push((i,dense(rs,n)));}}}}
 let mut prepared=BTreeMap::<(usize,u64),Anchor>::new();let mut barriers=vec![0usize;out.len()];
 for i in 1..out.len(){let f=&q.tracking.frames[i];barriers[i]=barriers[i-1]+usize::from(f.cut||f.flow_supported||f.frame!=q.tracking.frames[i-1].frame+1);}
 for i in 0..out.len(){
 let holes:Vec<_>=out[i].items.iter().enumerate().filter(|(_,x)|x.mask_runs.is_none()).map(|(j,x)|(j,x.id)).collect();
 for(j,id)in holes{audit.holes+=1;let Some(p)=seeds.get(&id)else{continue};let k=p.partition_point(|v|v.0<i);if k==0||k>=p.len(){continue}
 let(a,ma)=&p[k-1];let(b,mb)=&p[k];let(a,b)=(*a,*b);if !(a<i&&i<b)||i-a>3||b-i>3||barriers[a]!=barriers[b]||audit.bracketed>=64{continue}
 let Some(o)=measured[i].observations.iter().find(|v|v.id==id&&v.detection_index.is_some()&&v.confidence.unwrap_or(0.)>=0.25)else{continue};
 audit.bracketed+=1;
 let mut estimates=Vec::new();
 for(k,m)in [(a,ma),(b,mb)]{
 let key=(k,id);if !prepared.contains_key(&key){prepared.insert(key,Anchor::prepare_dense(&gray[k],m,w,h)?);}
 if q.frames[k].pixel_sha256==q.frames[i].pixel_sha256{estimates.push(m.clone());continue}
 let(p,_)=prepared[&key].propagate_adaptive(&gray[i],12)?;audit.patch_tests+=p.tested_patches;if let Some(m)=p.mask{estimates.push(m)}
 }
 if estimates.len()!=2||mask_iou(&estimates[0],&estimates[1])<0.90{audit.disagreement+=1;continue}
 // Intersection avoids inventing pixels not supported in both directions.
 let mask:Vec<_>=estimates[0].iter().zip(&estimates[1]).map(|(&a,&b)|a&b).collect();
 let Some((bb,inside))=geometry(&mask,w,h,o.bbox)else{audit.disagreement+=1;continue};
 if inside<0.80||iou(bb,o.bbox)<0.60{audit.disagreement+=1;continue}
 let other_box=measured[i].observations.iter().any(|v|v.id!=id&&v.confidence.unwrap_or(0.)>=0.5&&iou(v.bbox,bb)>=0.5);
 let other_mask=out[i].items.iter().any(|v|v.id!=id&&v.mask_runs.as_ref().is_some_and(|rs|rs.iter().any(|&[s,l]|mask[s..s+l].contains(&1))));
 if other_box||other_mask{audit.occlusion_veto+=1;continue}
 let x=&mut out[i].items[j];x.state="measured_supported_mask_estimate";x.anchor_frame=q.frames[a].frame;x.bbox=Some(bb);x.mask_runs=Some(runs(&mask));x.model="bidirectional_intersection";x.uncertainty=0.30;x.measured_index=o.detection_index;audit.recovered+=1;
 }}
 // Alpha estimates are separate review artifacts, not binary mask changes.
 // Cache only exact raster + exact mask + fixed BT.709/trimap policy.
 let mut cache=BTreeMap::<(String,String),Option<AlphaReceipt>>::new();let mut pixels=0usize;
 for(i,f)in out.iter().enumerate(){for x in &f.items{
 let Some(rs)=&x.mask_runs else{continue};let m=dense(rs,n);let mh=hash(&m);let key=(q.frames[i].pixel_sha256.clone(),mh.clone());
 if pixels+n>1_000_000{audit.matte_budget_skipped+=1;continue}
 if let Some(old)=cache.get(&key){audit.matte_reused+=1;if let Some(v)=old{let mut z=v.clone();z.frame=f.frame;z.id=x.id;audit.alpha.push(z);pixels+=n;}continue}
 if audit.matte_attempts>=32{audit.matte_budget_skipped+=1;continue}
 audit.matte_attempts+=1;
 let request=crate::matte::Request{width:w,height:h,transfer:douno_color::Transfer::Bt709,rgb16:rgb[i].chunks_exact(3).map(|p|[u16::from(p[0])*257,u16::from(p[1])*257,u16::from(p[2])*257]).collect(),trimap:trimap(&m,w,h)};
 let estimate=crate::matte::solve(&request).ok().filter(|v|v.relative_residual<=1e-6);
 let receipt=estimate.and_then(|v|{
 let threshold:Vec<_>=v.alpha16.iter().map(|&a|u8::from(a>=32768)).collect();
 if mask_iou(&m,&threshold)<0.95{return None}
 let mut bytes=Vec::with_capacity(n*2);for a in &v.alpha16{bytes.extend(a.to_le_bytes())}
 Some(AlphaReceipt{frame:f.frame,id:x.id,binary_sha256:mh,alpha_sha256:hash(&bytes),alpha16:v.alpha16,unknown_count:v.unknown_count,residual:v.relative_residual})
 });
 if let Some(v)=&receipt{audit.matte_accepted+=1;audit.alpha.push(v.clone());pixels+=n;}else{audit.matte_rejected+=1;}cache.insert(key,receipt);
 }}
 if out.iter().flat_map(|f|&f.items).map(|x|x.mask_runs.as_ref().map_or(0,Vec::len)).sum::<usize>()>1_000_000{return Err("quality mask output budget".into())}
 audit.elapsed_ms=t.elapsed().as_secs_f64()*1000.;Ok(audit)
}
#[cfg(test)]mod tests{use super::*;
#[test]fn recent_surface_cycle_and_competitor_veto(){
 let(w,h)=(96usize,80usize);let(mut a,mut b,mut mask,mut truth)=(vec![0;w*h],vec![0;w*h],vec![0;w*h],vec![0;w*h]);let mut seed=314u32;
 for y in 20..60{for x in 20..60{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);let z=(seed>>24)as u8;a[y*w+x]=z;b[(y+2)*w+x+5]=z;mask[y*w+x]=1;truth[(y+2)*w+x+5]=1}}
 let r=Recent{frame:1,semantic_at:0,gray:a,mask};let bb=[25./96.,22./80.,40./96.,40./80.];let mut audit=Audit::default();
 let (got,_)=recent_witness(&r,&b,w,h,bb,&[],&mut audit).unwrap().unwrap();assert_eq!(got,truth);
 assert!(recent_witness(&r,&b,w,h,bb,&[bb],&mut audit).unwrap().is_none());
 assert!(recent_witness(&r,&vec![0;w*h],w,h,bb,&[],&mut audit).unwrap().is_none());
 assert_eq!((audit.recent_attempts,audit.recent_accepted,audit.recent_rejected),(3,1,2));
}
#[test]fn partial_explained(){let mut m=vec![1;32*32];assert!(visible(&mut m,32,32,[0.,0.,0.5,1.],&[[0.5,0.,0.5,1.]]));assert_eq!(m.iter().filter(|&&v|v==1).count(),512)}
#[test]fn partial_unexplained(){let mut m=vec![1;32*32];assert!(!visible(&mut m,32,32,[0.,0.,0.5,1.],&[]));assert!(m.iter().all(|&v|v==1))}

fn fixture(boxes:&[m::Box4])->(Request,Vec<u8>){
 let rgb=vec![128u8;32*32*3];let detections:Vec<_>=boxes.iter().map(|b|serde_json::json!({"bbox":b,"class_id":0,"confidence":0.99})).collect();
 let q=serde_json::from_value(serde_json::json!({"tracking":{"source_sha256":"a".repeat(64),"frames":[{"frame":0,"detections":detections}]},"width":32,"height":32,"frames":[{"frame":0,"pixel_sha256":hash(&rgb)}],"association":"partition_parallel"})).unwrap();
 (q,rgb)
}
fn reply(boxes:&[(usize,m::Box4)])->Vec<u8>{
 let mut masks=vec![];let mut meta=vec![];for &(j,b) in boxes{
 let m:Vec<u8>=(0..1024).map(|i|u8::from(contains(b,(i%32)as f64/32.+0.5/32.,(i/32)as f64/32.+0.5/32.))).collect();
 meta.push(serde_json::json!({"detection_index":j,"mask_sha256":hash(&m)}));masks.push(m);
 }
 let mut bytes=serde_json::to_vec(&serde_json::json!({"frame":0,"masks":meta})).unwrap();bytes.push(b'\n');for m in masks{bytes.extend(m)}bytes
}
#[test]fn partition_alias_and_unsolicited_reply(){
 use std::io::Cursor;let b=[0.,0.,0.5,1.];let(q,rgb)=fixture(&[b]);
 assert_eq!(association_profile("partition_parallel"),Some("partition_panel"));
 let mut prompts=vec![];
 let e=run(&q,Cursor::new(rgb.clone()),Cursor::new(reply(&[(1,b)])),&mut prompts).err().unwrap();
 assert_eq!(e,"unsolicited provider candidate");
 let p=run(&q,Cursor::new(rgb),Cursor::new(reply(&[(0,b)])),&mut vec![]).unwrap();
 assert_eq!(p.association,"partition_parallel");assert_eq!(p.audit.bound,1);assert_eq!(p.frames[0].items[0].state,"semantic_anchor");
}
#[test]fn semantic_conflict_fail_closed(){
 use std::io::Cursor;let a=[0.,0.,0.5,1.];let b=[0.25,0.,0.5,1.];let(q,rgb)=fixture(&[a,b]);
 let p=run(&q,Cursor::new(rgb),Cursor::new(reply(&[(0,a),(1,b)])),&mut vec![]).unwrap();
 assert_eq!(p.audit.semantic_conflicts,2);assert!(p.frames[0].items.iter().all(|v|v.mask_runs.is_none()&&v.state=="refresh_required"));
}
#[test]fn budget_deferred_visible(){
 use std::io::Cursor;let boxes:Vec<_>=(0..9).map(|i|[i as f64/10.,0.,0.08,0.8]).collect();let(q,rgb)=fixture(&boxes);
 let p=run(&q,Cursor::new(rgb),Cursor::new(reply(&[])),&mut vec![]).unwrap();
 assert_eq!(p.audit.requested,8);assert_eq!(p.audit.deferred,1);assert_eq!(p.frames[0].items.len(),9);assert_eq!(p.frames[0].items.iter().filter(|v|v.model=="deferred_budget").count(),1);
}

#[test]fn quality_bracket_reuse_and_cut(){
 let(w,h)=(32usize,32usize);let b=[0.25,0.25,0.5,0.5];
 let mut rgb=vec![0u8;w*h*3];let mut mask=vec![0u8;w*h];
 for y in 8..24{for x in 8..24{mask[y*w+x]=1;rgb[(y*w+x)*3..(y*w+x)*3+3].fill(240);}}
 let frames:Vec<_>=(0..3).map(|i|serde_json::json!({"frame":i,"pixel_sha256":hash(&rgb)})).collect();
 let rows:Vec<_>=(0..3).map(|i|serde_json::json!({"frame":i,"detections":[{"bbox":b,"class_id":0,"confidence":0.99}]})).collect();
 let mut q:Request=serde_json::from_value(serde_json::json!({"tracking":{"source_sha256":"a".repeat(64),"frames":rows},"width":w,"height":h,"frames":frames,"quality":true})).unwrap();
 let measured=s::run_selected(&q.tracking,"baseline").unwrap().profiles.remove("baseline").unwrap().frames;
 let id=measured[0].observations[0].id;
 let build=|| (0..3).map(|i|FrameOut{frame:i,requested:vec![],items:vec![Item{id,state:if i==1{"refresh_required"}else{"semantic_anchor"},anchor_frame:i,bbox:if i==1{None}else{Some(b)},mask_runs:if i==1{None}else{Some(runs(&mask))},model:"test",uncertainty:if i==1{1.}else{0.},measured_index:Some(0)}]}).collect::<Vec<_>>();
 let rasters=vec![rgb.clone(),rgb.clone(),rgb];
 let mut out=build();let z=quality_pass(&q,&measured,&rasters,&mut out).unwrap();
 assert_eq!(z.recovered,1);assert_eq!(out[1].items[0].mask_runs,Some(runs(&mask)));assert_eq!(z.patch_tests,0);
 assert_eq!(z.matte_attempts,1);assert_eq!(z.matte_reused,2);
 assert_eq!(out[0].items[0].state,"semantic_anchor");assert_eq!(out[2].items[0].state,"semantic_anchor");
 q.tracking.frames[1].cut=true;let mut out=build();
 let z=quality_pass(&q,&measured,&rasters,&mut out).unwrap();assert_eq!(z.recovered,0);assert!(out[1].items[0].mask_runs.is_none());
}
#[test]fn quality_trimap_preserves_core(){
 let(w,h)=(16,16);let mut m=vec![0;w*h];for y in 4..12{for x in 4..12{m[y*w+x]=1}}
 let t=trimap(&m,w,h);assert_eq!(t[0],0);assert_eq!(t[8*w+8],255);assert_eq!(t[4*w+8],128);assert_eq!(t[3*w+8],128);
}
}
