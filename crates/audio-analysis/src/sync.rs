//! Bounded, multi-anchor normalized cross correlation. Offset convention: target index minus reference index.
use crate::fft::Fft;
use serde::{Serialize,Deserialize};
pub const RATE:usize=8000;
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Anchor {pub reference_sample:u64,pub offset_samples:f64,pub score:f64,pub margin:f64,pub accepted:bool}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Alignment{pub status:String,pub offset_samples:f64,pub drift_ppm:f64,pub residual_samples:f64,pub anchors:Vec<Anchor>}
/// Search a two-second (or shorter) reference window against a bounded target interval. Mean-removed reference, FFT convolution, local target normalization.
pub fn anchor(reference:&[f32],target:&[f32],reference_start:u64,target_start:u64)->Option<Anchor>{
 let m=reference.len();if !(RATE..=2*RATE).contains(&m)||target.len()<m||target.len()>62*RATE||reference.iter().chain(target).any(|v|!v.is_finite()||v.abs()>16.){return None}
 let mean=reference.iter().map(|&x|x as f64).sum::<f64>()/m as f64;
 let power=reference.iter().map(|&x|(x as f64-mean).powi(2)).sum::<f64>();if power/(m as f64)<1e-8{return None}
 let n=(m+target.len()-1).next_power_of_two();let fft=Fft::new(n);let mut a=vec![(0.,0.);n];let mut b=vec![(0.,0.);n];for(i,&x)in reference.iter().rev().enumerate(){a[i].0=(x as f64-mean)as f32;}for(i,&x)in target.iter().enumerate(){b[i].0=x;}
 fft.forward(&mut a);fft.forward(&mut b);for (x,y) in a.iter_mut().zip(b.iter()){let(r,i)=*x;*x=(r*y.0-i*y.1,-(r*y.1+i*y.0));}fft.forward(&mut a);
 let mut sums=vec![0.;target.len()+1];let mut sq=sums.clone();for(i,&v)in target.iter().enumerate(){let v=v as f64;sums[i+1]=sums[i]+v;sq[i+1]=sq[i]+v*v;}
 let scores:Vec<f64>=(0..=target.len()-m).map(|j|{let s=sums[j+m]-sums[j];let p=sq[j+m]-sq[j]-s*s/m as f64;if p/(m as f64)<=1e-8{0.}else{(a[j+m-1].0 as f64/n as f64/(p*power).sqrt()).abs().min(1.)}}).collect();
 let best=(0..scores.len()).max_by(|&i,&j|scores[i].total_cmp(&scores[j]))?;let score=scores[best];let second=scores.iter().enumerate().filter(|(i,_)|i.abs_diff(best)>RATE/50).map(|(_,v)|*v).fold(0.,f64::max);let margin=score-second;
 let fraction=if best>0&&best+1<scores.len(){let(a,b,c)=(scores[best-1],score,scores[best+1]);let d=a-2.*b+c;if d.abs()>1e-9{(0.5*(a-c)/d).clamp(-0.5,0.5)}else{0.}}else{0.};
 Some(Anchor{reference_sample:reference_start+m as u64/2,offset_samples:target_start as f64+best as f64+fraction-reference_start as f64,score,margin,accepted:score>=0.48&&margin>=0.08&&best>0&&best+1<scores.len()})
}
fn median(mut a:Vec<f64>)->f64{a.sort_by(f64::total_cmp);let n=a.len();if n%2==1{a[n/2]}else{(a[n/2-1]+a[n/2])*0.5}}
/// Require >=3 unambiguous anchors and a consistent linear mapping. Never authorize discontinuous matches.
pub fn fit(anchors:Vec<Anchor>)->Alignment{let good:Vec<_>=anchors.iter().filter(|a|a.accepted&&a.offset_samples.is_finite()).collect();let mut out=Alignment{status:"insufficient_evidence".into(),offset_samples:0.,drift_ppm:0.,residual_samples:0.,anchors:anchors.clone()};if good.len()<3{return out}
 let mut slopes=vec![];let mut min=u64::MAX;let mut max=0;for(i,a)in good.iter().enumerate(){min=min.min(a.reference_sample);max=max.max(a.reference_sample);for b in good.iter().skip(i+1){let dx=b.reference_sample as f64-a.reference_sample as f64;if dx.abs()>=RATE as f64{slopes.push((b.offset_samples-a.offset_samples)/dx);}}}
 if slopes.is_empty(){return out}let slope=median(slopes);let intercept=median(good.iter().map(|a|a.offset_samples-slope*a.reference_sample as f64).collect());let residual=good.iter().map(|a|(a.offset_samples-intercept-slope*a.reference_sample as f64).abs()).fold(0.,f64::max);let constant=median(good.iter().map(|a|a.offset_samples).collect());let constant_error=good.iter().map(|a|(a.offset_samples-constant).abs()).fold(0.,f64::max);out.offset_samples=intercept;out.drift_ppm=slope*1e6;out.residual_samples=residual;
 if constant_error<=RATE as f64*0.001{out.status="constant".into();out.offset_samples=constant;out.residual_samples=constant_error;}else if max-min>=10*RATE as u64&&residual<=RATE as f64*0.002&&slope.abs()<=0.002{out.status="linear_drift".into();}else{out.status="inconsistent".into();}out
}
#[cfg(test)]mod tests{use super::*;fn noise(n:usize)->Vec<f32>{let mut s=12345u32;(0..n).map(|_|{s^=s<<13;s^=s>>17;s^=s<<5;(s as f32/u32::MAX as f32-0.5)*0.8}).collect()}
#[test]fn offset_and_polarity(){let r=noise(2*RATE);let mut t=vec![0.;1733];t.extend(r.iter().map(|v|-0.5*v+0.1));t.extend(vec![0.;300]);let a=anchor(&r,&t,0,0).unwrap();assert!(a.accepted);assert!((a.offset_samples-1733.).abs()<0.1);}
#[test]fn silence(){assert!(anchor(&vec![0.;RATE],&vec![0.;2*RATE],0,0).is_none());}
#[test]fn periodic_ambiguous(){let r:Vec<_>=(0..RATE).map(|i|(i as f32*std::f32::consts::TAU/80.).sin()).collect();let mut t=r.clone();t.extend(&r);assert!(!anchor(&r,&t,0,0).unwrap().accepted);}
#[test]fn drift(){let a=(0..5).map(|i|Anchor{reference_sample:i*RATE as u64*5,offset_samples:300.+i as f64*8.,score:0.9,margin:0.5,accepted:true}).collect();let r=fit(a);assert_eq!(r.status,"linear_drift");assert!((r.drift_ppm-200.).abs()<1e-8);}
#[test]fn discontinuity(){let a=(0..5).map(|i|Anchor{reference_sample:i*RATE as u64*5,offset_samples:if i==2{900.}else{100.},score:0.9,margin:0.5,accepted:true}).collect();assert_eq!(fit(a).status,"inconsistent");}}
