//! PR016 R1: mask-bound relative depth, no metric reconstruction.
//! One provider map per frame, robust object quantiles, abstaining ordinal graph.
//! Never edits the journal or changes the measured identity partition.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeSet,BTreeMap},io::Read,time::Instant};

#[derive(Deserialize)]
pub struct Request { pub mask_report:MaskReport,pub maps:Vec<Map>,pub provider:String,pub model_sha256:String,#[serde(default)]pub temporal:bool }
#[derive(Deserialize)]
pub struct MaskReport { pub source_sha256:String,pub association:String,pub width:usize,pub height:usize,pub raster_sha256:Vec<String>,pub frames:Vec<MaskFrame>,pub measured:Vec<MeasuredFrame>,pub applied:bool }
#[derive(Deserialize)]
pub struct MaskFrame { pub frame:u64,pub items:Vec<MaskItem> }
#[derive(Deserialize)]
pub struct MaskItem { pub id:u64,pub state:String,pub uncertainty:f64,pub measured_index:Option<usize>,pub mask_runs:Option<Vec<[usize;2]>> }
#[derive(Deserialize)]
pub struct MeasuredFrame { pub frame:u64,pub observations:Vec<Measured> }
#[derive(Deserialize)]
pub struct Measured { pub id:u64,pub detection_index:Option<usize>,#[serde(default)]pub bbox:Option<[f64;4]> }
#[derive(Deserialize)]
pub struct Map { pub frame:u64,pub raster_sha256:String,pub map_sha256:Option<String>,#[serde(default)]pub continuity:Option<Continuity> }
#[derive(Deserialize)]
pub struct Continuity{pub state:String,pub shift:Option<[f64;2]>,pub points:usize}
#[derive(Clone,Debug,Serialize)]
pub struct Object { pub id:u64,pub measured_index:Option<usize>,pub mask_sha256:String,pub valid_pixels:usize,pub mask_pixels:usize,pub q10:Option<f64>,pub median:Option<f64>,pub q90:Option<f64>,pub state:&'static str }
#[derive(Debug,Serialize,PartialEq)]
pub struct Relation { pub a:u64,pub b:u64,pub nearer:Option<u64>,pub margin:Option<f64>,pub state:&'static str }
#[derive(Serialize)]
pub struct Frame {pub frame:u64,pub raster_sha256:String,pub map_sha256:Option<String>,pub objects:Vec<Object>,pub relations:Vec<Relation>,#[serde(skip_serializing_if="Option::is_none")]pub temporal:Option<Vec<TemporalRelation>>}
#[derive(Default,Serialize)]
pub struct Audit { pub maps:usize,pub missing_maps:usize,pub degenerate_maps:usize,pub samples:usize,pub pairs:usize,pub ordered:usize,pub abstained:usize,pub elapsed_ms:f64,pub exact_map_reuses:usize,pub temporal_confirmed:usize,pub temporal_pending:usize,pub temporal_bracketed:usize,pub temporal_resets:usize,pub occlusion_candidates:usize,pub parallax_candidates:usize }
#[derive(Serialize)]
pub struct Report {pub source_sha256:String,pub association:String,pub provider:String,pub model_sha256:String,pub convention:&'static str,pub frames:Vec<Frame>,pub audit:Audit,pub applied:bool}
fn sha(a:&[u8])->String{format!("{:x}",Sha256::digest(a))}
fn digest_ok(v:&str)->bool{v.len()==64&&v.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase())}
fn quantile(v:&[f32],p:f64)->f64{let t=p*(v.len()-1)as f64;let i=t.floor()as usize;let j=t.ceil()as usize;v[i]as f64+(v[j]as f64-v[i]as f64)*(t-i as f64)}
fn intervals(rs:&[[usize;2]],n:usize)->Result<usize,String>{let(mut end,mut count)=(0,0);for &[s,l] in rs{let e=s.checked_add(l).ok_or("interval overflow")?;if l==0||s<end||e>n{return Err("invalid mask intervals".into())}end=e;count+=l;}Ok(count)}
fn object(id:u64,measured_index:Option<usize>,rs:&[[usize;2]],map:Option<&[f32]>,range:Option<(f64,f64)>,n:usize)->Result<Object,String>{
 let mask_pixels=intervals(rs,n)?;
 let mut binary=vec![0u8;n];for &[s,l] in rs{binary[s..s+l].fill(1)}
 let mut o=Object{id,measured_index,mask_sha256:sha(&binary),valid_pixels:0,mask_pixels,q10:None,median:None,q90:None,state:"unresolved"};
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
 let mut audit=Audit::default();let mut frames=Vec::new();let mut last=None;let mut bytes=vec![0u8;n*4];let mut previous_map:Option<(String,Vec<f32>,Option<(f64,f64)>)>=None;
 for(i,f)in r.frames.iter().enumerate(){
 let m=&q.maps[i];let obs=&r.measured[i];
 if f.frame!=m.frame||f.frame!=obs.frame||last.is_some_and(|p|f.frame<=p)||m.raster_sha256!=r.raster_sha256[i]||!digest_ok(&m.raster_sha256)||f.items.len()>32||obs.observations.len()>32{return Err("depth frame binding".into())}last=Some(f.frame);
 let mut seen=BTreeSet::new();let mut occupied=vec![false;n];let mut objects=Vec::new();
 let mut map=None;let mut range=None;
 if let Some(key)=&m.map_sha256{
 if !digest_ok(key){return Err("depth hash format".into())}
 packed.read_exact(&mut bytes).map_err(|e|e.to_string())?;if sha(&bytes)!=*key{return Err("depth map identity".into())}
 if let Some((old,d,rr))=&previous_map{if old==key{audit.exact_map_reuses+=1;audit.maps+=1;range=*rr;map=Some(d.clone());if range.is_none(){audit.degenerate_maps+=1}}}
 if map.is_none(){let d:Vec<_>=bytes.chunks_exact(4).map(|p|f32::from_le_bytes([p[0],p[1],p[2],p[3]])).collect();
 let mut finite:Vec<_>=d.iter().copied().filter(|x|x.is_finite()&&*x>=0.).collect();
 audit.maps+=1;
 if finite.len()*100>=80*n{finite.sort_unstable_by(f32::total_cmp);let lo=quantile(&finite,0.05);let hi=quantile(&finite,0.95);if hi-lo>1e-8*hi.abs().max(1.){range=Some((lo,hi));}}
 if range.is_none(){audit.degenerate_maps+=1}previous_map=Some((key.clone(),d.clone(),range));map=Some(d);}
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
 let o=object(x.id,x.measured_index,rs,if accepted{map.as_deref()}else{None},range,n)?;
 audit.samples+=o.valid_pixels;objects.push(o);
 }
 objects.sort_by_key(|x|x.id);let mut relations=vec![];
 for a in 0..objects.len(){for b in a+1..objects.len(){let p=relation(&objects[a],&objects[b]);audit.pairs+=1;if p.nearer.is_some(){audit.ordered+=1}else{audit.abstained+=1}relations.push(p);}}
 frames.push(Frame{frame:f.frame,raster_sha256:m.raster_sha256.clone(),map_sha256:m.map_sha256.clone(),objects,relations,temporal:None});
 }
 let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("trailing depth bytes".into())}
 if q.temporal{temporal_pass(q,&mut frames,&mut audit)?;}
 audit.elapsed_ms=t.elapsed().as_secs_f64()*1000.;
 Ok(Report{source_sha256:r.source_sha256.clone(),association:r.association.clone(),provider:q.provider.clone(),model_sha256:q.model_sha256.clone(),convention:"relative_inverse_depth_larger_nearer; per-frame robust affine normalization; no metric units or cross-frame absolute comparison",frames,audit,applied:false})
}
/// Temporal evidence stays separate from instantaneous measurements.
#[derive(Clone,Debug,Serialize)]
pub struct TemporalRelation{pub a:u64,pub b:u64,pub nearer:Option<u64>,pub state:&'static str,pub consecutive:usize,pub occlusion_candidate:bool,pub differential_motion:Option<f64>}
fn box_ok(b:[f64;4])->bool{b.iter().all(|x|x.is_finite())&&b[0]>=0.&&b[1]>=0.&&b[2]>0.&&b[3]>0.&&b[0]+b[2]<=1.000001&&b[1]+b[3]<=1.000001}
fn bbox(q:&Request,i:usize,id:u64)->Option<[f64;4]>{q.mask_report.measured[i].observations.iter().find(|x|x.id==id&&x.detection_index.is_some()).and_then(|x|x.bbox).filter(|&b|box_ok(b))}
fn contact(a:[f64;4],b:[f64;4])->bool{let x=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.);let y=((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);x*y>=0.05*(a[2]*a[3]).min(b[2]*b[3])}
fn continuity(q:&Request,i:usize)->Result<Option<[f64;2]>,String>{
 if i==0||q.maps[i-1].frame.checked_add(1)!=Some(q.maps[i].frame){return Ok(None)}
 let Some(c)=&q.maps[i].continuity else{return Ok(None)};
 match c.state.as_str(){
 "exact"=>{if q.maps[i-1].raster_sha256!=q.maps[i].raster_sha256||c.shift!=Some([0.,0.]){return Err("invalid exact continuity".into())}Ok(c.shift)}
 "supported_translation"=>{if c.points<12||c.points>96||!c.shift.is_some_and(|s|s.iter().all(|x|x.is_finite()&&x.abs()<=0.25)){return Err("invalid camera evidence".into())}Ok(c.shift)}
 "reset"|"unresolved"=>Ok(None),_=>Err("unknown continuity state".into())}
}
fn temporal_pass(q:&Request,frames:&mut[Frame],audit:&mut Audit)->Result<(),String>{
 let mut previous=BTreeMap::<(u64,u64),(u64,usize)>::new();
 let ordered:Vec<BTreeMap<(u64,u64),u64>>=frames.iter().map(|f|f.relations.iter().filter_map(|r|r.nearer.map(|id|((r.a,r.b),id))).collect()).collect();
 let mut shifts=vec![None;frames.len()];for i in 1..frames.len(){shifts[i]=continuity(q,i)?}
 for i in 0..frames.len(){
 if shifts[i].is_none(){previous.clear();audit.temporal_resets+=1}
 let mut next=BTreeMap::new();let mut output=vec![];
 for r in &frames[i].relations{
 let key=(r.a,r.b);let mut tr=TemporalRelation{a:r.a,b:r.b,nearer:None,state:"unresolved",consecutive:0,occlusion_candidate:false,differential_motion:None};
 if let Some(id)=r.nearer{
 let count=previous.get(&key).filter(|v|v.0==id).map_or(1,|v|v.1+1);
 next.insert(key,(id,count));tr.consecutive=count;
 if count>=2{tr.nearer=Some(id);tr.state="temporally_confirmed"}else{tr.state="pending_confirmation"}
 }else if r.state=="ambiguous_depth"&&r.margin.is_some_and(|x|x>=-0.10)&&i>0&&i+1<frames.len()&&shifts[i].is_some()&&shifts[i+1].is_some(){
 // Offline bracket: a single ambiguous current measured relation, never a
 // missing map, and never across contradictory measured orders or a cut.
 let a=ordered[i-1].get(&key).copied();
 let b=ordered[i+1].get(&key).copied();
 if a.is_some()&&a==b{tr.nearer=a;tr.state="bracketed_hypothesis";audit.temporal_bracketed+=1}
 }
 if tr.state=="temporally_confirmed"{audit.temporal_confirmed+=1}else if tr.state=="pending_confirmation"{audit.temporal_pending+=1}
 // A depth order plus overlapping projected boxes is only an occlusion
 // candidate, never proof that hidden pixels belong to the rear object.
 if tr.state=="temporally_confirmed"{if let(Some(a),Some(b))=(bbox(q,i,r.a),bbox(q,i,r.b)){tr.occlusion_candidate=contact(a,b);if tr.occlusion_candidate{audit.occlusion_candidates+=1}}}
 if i>0&&shifts[i].is_some()&&tr.state=="temporally_confirmed"{
 if let(Some(a),Some(b),Some(c),Some(d),Some(shift))=(bbox(q,i,r.a),bbox(q,i,r.b),bbox(q,i-1,r.a),bbox(q,i-1,r.b),shifts[i]){
 let center=|p:[f64;4]|[p[0]+p[2]/2.,p[1]+p[3]/2.];
 let residual=|p:[f64;4],old:[f64;4]|{let p=center(p);let old=center(old);[p[0]-old[0]-shift[0],p[1]-old[1]-shift[1]]};
 let x=residual(a,c);let y=residual(b,d);let delta=(x[0]-y[0]).hypot(x[1]-y[1]);
 tr.differential_motion=Some(delta);if delta>=0.01{audit.parallax_candidates+=1}
 }}
 output.push(tr);
 }
 previous=next;frames[i].temporal=Some(output);
 }Ok(())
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
