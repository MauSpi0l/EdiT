//! Direct-anchor multi-mask propagation, bounded binary file transport.
use crate::surface_tracking::{Anchor,Surface};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},io::Read};
#[derive(Deserialize)]pub struct Seed{pub id:u64,pub sha256:String}
#[derive(Deserialize)]pub struct Frame{pub frame:u64,pub sha256:String,#[serde(default)]pub cut:bool,#[serde(default)]pub seeds:Vec<Seed>}
#[derive(Deserialize)]pub struct Request{pub source_sha256:String,pub width:usize,pub height:usize,pub radius:usize,pub max_age:u64,pub frames:Vec<Frame>}
#[derive(Serialize)]pub struct Item{pub id:u64,pub anchor_frame:u64,pub state:&'static str,pub mask_runs:Option<Vec<[usize;2]>>,pub surface:Option<Surface>}
#[derive(Serialize)]pub struct FrameOut{pub frame:u64,pub items:Vec<Item>}
#[derive(Serialize)]pub struct Report{pub source_sha256:String,pub width:usize,pub height:usize,pub frames:Vec<FrameOut>,pub applied:bool,pub scope:&'static str}
fn digest(a:&[u8])->String{format!("{:x}",Sha256::digest(a))}
fn runs(a:&[u8])->Vec<[usize;2]>{let mut v=vec![];let mut i=0;while i<a.len(){if a[i]==0{i+=1;continue}let start=i;while i<a.len()&&a[i]==1{i+=1}v.push([start,i-start])}v}
pub fn execute(q:&Request,mut input:impl Read)->Result<Report,String>{
 let(w,h)=(q.width,q.height);if !(16..=384).contains(&w)||!(16..=384).contains(&h)||!(1..=12).contains(&q.radius)||!(1..=4).contains(&q.max_age)||q.frames.is_empty()||q.frames.len()>120||q.source_sha256.len()!=64||!q.source_sha256.bytes().all(|v|v.is_ascii_hexdigit()){return Err("manifest contract".into())}
 let mut gray=vec![0;w*h];let mut mask=gray.clone();let mut anchors:BTreeMap<u64,(u64,Anchor)>=BTreeMap::new();let mut out=vec![];let mut last=None;let mut run_budget=0usize;
 for f in &q.frames{
 if last.is_some_and(|v|f.frame<=v)||f.seeds.len()>4{return Err("frame order or seed count".into())}
 if f.cut||last.is_some_and(|v|f.frame-v!=1){anchors.clear()}last=Some(f.frame);
 input.read_exact(&mut gray).map_err(|e|e.to_string())?;if digest(&gray)!=f.sha256{return Err("gray identity".into())}
 let mut new=BTreeSet::new();let mut items=vec![];
 for seed in &f.seeds{if seed.id==0||!new.insert(seed.id){return Err("seed identity".into())}
 input.read_exact(&mut mask).map_err(|e|e.to_string())?;if digest(&mask)!=seed.sha256{return Err("mask identity".into())}
 let a=Anchor::prepare(&gray,&mask,w,h)?;anchors.insert(seed.id,(f.frame,a));
 items.push(Item{id:seed.id,anchor_frame:f.frame,state:"verified_seed",mask_runs:Some(runs(&mask)),surface:None});
 }
 if anchors.len()>4{return Err("active anchor budget".into())}
 for(&id,(at,a))in &anchors{if new.contains(&id){continue}
 if f.frame-at>q.max_age{items.push(Item{id,anchor_frame:*at,state:"refresh_required",mask_runs:None,surface:None});continue}
 let mut surface=a.propagate(&gray,q.radius)?;let state=surface.state;let mask_runs=surface.mask.take().map(|m|runs(&m));items.push(Item{id,anchor_frame:*at,state,mask_runs,surface:Some(surface)});
 }
 // Do not claim overlapping estimated masks as independent evidence.
 let mut owner=vec![0u64;w*h];let mut conflict=BTreeSet::new();
 for item in &items{if let Some(rs)=&item.mask_runs{for &[s,n] in rs{for p in &mut owner[s..s+n]{if *p!=0&&*p!=item.id{conflict.insert(*p);conflict.insert(item.id);}else{*p=item.id}}}}}
 for item in &mut items{if item.state!="verified_seed"&&conflict.contains(&item.id){item.state="refresh_required";item.mask_runs=None}}
 run_budget+=items.iter().map(|v|v.mask_runs.as_ref().map_or(0,Vec::len)).sum::<usize>();if run_budget>1_000_000{return Err("mask run output budget".into())}
 items.sort_by_key(|v|v.id);out.push(FrameOut{frame:f.frame,items});
 }
 let mut trailing=[0];if input.read(&mut trailing).map_err(|e|e.to_string())?!=0{return Err("trailing packed data".into())}
 Ok(Report{source_sha256:q.source_sha256.clone(),width:w,height:h,frames:out,applied:false,scope:"direct verified anchors, bounded similarity masks; estimates never become anchors"})
}
