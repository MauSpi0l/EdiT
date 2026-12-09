//! Native HOTA and IDF1 for already-preprocessed annotated box sequences.
 //! Official MOTChallenge distractor/ignore preprocessing is external.
use serde::{Deserialize,Serialize};
use crate::multi_tracking::assign;
use std::collections::{BTreeMap,BTreeSet};
#[derive(Deserialize)]pub struct BoxId{pub id:u64,pub bbox:[f64;4]}
#[derive(Deserialize)]pub struct Frame{pub frame:u64,pub truth:Vec<BoxId>,pub predicted:Vec<BoxId>}
#[derive(Deserialize)]pub struct Request{pub frames:Vec<Frame>}
#[derive(Serialize)]pub struct Metrics{pub hota:f64,pub deta:f64,pub assa:f64,pub idf1:f64,pub idtp:usize,pub idfp:usize,pub idfn:usize,pub alpha:Vec<f64>,pub hota_by_alpha:Vec<f64>,pub deta_by_alpha:Vec<f64>,pub assa_by_alpha:Vec<f64>,pub scope:&'static str}
fn valid(b:[f64;4])->bool{b.iter().all(|x|x.is_finite())&&b[2]>0.&&b[3]>0.&&b.iter().all(|v|v.abs()<=1e6)}
fn iou(a:[f64;4],b:[f64;4])->f64{let v=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);v/(a[2]*a[3]+b[2]*b[3]-v).max(f64::MIN_POSITIVE)}
fn max_assignment(s:&[Vec<f64>],n:usize,m:usize)->Vec<(usize,usize)>{
 if n==0||m==0{return vec![]}
 // Rectangular matrix transposed when necessary; zero dummy columns not
 // needed because scores are nonnegative and zero pairs may be discarded.
 if n<=m{let c:Vec<_>=s.iter().map(|r|r.iter().map(|v|-v).collect()).collect();assign(&c).into_iter().enumerate().collect()}
 else{let c:Vec<Vec<f64>>=(0..m).map(|j|(0..n).map(|i|-s[i][j]).collect()).collect();assign(&c).into_iter().enumerate().map(|(j,i)|(i,j)).collect()}
}
pub fn evaluate(q:&Request)->Result<Metrics,String>{
 if q.frames.is_empty()||q.frames.len()>600{return Err("frame budget".into())}
 let(mut g,mut p)=(BTreeMap::new(),BTreeMap::new());let mut last=None;
 for f in &q.frames{if last.is_some_and(|x|f.frame<=x)||f.truth.len()>128||f.predicted.len()>128{return Err("frame order/count".into())}last=Some(f.frame);
 for (r,ids) in [(&f.truth,&mut g),(&f.predicted,&mut p)]{let mut seen=BTreeSet::new();for b in r{if b.id==0||!valid(b.bbox)||!seen.insert(b.id){return Err("invalid or duplicate identity".into())}let n=ids.len();ids.entry(b.id).or_insert(n);}}
 }
 let(n,m)=(g.len(),p.len());if n>512||m>512{return Err("identity budget".into())}
 let mut gc=vec![0usize;n];let mut pc=vec![0usize;m];let mut potential=vec![vec![0.;m];n];let mut idpotential=potential.clone();let mut cache=vec![];
 for f in &q.frames{let a:Vec<_>=f.truth.iter().map(|x|g[&x.id]).collect();let b:Vec<_>=f.predicted.iter().map(|x|p[&x.id]).collect();
 for &i in &a{gc[i]+=1}for &j in &b{pc[j]+=1}
 let sim:Vec<Vec<f64>>=f.truth.iter().map(|x|f.predicted.iter().map(|y|iou(x.bbox,y.bbox)).collect()).collect();
 let rs:Vec<f64>=sim.iter().map(|v|v.iter().sum()).collect();let cs:Vec<f64>=(0..b.len()).map(|j|sim.iter().map(|v|v[j]).sum()).collect();
 for(i,&ii)in a.iter().enumerate(){for(j,&jj)in b.iter().enumerate(){let s=sim[i][j];let d=rs[i]+cs[j]-s;if d>f64::EPSILON{potential[ii][jj]+=s/d}if s>=0.5-f64::EPSILON{idpotential[ii][jj]+=1.}}}
 cache.push((a,b,sim));
 }
 let mut alignment=potential;for i in 0..n{for j in 0..m{let v=alignment[i][j];alignment[i][j]=v/(gc[i]as f64+pc[j]as f64-v).max(f64::EPSILON)}}
 let gt=gc.iter().sum::<usize>();let pr=pc.iter().sum::<usize>();
 let idtp=max_assignment(&idpotential,n,m).iter().map(|&(i,j)|idpotential[i][j]as usize).sum::<usize>();
 let(mut hota,mut deta,mut assa)=(vec![],vec![],vec![]);let alpha:Vec<_>=(1..20).map(|i|i as f64/20.).collect();
 let matches:Vec<_>=cache.iter().map(|(a,b,s)|{let scores:Vec<Vec<f64>>=a.iter().enumerate().map(|(i,&ii)|b.iter().enumerate().map(|(j,&jj)|alignment[ii][jj]*s[i][j]).collect()).collect();max_assignment(&scores,a.len(),b.len())}).collect();
 for &t in &alpha{let mut counts=vec![vec![0usize;m];n];let mut tp=0usize;
 for ((a,b,s),pairs) in cache.iter().zip(&matches){for &(i,j) in pairs{if s[i][j]>=t-f64::EPSILON{counts[a[i]][b[j]]+=1;tp+=1}}}
 let da=tp as f64/(gt+pr-tp).max(1)as f64;let mut av=0.;
 for i in 0..n{for j in 0..m{let k=counts[i][j];if k>0{av+=k as f64*k as f64/(gc[i]+pc[j]-k)as f64}}}
 let aa=av/tp.max(1)as f64;deta.push(da);assa.push(aa);hota.push((da*aa).sqrt());
 }
 let mean=|a:&[f64]|a.iter().sum::<f64>()/a.len()as f64;
 Ok(Metrics{hota:mean(&hota),deta:mean(&deta),assa:mean(&assa),idf1:2.*idtp as f64/(gt+pr).max(1)as f64,idtp,idfp:pr-idtp,idfn:gt-idtp,alpha,hota_by_alpha:hota,deta_by_alpha:deta,assa_by_alpha:assa,scope:"native HOTA/IDF1 on preprocessed box sequences; compare with TrackEval, not official dataset leaderboard"})
}
#[cfg(test)]mod tests{use super::*;
 fn b(id:u64)->BoxId{BoxId{id,bbox:[0.,0.,1.,1.]}}
 #[test]fn perfect(){let q=Request{frames:vec![Frame{frame:1,truth:vec![b(1)],predicted:vec![b(2)]},Frame{frame:2,truth:vec![b(1)],predicted:vec![b(2)]}]};let a=evaluate(&q).unwrap();assert_eq!(a.hota,1.);assert_eq!(a.idf1,1.)}
 #[test]fn switch(){let q=Request{frames:vec![Frame{frame:1,truth:vec![b(1)],predicted:vec![b(2)]},Frame{frame:2,truth:vec![b(1)],predicted:vec![b(3)]}]};let a=evaluate(&q).unwrap();assert!((a.hota-0.5f64.sqrt()).abs()<1e-12);assert_eq!(a.idf1,0.5)}
 #[test]fn empty_prediction(){let q=Request{frames:vec![Frame{frame:1,truth:vec![b(1)],predicted:vec![]}]};let a=evaluate(&q).unwrap();assert_eq!(a.hota,0.);assert_eq!(a.idfn,1)}
}
