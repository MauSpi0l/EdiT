//! Independent dual lower-bound certificate for optional bipartite assignment.
//! Real columns capacity one, each row has a private unmatched alternative.
//! Integer prices provide exact certificates for quantized costs; floating
//! input accepted only if strict dominance survives the quantization error.
#[derive(Default,Debug)]pub struct Stats{pub passes:usize,pub rounds:usize,pub certified:usize,pub avoided_cells:usize}
const SCALE:f64=1_000_000_000.;
const LIMIT:usize=8;
/// Fast price update on oversubscribed columns, then certify all original
/// costs using outward conservative fixed-point intervals.
pub fn certify(a:&[Vec<f64>],m:usize,unmatched:f64,stats:&mut Stats)->Option<Vec<usize>>{
 let n=a.len();if n==0||m==0||n>128||m>32||!unmatched.is_finite()||unmatched<=0.{return None}
 if a.iter().any(|r|r.len()<m||r[..m].iter().any(|v|!v.is_finite()||v.abs()>1e6)){return None}
 stats.passes+=1;
 let mut prices=vec![0i64;m];let mut chosen=vec![m;n];let mut bids=vec![(0i64,0i64,0usize);m];
 let dummy=(unmatched*SCALE).round()as i64;
 let q:Vec<Vec<i64>>=a.iter().map(|r|r[..m].iter().map(|x|(x*SCALE).round()as i64).collect()).collect();
 for _ in 0..LIMIT{
 stats.rounds+=1;bids.fill((0,0,0));
 for(i,row)in q.iter().enumerate(){let(mut best,mut second,mut col)=(dummy,dummy,m);
 for(j,&x)in row.iter().enumerate(){let v=x+prices[j];if v<best{second=best;best=v;col=j}else if v<second{second=v}}
 chosen[i]=col;if col<m{let b=second-best;let e=&mut bids[col];e.2+=1;if b>e.0{e.1=e.0;e.0=b}else if b>e.1{e.1=b}}
 }
 if bids.iter().all(|x|x.2<=1){
 // A price on an unused column violates complementary slackness.
 if bids.iter().enumerate().any(|(j,x)|x.2==0&&prices[j]!=0){return None}
 // Compare original costs via exact integer intervals. Each rounding
 // contributes <=0.5 tick (plus conservative conversion margin).
 // Require strict >2 tick margin to exclude alternative float optima.
 for(i,row)in q.iter().enumerate(){let j=chosen[i];let v=if j<m{row[j]+prices[j]}else{dummy};
 if j<m&&dummy-v<=2{return None}
 for(k,&x)in row.iter().enumerate(){if k!=j&&x+prices[k]-v<=2{return None}}
 }
 stats.certified+=1;stats.avoided_cells+=n*m;return Some(chosen)
 }
 for(j,&(_,second,count))in bids.iter().enumerate(){if count>1{prices[j]=prices[j].checked_add(second.max(1)+3)?;if prices[j]>2_000_000_000_000_000{return None}}}
 }
 None
}
#[cfg(test)]mod tests{use super::*;
#[test]fn priced_conflict(){let a=vec![vec![0.1,0.4],vec![0.2,0.25]];let mut s=Stats::default();assert_eq!(certify(&a,2,0.9,&mut s),Some(vec![0,1]));assert!(s.rounds>1)}
#[test]fn ties_fall_back(){let a=vec![vec![0.1,0.1],vec![0.1,0.1]];assert!(certify(&a,2,0.9,&mut Stats::default()).is_none())}
#[test]fn random_objective(){let mut seed=29u64;let mut hits=0;for n in 1..=16{for m in 1..=16{for _ in 0..8{let mut a=vec![vec![0.9;m+n];n];for row in &mut a{for x in &mut row[..m]{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);*x=if seed>>62==0{1e6}else{((seed>>32)%100003)as f64/100000.}}}
 if let Some(p)=certify(&a,m,0.9,&mut Stats::default()){let d=crate::multi_tracking::assign(&a);let cost=|v:Vec<usize>|v.iter().enumerate().map(|(i,&j)|if j<m{a[i][j]}else{0.9}).sum::<f64>();assert!((cost(p)-cost(d)).abs()<1e-10);hits+=1}
 }}}assert!(hits>100)}
}
