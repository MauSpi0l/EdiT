//! PR016 R1: mask-bound relative depth, no metric reconstruction.
//! One provider map per frame, robust object quantiles, abstaining ordinal graph.
//! Never edits the journal or changes the measured identity partition.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,io::Read,time::Instant};

#[derive(Deserialize)]
pub struct Request { pub mask_report:MaskReport,pub maps:Vec<Map>,pub provider:String,pub model_sha256:String }
#[derive(Deserialize)]
pub struct MaskReport { pub source_sha256:String,pub association:String,pub width:usize,pub height:usize,pub raster_sha256:Vec<String>,pub frames:Vec<MaskFrame>,pub measured:Vec<MeasuredFrame>,pub applied:bool }
#[derive(Deserialize)]
pub struct MaskFrame { pub frame:u64,pub items:Vec<MaskItem> }
#[derive(Deserialize)]
pub struct MaskItem { pub id:u64,pub state:String,pub uncertainty:f64,pub measured_index:Option<usize>,pub mask_runs:Option<Vec<[usize;2]>> }
#[derive(Deserialize)]
pub struct MeasuredFrame { pub frame:u64,pub observations:Vec<Measured> }
#[derive(Deserialize)]
pub struct Measured { pub id:u64,pub detection_index:Option<usize> }
#[derive(Deserialize)]
pub struct Map { pub frame:u64,pub raster_sha256:String,pub map_sha256:Option<String> }
#[derive(Clone,Debug,Serialize)]
pub struct Object { pub id:u64,pub valid_pixels:usize,pub mask_pixels:usize,pub q10:Option<f64>,pub median:Option<f64>,pub q90:Option<f64>,pub state:&'static str }
#[derive(Debug,Serialize,PartialEq)]
pub struct Relation { pub a:u64,pub b:u64,pub nearer:Option<u64>,pub margin:Option<f64>,pub state:&'static str }
#[derive(Serialize)]
pub struct Frame {pub frame:u64,pub raster_sha256:String,pub map_sha256:Option<String>,pub objects:Vec<Object>,pub relations:Vec<Relation>}
#[derive(Default,Serialize)]
pub struct Audit { pub maps:usize,pub missing_maps:usize,pub degenerate_maps:usize,pub samples:usize,pub pairs:usize,pub ordered:usize,pub abstained:usize,pub elapsed_ms:f64 }
#[derive(Serialize)]
pub struct Report {pub source_sha256:String,pub association:String,pub provider:String,pub model_sha256:String,pub convention:&'static str,pub frames:Vec<Frame>,pub audit:Audit,pub applied:bool}
fn sha(a:&[u8])->String{format!("{:x}",Sha256::digest(a))}
fn digest_ok(v:&str)->bool{v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase())}
fn quantile(v:&[f32],p:f64)->f64{let t=p*(v.len()-1)as f64;let i=t.floor()as usize;let j=t.ceil()as usize;v[i]as f64+(v[j]as f64-v[i]as f64)*(t-i as f64)}
fn intervals(rs:&[[usize;2]],n:usize)->Result<usize,String>{let(mut end,mut count)=(0,0);for &[s,l] in rs{let e=s.checked_add(l).ok_or("interval overflow")?;if l==0||s<end||e>n{return Err("invalid mask intervals".into())}end=e;count+=l;}Ok(count)}
fn object(id:u64,rs:&[[usize;2]],map:Option<&[f32]>,range:Option<(f64,f64)>,n:usize)->Result<Object,String>{
 let mask_pixels=intervals(rs,n)?;
 let mut o=Object{id,valid_pixels:0,mask_pixels,q10:None,median:None,q90:None,state:"unresolved"};
 let(Some(d),Some((lo,hi)))=(map,range)else{return Ok(o)};
 let mut v=Vec::with_capacity(mask_pixels);for &[s,l] in rs{v.extend(d[s..s+l].iter().copied().filter(|x|x.is_finite()&&*x>=0.))}
 o.valid_pixels=v.len();if v.len()<16||v.len()*100<80*mask_pixels{return Ok(o)}
 v.sort_unstable_by(f32::total_cmp);let norm=|p|(quantile(&v,p)-lo)/(hi-lo);
 o.q10=Some(norm(0.10));o.median=Some(norm(0.50));o.q90=Some(norm(0.90));o.state="relative_inverse_depth";Ok(o)
}
fn relation(a:&Object,b:&Object)->Relation{
 let mut r=Relation{a:a.id,b:b.id,nearer:None,margin:None,state:"insufficient_depth"};
 if let(Some(al),Some(ah),Some(bl),Some(bh))=(a.q10,a.q90,b.q10,b.q90){
 // Quantile intervals are not confidence intervals. Do not force a total order.
 let ab=al-bh;let ba=bl-ah;let gap=ab.max(ba);r.margin=Some(gap);
 if gap>=0.05{r.nearer=Some(if ab>ba{a.id}else{b.id});r.state="separated_relative_depth"}else{r.state="ambiguous_depth"}
 }r
}
pub fn run(q:&Request,mut packed:impl Read)->Result<Report,String>{
 let t=Instant::now();let r=&q.mask_report;let(w,h)=(r.width,r.height);let n=w.checked_mul(h).ok_or("raster overflow")?;
 if !(16..=192).contains(&w)||!(16..=192).contains(&h)||r.applied||!digest_ok(&r.source_sha256)||!digest_ok(&q.model_sha256)||q.provider.is_empty()||q.provider.len()>128||crate::tracking_adaptive_masks::association_profile(&r.association).is_none()||r.frames.is_empty()||r.frames.len()>120||r.frames.len()!=q.maps.len()||r.frames.len()!=r.raster_sha256.len()||r.frames.len()!=r.measured.len(){return Err("depth request contract".into())}
 let mut audit=Audit::default();let mut frames=Vec::new();let mut last=None;let mut bytes=vec![0u8;n*4];
 for(i,f)in r.frames.iter().enumerate(){
 let m=&q.maps[i];let obs=&r.measured[i];
 if f.frame!=m.frame||f.frame!=obs.frame||last.is_some_and(|p|f.frame<=p)||m.raster_sha256!=r.raster_sha256[i]||!digest_ok(&m.raster_sha256)||f.items.len()>32||obs.observations.len()>32{return Err("depth frame binding".into())}last=Some(f.frame);
 let mut seen=BTreeSet::new();let mut occupied=vec![false;n];let mut objects=Vec::new();
 let mut map=None;let mut range=None;
 if let Some(key)=&m.map_sha256{
 if !digest_ok(key){return Err("depth hash format".into())}
 packed.read_exact(&mut bytes).map_err(|e|e.to_string())?;if sha(&bytes)!=*key{return Err("depth map identity".into())}
 let d:Vec<_>=bytes.chunks_exact(4).map(|p|f32::from_le_bytes([p[0],p[1],p[2],p[3]])).collect();
 let mut finite:Vec<_>=d.iter().copied().filter(|x|x.is_finite()&&*x>=0.).collect();
 audit.maps+=1;
 if finite.len()*100>=80*n{finite.sort_unstable_by(f32::total_cmp);let lo=quantile(&finite,0.05);let hi=quantile(&finite,0.95);if hi-lo>1e-8*hi.abs().max(1.){range=Some((lo,hi));}}
 if range.is_none(){audit.degenerate_maps+=1}map=Some(d);
 }else{audit.missing_maps+=1}
 for x in &f.items{
 if x.id==0||!seen.insert(x.id)||!x.uncertainty.is_finite()||!(0.0..=1.0).contains(&x.uncertainty){return Err("depth identity contract".into())}
 let Some(rs)=&x.mask_runs else{continue};
 intervals(rs,n)?;
 for &[s,l] in rs{for p in &mut occupied[s..s+l]{if *p{return Err("overlapping mask ownership".into())}*p=true}}
 // Only use visible masks with an actual measured identity. Spatial-only
 // hypotheses remain unresolved, not evidence for foreground ordering.
 let measured=x.measured_index.is_some()&&obs.observations.iter().any(|v|v.id==x.id&&v.detection_index==x.measured_index);
 let accepted=measured&&x.uncertainty<=0.38&&matches!(x.state.as_str(),"semantic_anchor"|"measured_supported_mask_estimate"|"partial_visible_estimate");
 let o=object(x.id,rs,if accepted{map.as_deref()}else{None},range,n)?;
 audit.samples+=o.valid_pixels;objects.push(o);
 }
 objects.sort_by_key(|x|x.id);let mut relations=vec![];
 for a in 0..objects.len(){for b in a+1..objects.len(){let p=relation(&objects[a],&objects[b]);audit.pairs+=1;if p.nearer.is_some(){audit.ordered+=1}else{audit.abstained+=1}relations.push(p);}}
 frames.push(Frame{frame:f.frame,raster_sha256:m.raster_sha256.clone(),map_sha256:m.map_sha256.clone(),objects,relations});
 }
 let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("trailing depth bytes".into())}
 audit.elapsed_ms=t.elapsed().as_secs_f64()*1000.;
 Ok(Report{source_sha256:r.source_sha256.clone(),association:r.association.clone(),provider:q.provider.clone(),model_sha256:q.model_sha256.clone(),convention:"relative_inverse_depth_larger_nearer; per-frame robust affine normalization; no metric units or cross-frame absolute comparison",frames,audit,applied:false})
}
#[cfg(test)]mod tests{
 use super::*;use std::io::Cursor;
 fn fixture(d:&[f32])->(Request,Vec<u8>){let bytes:Vec<_>=d.iter().flat_map(|x|x.to_le_bytes()).collect();let hash="a".repeat(64);
 let q=serde_json::from_value(serde_json::json!({"mask_report":{"source_sha256":hash,"association":"partition_parallel","width":16,"height":16,"raster_sha256":[hash],"applied":false,"frames":[{"frame":0,"items":[{"id":1,"state":"semantic_anchor","uncertainty":0.,"measured_index":0,"mask_runs":[[0,64]]},{"id":2,"state":"semantic_anchor","uncertainty":0.,"measured_index":1,"mask_runs":[[64,64]]}]}],"measured":[{"frame":0,"observations":[{"id":1,"detection_index":0},{"id":2,"detection_index":1}]}]},"maps":[{"frame":0,"raster_sha256":hash,"map_sha256":sha(&bytes)}],"provider":"synthetic","model_sha256":hash})).unwrap();(q,bytes)}
 #[test]fn order_affine_invariant(){let mut d=vec![0.5;256];d[..64].fill(0.9);d[64..128].fill(0.2);let(q,b)=fixture(&d);let r=run(&q,Cursor::new(b)).unwrap();assert_eq!(r.frames[0].relations[0].nearer,Some(1));for v in &mut d{*v=*v*4.+3.}let(q,b)=fixture(&d);let p=run(&q,Cursor::new(b)).unwrap();assert_eq!(p.frames[0].relations[0].nearer,Some(1));assert!((r.frames[0].relations[0].margin.unwrap()-p.frames[0].relations[0].margin.unwrap()).abs()<1e-6);}
 #[test]fn flat_missing_unmeasured_abstain(){let(q,b)=fixture(&vec![1.;256]);assert_eq!(run(&q,Cursor::new(b)).unwrap().audit.abstained,1);let(mut q,_)=fixture(&vec![1.;256]);q.maps[0].map_sha256=None;assert_eq!(run(&q,Cursor::new(vec![])).unwrap().audit.missing_maps,1);let mut d=vec![0.5;256];d[..64].fill(0.9);d[64..128].fill(0.2);let(mut q,b)=fixture(&d);q.mask_report.frames[0].items[0].measured_index=None;assert_eq!(run(&q,Cursor::new(b)).unwrap().audit.abstained,1);}
 #[test]fn tampering_and_overlap_rejected(){let(mut q,mut b)=fixture(&vec![1.;256]);b[0]^=1;assert!(run(&q,Cursor::new(b)).is_err());let(_,b)=fixture(&vec![1.;256]);q.mask_report.frames[0].items[1].mask_runs=Some(vec![[32,64]]);assert!(run(&q,Cursor::new(b)).is_err());}
 #[test]fn overlapping_depth_intervals_abstain(){let mut d=vec![0.5;256];for i in 0..128{d[i]=(i%64)as f32/64.;}let(q,b)=fixture(&d);assert_eq!(run(&q,Cursor::new(b)).unwrap().frames[0].relations[0].state,"ambiguous_depth");}
}
