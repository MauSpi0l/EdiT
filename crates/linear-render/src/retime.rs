//! Source-time mapping in timeline-local frame coordinates. Rates integrate analytically.
use douno_core::{Clip,OutputProfile,Result};
use serde::{Deserialize,Serialize};
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]pub struct RateKey{pub frame:u64,pub rate:f64}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Ramp{pub keys:Vec<RateKey>}
impl Ramp{
 pub fn validate(&self)->Result<()>{if self.keys.is_empty()||self.keys.len()>4096||self.keys[0].frame!=0||self.keys.windows(2).any(|x|x[0].frame>=x[1].frame)||self.keys.iter().any(|x|!x.rate.is_finite()||!(-8.0..=8.0).contains(&x.rate)){return Err("invalid rate curve: first key 0, strictly increasing frames, rates -8..8".into())}Ok(())}
 pub fn integral(&self,f:f64)->f64{let mut sum=0.;for pair in self.keys.windows(2){let a=pair[0];let b=pair[1];let length=(b.frame-a.frame)as f64;let dt=(f-a.frame as f64).clamp(0.,length);sum+=a.rate*dt+(b.rate-a.rate)*dt*dt/(2.*length);if f<=b.frame as f64{return sum}}let last=self.keys[self.keys.len()-1];sum+last.rate*(f-last.frame as f64).max(0.)}
 pub fn bounds(&self,last:u64)->(f64,f64){let mut lo=0f64;let mut hi=0f64;let mut add=|f:f64|{let y=self.integral(f);lo=lo.min(y);hi=hi.max(y);};add(last as f64);for w in self.keys.windows(2){if w[0].frame>last{break}add(w[0].frame as f64);if w[1].frame<=last{add(w[1].frame as f64)}let d=w[1].rate-w[0].rate;if d!=0.{let t=-w[0].rate/d;if t>0.&&t<1.{let f=w[0].frame as f64+t*(w[1].frame-w[0].frame)as f64;if f<=last as f64{add(f)}}}}(lo,hi)}
}
pub fn sample(p:&OutputProfile,c:&Clip,r:Option<&Ramp>,f:u64)->Result<u64>{if f>=c.frames{return Err("retime outside clip".into())}if let Some(r)=r{let s=c.source_start as f64+r.integral(f as f64)*douno_core::SR as f64*p.fps.den as f64/p.fps.num as f64;if !s.is_finite()||s<0.||s>=u64::MAX as f64{return Err("retime outside source".into())}Ok(s.floor()as u64)}else{c.source_start.checked_add(p.samples_at(f)).ok_or_else(||"source time overflow".into())}}
#[cfg(test)]mod tests{use super::*;#[test]fn ramp_area(){let r=Ramp{keys:vec![RateKey{frame:0,rate:1.},RateKey{frame:10,rate:3.}]};assert_eq!(r.integral(5.),7.5);assert_eq!(r.integral(10.),20.);assert_eq!(r.integral(20.),50.);}#[test]fn reversal_extremum(){let r=Ramp{keys:vec![RateKey{frame:0,rate:2.},RateKey{frame:10,rate:-2.}]};assert_eq!(r.bounds(10),(0.,5.));}}
