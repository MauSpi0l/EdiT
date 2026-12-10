//! Exact binary mask overlap on sorted run-length intervals.
//! Integer counts, no dense reconstruction or per-mask float thresholding.
use serde::{Deserialize,Serialize};
use std::collections::{BTreeMap,BTreeSet};
#[derive(Deserialize)]pub struct Item{pub id:u64,pub state:String,pub mask_runs:Option<Vec<[usize;2]>>}
#[derive(Deserialize)]pub struct Frame{pub frame:u64,pub items:Vec<Item>}
#[derive(Deserialize)]pub struct Request{pub width:usize,pub height:usize,pub reference:Vec<Frame>,pub candidate:Vec<Frame>}
#[derive(Serialize)]pub struct Metrics{pub reference:usize,pub returned:usize,pub missing:usize,pub extra_without_reference:usize,pub mean_iou:f64,pub coverage_penalized_iou:f64,pub at_iou98:usize,pub compared_pixels:u64,pub scope:&'static str}
fn area(a:&[[usize;2]],n:usize)->Result<usize,String>{
 let(mut end,mut sum)=(0usize,0usize);for &[s,l] in a{let e=s.checked_add(l).ok_or("run overflow")?;if l==0||s<end||e>n{return Err("invalid mask interval".into())}end=e;sum+=l;}if sum==0{return Err("empty mask".into())}Ok(sum)
}
fn intersect(a:&[[usize;2]],b:&[[usize;2]])->usize{
 let(mut i,mut j,mut n)=(0,0,0);while i<a.len()&&j<b.len(){let(s,e)=(a[i][0],a[i][0]+a[i][1]);let(t,f)=(b[j][0],b[j][0]+b[j][1]);n+=e.min(f).saturating_sub(s.max(t));if e<=f{i+=1}if f<=e{j+=1}}n
}
pub fn evaluate(q:&Request)->Result<Metrics,String>{
 if !(16..=384).contains(&q.width)||!(16..=384).contains(&q.height)||q.reference.is_empty()||q.reference.len()>120||q.reference.len()!=q.candidate.len(){return Err("mask metric budget".into())}
 let n=q.width*q.height;let(mut refs,mut returned,mut extra,mut at98,mut pixels,mut sum)=(0,0,0,0,0u64,0.);
 let mut budget=0usize;let mut last=None;
 for (r,c) in q.reference.iter().zip(&q.candidate){
 if r.frame!=c.frame||last.is_some_and(|x|r.frame<=x)||r.items.len()>128||c.items.len()>128{return Err("mask metric frame contract".into())}last=Some(r.frame);
 let mut truth=BTreeMap::new();let mut got=BTreeMap::new();
 for (f,out,reference) in [(r,&mut truth,true),(c,&mut got,false)]{let mut seen=BTreeSet::new();
 for item in &f.items{if item.id==0||!seen.insert(item.id){return Err("duplicate mask identity".into())}
 if let Some(rs)=&item.mask_runs{budget+=rs.len();if budget>2_000_000{return Err("mask metric interval budget".into())}
 let size=area(rs,n)?;if !reference||item.state=="semantic_anchor"{out.insert(item.id,(rs.as_slice(),size));}}
 }}
 refs+=truth.len();extra+=got.keys().filter(|k|!truth.contains_key(*k)).count();
 for(id,(a,x))in truth{if let Some(&(b,y))=got.get(&id){let i=intersect(a,b);let u=x+y-i;returned+=1;pixels+=u as u64;sum+=i as f64/u as f64;
 // Rational comparison with 49/50: no float rounding at boundary.
 at98+=usize::from(50*i>=49*u);
 }}
 }
 Ok(Metrics{reference:refs,returned,missing:refs-returned,extra_without_reference:extra,mean_iou:sum/returned.max(1)as f64,coverage_penalized_iou:sum/refs.max(1)as f64,at_iou98:at98,compared_pixels:pixels,scope:"same-frame same-ID R21 reference agreement; not independent segmentation ground truth"})
}
#[cfg(test)]mod tests{use super::*;
#[test]fn interval_overlap(){let a=[[0,5],[10,4]];let b=[[3,9]];assert_eq!(intersect(&a,&b),4);assert_eq!(area(&a,20).unwrap(),9);assert!(area(&[[0,5],[3,2]],20).is_err());assert!(area(&[[19,2]],20).is_err());}
#[test]fn exact_against_dense(){let mut seed=23u64;for _ in 0..256{let mut a=vec![0u8;256];let mut b=a.clone();for v in a.iter_mut().chain(b.iter_mut()){seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);*v=((seed>>61)&1)as u8;}let x=crate::tracking_masks::runs(&a);let y=crate::tracking_masks::runs(&b);assert_eq!(intersect(&x,&y),a.iter().zip(&b).filter(|(x,y)|**x==1&&**y==1).count())}}
}
