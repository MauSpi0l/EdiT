//! T09: identity-bound semantic anchors. A propagated mask cannot become
//! a seed. Measured detector boxes remain immutable. No new Cargo dependency.
use crate::{multi_tracking as m,tracking_sandwich as s,surface_tracking::Anchor};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},io::Read,time::Instant};
#[derive(Deserialize)]pub struct Candidate{pub detection_index:usize,pub mask_sha256:String}
#[derive(Deserialize)]pub struct Frame{pub frame:u64,pub pixel_sha256:String,pub masks:Vec<Candidate>,#[serde(default)]pub proposals:Vec<m::Box4>}
#[derive(Deserialize)]pub struct Request{pub tracking:m::Request,pub width:usize,pub height:usize,pub frames:Vec<Frame>,#[serde(default)]pub cooperative:bool}
#[derive(Serialize)]pub struct Item{pub id:u64,pub state:&'static str,pub anchor_frame:u64,pub mask_runs:Option<Vec<[usize;2]>>,pub bbox:Option<m::Box4>,pub measured_index:Option<usize>,pub spatial_support:bool}
#[derive(Serialize)]pub struct OutFrame{pub frame:u64,pub items:Vec<Item>}
#[derive(Default,Serialize)]pub struct Audit{pub candidates:usize,pub bound:usize,pub rejected:usize,pub propagated:usize,pub missing_measurement:usize,pub refresh:usize,pub expired:usize,pub conflicts:usize,pub patch_tests:u64,pub elapsed_ms:f64}
#[derive(Serialize)]pub struct Report{pub source_sha256:String,pub measured:Vec<s::Row>,pub frames:Vec<OutFrame>,pub audit:Audit,pub applied:bool,pub scope:&'static str}
struct Seed{at:u64,anchor:Anchor,boxx:m::Box4}
pub(crate) fn hash(a:&[u8])->String{format!("{:x}",Sha256::digest(a))}
pub(crate) fn valid(b:m::Box4)->bool{b.iter().all(|v|v.is_finite())&&b[0]>=0.&&b[1]>=0.&&b[2]>0.&&b[3]>0.&&b[0]+b[2]<=1.000001&&b[1]+b[3]<=1.000001}
pub(crate) fn iou(a:m::Box4,b:m::Box4)->f64{let v=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);v/(a[2]*a[3]+b[2]*b[3]-v).max(1e-12)}
pub(crate) fn geometry(a:&[u8],w:usize,h:usize,b:m::Box4)->Option<(m::Box4,f64)>{
 let(mut l,mut t,mut r,mut bot,mut n,mut inside)=(w,h,0,0,0,0);
 for(i,&v)in a.iter().enumerate(){if v==0{continue}let(x,y)=(i%w,i/w);l=l.min(x);t=t.min(y);r=r.max(x+1);bot=bot.max(y+1);n+=1;
 let xx=(x as f64+0.5)/w as f64;let yy=(y as f64+0.5)/h as f64;
 if xx>=b[0]&&xx<b[0]+b[2]&&yy>=b[1]&&yy<b[1]+b[3]{inside+=1}}
 if n<16{return None}Some(([l as f64/w as f64,t as f64/h as f64,(r-l)as f64/w as f64,(bot-t)as f64/h as f64],inside as f64/n as f64))
}
pub(crate) fn runs(a:&[u8])->Vec<[usize;2]>{let mut v=vec![];let mut i=0;while i<a.len(){if a[i]==0{i+=1;continue}let start=i;while i<a.len()&&a[i]==1{i+=1}v.push([start,i-start])}v}
pub fn run(q:&Request,mut packed:impl Read)->Result<Report,String>{
 let start=Instant::now();let(w,h)=(q.width,q.height);let n=q.frames.len();
 if !(16..=192).contains(&w)||!(16..=192).contains(&h)||n==0||n>120||n!=q.tracking.frames.len(){return Err("mask binding budget".into())}
 let measured=if q.cooperative{s::run_t08_anchored(&q.tracking)?.frames}else{s::run_selected(&q.tracking,"baseline")?.profiles.remove("baseline").unwrap().frames};
 let mut anchors:BTreeMap<u64,Seed>=BTreeMap::new();let mut audit=Audit::default();let mut out=vec![];let(mut rgb,mut mask)=(vec![0u8;w*h*3],vec![0u8;w*h]);let mut last=None;let mut run_budget=0;
 for (k,f) in q.frames.iter().enumerate(){
 let tf=&q.tracking.frames[k];if f.frame!=tf.frame||f.masks.len()>8||f.proposals.len()>32||f.proposals.iter().any(|&b|!valid(b)){return Err("frame contract".into())}
 if tf.cut||tf.flow_supported||last.is_some_and(|v|f.frame-v!=1){anchors.clear()}last=Some(f.frame);
 let before=anchors.len();anchors.retain(|_,a|f.frame-a.at<=4);audit.expired+=before-anchors.len();
 packed.read_exact(&mut rgb).map_err(|e|e.to_string())?;if hash(&rgb)!=f.pixel_sha256{return Err("pixel hash".into())}
 let gray:Vec<_>=rgb.chunks_exact(3).map(|p|((77*p[0]as u32+150*p[1]as u32+29*p[2]as u32+128)>>8)as u8).collect();
 let mut new=BTreeSet::new();let mut seen=BTreeSet::new();let mut items=vec![];
 for c in &f.masks{
 audit.candidates+=1;packed.read_exact(&mut mask).map_err(|e|e.to_string())?;
 if hash(&mask)!=c.mask_sha256||mask.iter().any(|&v|v>1)||!seen.insert(c.detection_index){return Err("mask hash or duplicate prompt".into())}
 let d=tf.detections.get(c.detection_index).ok_or("detector index")?;
 let Some(o)=measured[k].observations.iter().find(|o|o.detection_index==Some(c.detection_index))else{audit.rejected+=1;continue};
 let Some((b,inside))=geometry(&mask,w,h,d.bbox)else{audit.rejected+=1;continue};
 if tf.flow_supported||d.confidence<0.25||inside<0.80||iou(b,d.bbox)<0.50||(!anchors.contains_key(&o.id)&&anchors.len()>=8){audit.rejected+=1;continue}
 anchors.insert(o.id,Seed{at:f.frame,anchor:Anchor::prepare(&gray,&mask,w,h)?,boxx:b});new.insert(o.id);audit.bound+=1;
 items.push(Item{id:o.id,state:"semantic_anchor",anchor_frame:f.frame,mask_runs:Some(runs(&mask)),bbox:Some(b),measured_index:Some(c.detection_index),spatial_support:false});
 }
 for(&id,a)in &anchors{if new.contains(&id){continue}
 let o=measured[k].observations.iter().find(|o|o.id==id);
 let mut p=a.anchor.propagate(&gray,12)?;audit.patch_tests+=p.tested_patches;
 let m=p.mask.take();let mut item=Item{id,state:"refresh_required",anchor_frame:a.at,mask_runs:None,bbox:None,measured_index:o.and_then(|x|x.detection_index),spatial_support:false};
 if let Some(m)=m{if let Some((b,_))=geometry(&m,w,h,a.boxx){
 let corroborated=f.proposals.iter().any(|&v|iou(v,b)>=0.45);
 // No semantic claim on missing measurement. Spatial evidence is
 // required in that lane; observed lane retains original measured box.
 let ok=o.map_or(corroborated,|x|iou(x.bbox,b)>=0.50);
 let conflict=measured[k].observations.iter().any(|x|x.id!=id&&iou(x.bbox,b)>=0.50);
 if ok&&!conflict{item.state=if o.is_some(){"measured_supported_mask_estimate"}else{"spatial_supported_mask_estimate"};item.bbox=Some(b);item.mask_runs=Some(runs(&m));item.spatial_support=corroborated;}
 }}
 items.push(item);
 }
 // Conflicting propagated masks are withheld. Never change source seeds.
 let mut owner=vec![0u64;w*h];let mut conflict=BTreeSet::new();
 for o in &items{if let Some(rs)=&o.mask_runs{for &[s,n] in rs{for v in &mut owner[s..s+n]{if *v!=0&&*v!=o.id{conflict.insert(*v);conflict.insert(o.id);}else{*v=o.id}}}}}
 for o in &mut items{if o.state!="semantic_anchor"{if conflict.contains(&o.id){o.mask_runs=None;o.bbox=None;o.state="refresh_required";audit.conflicts+=1}
 if o.mask_runs.is_some(){audit.propagated+=1;if o.measured_index.is_none(){audit.missing_measurement+=1}}else{audit.refresh+=1}}}
 run_budget+=items.iter().map(|o|o.mask_runs.as_ref().map_or(0,Vec::len)).sum::<usize>();if run_budget>1_000_000{return Err("mask output budget".into())}
 items.sort_by_key(|o|o.id);out.push(OutFrame{frame:f.frame,items});
 }
 let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("trailing bytes".into())}
 audit.elapsed_ms=start.elapsed().as_secs_f64()*1000.;Ok(Report{source_sha256:q.tracking.source_sha256.clone(),measured,frames:out,audit,applied:false,scope:"R21 candidate masks bound to measured identities; propagated masks are estimates, no self-promotion"})
}
