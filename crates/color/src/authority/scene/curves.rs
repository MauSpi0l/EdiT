//! CE2.3 curves: FP64 coefficient preparation and one authoritative evaluator.
use crate::authority::Result;
use super::Extrapolation;
use serde::{Serialize,Deserialize};
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Interpolation{Linear,Cubic,Hermite,Pchip}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveSpec{
 pub points:Vec<[f64;2]>,pub interpolation:Interpolation,pub extrapolation:Extrapolation,
 #[serde(default)]pub tangents:Vec<f64>,#[serde(default)]pub periodic:bool,#[serde(default)]pub monotone:bool,
 #[serde(default)]pub no_overshoot:bool,
}
#[derive(Clone,Debug)]
pub struct Curve{xs:Vec<f64>,ys:Vec<f64>,segments:Vec<[f64;4]>,periodic:bool,extrapolation:Extrapolation}
fn slope(h0:f64,h1:f64,d0:f64,d1:f64)->f64{
 if d0==0.||d1==0.||d0.signum()!=d1.signum(){0.}else{let w1=2.*h1+h0;let w2=h1+2.*h0;(w1+w2)/(w1/d0+w2/d1)}
}
fn endpoint(h0:f64,h1:f64,d0:f64,d1:f64)->f64{
 let m=((2.*h0+h1)*d0-h0*d1)/(h0+h1);
 if m.signum()!=d0.signum()||d0==0.{0.}else if d0.signum()!=d1.signum()&&m.abs()>3.*d0.abs(){3.*d0}else{m}
}
fn poly([a,b,c,d]:[f64;4],t:f64)->f64{((d*t+c)*t+b)*t+a}
// derivative extrema on a closed segment: endpoints and vertex of quadratic.
fn derivative_bounds([_,b,c,d]:[f64;4])->[f64;2]{
 let e=b+2.*c+3.*d;let mut lo=b.min(e);let mut hi=b.max(e);
 if d!=0.{let t=-c/(3.*d);if t>0.&&t<1.{let v=b+2.*c*t+3.*d*t*t;lo=lo.min(v);hi=hi.max(v);}}
 [lo,hi]
}
impl CurveSpec{
 pub fn prepare(&self)->Result<Curve>{
  let n=self.points.len();
  if !(2..=256).contains(&n)||self.points.iter().flatten().any(|v|!v.is_finite()||v.abs()>1e12)||self.points.windows(2).any(|p|p[1][0]-p[0][0]<1e-12){return Err("Invalid curve knots".into())}
  let xs:Vec<_>=self.points.iter().map(|p|p[0]).collect();let ys:Vec<_>=self.points.iter().map(|p|p[1]).collect();
  if self.periodic&&ys[0]!=ys[n-1]{return Err("Periodic endpoints must match".into())}
  if self.monotone&&!ys.windows(2).all(|p|p[0]<=p[1])&&!ys.windows(2).all(|p|p[0]>=p[1]){return Err("Nonmonotone knots".into())}
  let h:Vec<_>=xs.windows(2).map(|p|p[1]-p[0]).collect();let d:Vec<_>=ys.windows(2).zip(&h).map(|(p,h)|(p[1]-p[0])/h).collect();
  if self.interpolation!=Interpolation::Hermite&&!self.tangents.is_empty(){return Err("Tangents require Hermite".into())}
  let mut m=vec![0.;n];
  match self.interpolation{
   Interpolation::Linear=>{},
   Interpolation::Hermite=>{if self.tangents.len()!=n||self.tangents.iter().any(|v|!v.is_finite()){return Err("Invalid Hermite tangents".into())}m.copy_from_slice(&self.tangents);if self.periodic&&m[0]!=m[n-1]{return Err("Periodic tangents must match".into())}},
   Interpolation::Cubic=>{m[0]=d[0];m[n-1]=d[n-2];for i in 1..n-1{m[i]=(ys[i+1]-ys[i-1])/(xs[i+1]-xs[i-1]);}if self.periodic{m[0]=(d[0]*h[0]+d[n-2]*h[n-2])/(h[0]+h[n-2]);m[n-1]=m[0];}},
   Interpolation::Pchip=>{if n==2{m.fill(d[0]);}else{m[0]=endpoint(h[0],h[1],d[0],d[1]);m[n-1]=endpoint(h[n-2],h[n-3],d[n-2],d[n-3]);for i in 1..n-1{m[i]=slope(h[i-1],h[i],d[i-1],d[i]);}}if self.periodic{m[0]=slope(h[n-2],h[0],d[n-2],d[0]);m[n-1]=m[0];}}
  }
  let mut segments=Vec::with_capacity(n-1);
  for i in 0..n-1{let delta=ys[i+1]-ys[i];let p=if self.interpolation==Interpolation::Linear{[ys[i],delta,0.,0.]}else{let a=m[i]*h[i];let b=m[i+1]*h[i];[ys[i],a,3.*delta-2.*a-b,-2.*delta+a+b]};
   if p.iter().any(|v|!v.is_finite()){return Err("Curve coefficient overflow".into())}
   if self.monotone||self.no_overshoot{let [lo,hi]=derivative_bounds(p);let tol=1e-12*delta.abs().max(1.);if (delta>0.&&lo< -tol)||(delta<0.&&hi>tol)||(delta==0.&&(lo.abs()>tol||hi.abs()>tol)){return Err("Curve tangent violates shape guarantee".into())}}
   segments.push(p);
  }
  Ok(Curve{xs,ys,segments,periodic:self.periodic,extrapolation:self.extrapolation})
 }
}
impl Curve{
 pub fn sample(&self,mut x:f64)->Result<f64>{
  if !x.is_finite(){return Err("Nonfinite curve coordinate".into())}let n=self.xs.len();let lo=self.xs[0];let hi=self.xs[n-1];
  if self.periodic{x=lo+(x-lo).rem_euclid(hi-lo);}
  let y=if x<lo||x>hi{let (i,k,t)=if x<lo{(0,0,0.)}else{(n-2,n-1,1.)};let [_,b,c,d]=self.segments[i];match self.extrapolation{Extrapolation::Reject=>return Err("Curve outside domain".into()),Extrapolation::Hold=>self.ys[k],Extrapolation::Linear=>self.ys[k]+(x-self.xs[k])*(b+2.*c*t+3.*d*t*t)/(self.xs[i+1]-self.xs[i])}}
  else if x==hi{self.ys[n-1]}else{let i=self.xs.partition_point(|v|*v<=x).saturating_sub(1).min(n-2);poly(self.segments[i],(x-self.xs[i])/(self.xs[i+1]-self.xs[i]))};
  if y.is_finite(){Ok(y)}else{Err("Curve result overflow".into())}
 }
 /// UI must draw these authoritative samples rather than a separate spline.
 pub fn samples(&self,lo:f64,hi:f64,n:usize)->Result<Vec<[f64;2]>>{
  if !(2..=4096).contains(&n)||!lo.is_finite()||!hi.is_finite()||lo>=hi{return Err("Invalid curve sampling range".into())}
  (0..n).map(|i|{let t=i as f64/(n-1)as f64;let x=lo*(1.-t)+hi*t;Ok([x,self.sample(x)?])}).collect()
 }
}
#[cfg(test)]mod tests{
 use super::*;
 fn spec(i:Interpolation)->CurveSpec{CurveSpec{points:vec![[-1.,-2.],[0.,0.],[1.,0.3],[4.,8.]],interpolation:i,extrapolation:Extrapolation::Linear,tangents:vec![],periodic:false,monotone:true,no_overshoot:true}}
 #[test]fn pchip_monotone_and_bounds(){let c=spec(Interpolation::Pchip).prepare().unwrap();let v=c.samples(-1.,4.,4096).unwrap();assert!(v.windows(2).all(|p|p[0][1]<=p[1][1]));for [x,y] in spec(Interpolation::Pchip).points{assert!((c.sample(x).unwrap()-y).abs()<1e-12)}}
 #[test]fn hermite_oracle_and_rejection(){let mut s=spec(Interpolation::Hermite);s.points=vec![[0.,0.],[1.,1.]];s.tangents=vec![0.,0.];let c=s.prepare().unwrap();for i in 0..=1000{let x=i as f64/1000.;assert!((c.sample(x).unwrap()-x*x*(3.-2.*x)).abs()<1e-12);}s.tangents=vec![10.,10.];assert!(s.prepare().is_err());}
 #[test]fn seam_c1(){let mut s=spec(Interpolation::Pchip);s.points=vec![[0.,0.],[0.25,1.],[0.75,-1.],[1.,0.]];s.periodic=true;s.monotone=false;let c=s.prepare().unwrap();let e=1e-6;assert!((c.sample(-e).unwrap()-c.sample(1.-e).unwrap()).abs()<1e-12);let a=(c.sample(0.).unwrap()-c.sample(-e).unwrap())/e;let b=(c.sample(e).unwrap()-c.sample(0.).unwrap())/e;assert!((a-b).abs()<1e-3);}
 #[test]fn linear_extended(){let mut s=spec(Interpolation::Linear);s.points=vec![[0.,0.],[1.,1.]];let c=s.prepare().unwrap();assert_eq!(c.sample(-4.).unwrap(),-4.);assert_eq!(c.sample(32.).unwrap(),32.);}
}

/// A bounded rectilinear two-dimensional transfer surface with explicit extrapolation.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridSpec{pub x:Vec<f64>,pub y:Vec<f64>,pub values:Vec<f64>,pub extrapolation:Extrapolation}
impl GridSpec{
 pub fn validate(&self)->Result<()>{
  let valid=|v:&[f64]|(2..=64).contains(&v.len())&&v.iter().all(|x|x.is_finite()&&x.abs()<=1e12)&&v.windows(2).all(|p|p[1]-p[0]>=1e-12);
  if !valid(&self.x)||!valid(&self.y)||self.values.len()!=self.x.len()*self.y.len()||self.values.iter().any(|v|!v.is_finite()||v.abs()>1e12){return Err("Invalid transfer surface".into())}Ok(())
 }
 pub fn prepare(&self)->Result<Grid>{self.validate()?;Ok(Grid(self.clone()))}
}
#[derive(Clone,Debug)]
pub struct Grid(GridSpec);
impl Grid{
 pub fn sample(&self,x:f64,y:f64)->Result<f64>{
  let g=&self.0;
  let locate=|v:&[f64],mut x:f64|->Result<(usize,f64)>{
   if !x.is_finite(){return Err("Nonfinite surface coordinate".into())}
   if x<v[0]||x>v[v.len()-1]{match g.extrapolation{Extrapolation::Reject=>return Err("Outside transfer surface".into()),Extrapolation::Hold=>x=x.clamp(v[0],v[v.len()-1]),Extrapolation::Linear=>{}}}
   let i=v.partition_point(|z|*z<=x).saturating_sub(1).min(v.len()-2);Ok((i,(x-v[i])/(v[i+1]-v[i])))
  };
  let (i,u)=locate(&g.x,x)?;let(j,v)=locate(&g.y,y)?;let w=g.x.len();let a=g.values[j*w+i];let b=g.values[j*w+i+1];let c=g.values[(j+1)*w+i];let d=g.values[(j+1)*w+i+1];
  let z=(a*(1.-u)+b*u)*(1.-v)+(c*(1.-u)+d*u)*v;if z.is_finite(){Ok(z)}else{Err("Surface overflow".into())}
 }
}
#[cfg(test)]mod grid_tests{use super::*;#[test]fn bilinear_oracle(){let g=GridSpec{x:vec![-1.,2.],y:vec![0.,4.],values:vec![-2.,4.,10.,16.],extrapolation:Extrapolation::Linear}.prepare().unwrap();for i in -20..=40{for j in -20..=40{let x=i as f64/10.;let y=j as f64/10.;assert!((g.sample(x,y).unwrap()-(2.*x+3.*y)).abs()<1e-11);}}}}

/// FP32 backend contract derived from the FP64 prepared polynomial, not a
/// second spline implementation. Reject poorly conditioned quantization.
impl Curve{
 pub fn gpu_pack(&self)->Option<(Vec<[f32;4]>,u32)>{
  if self.periodic||self.extrapolation==Extrapolation::Reject{return None}
  let mut data=Vec::with_capacity(self.segments.len()*2);
  for i in 0..self.segments.len(){
   let bounds=[self.xs[i],self.xs[i+1],self.ys[i],self.ys[i+1]];
   let b=bounds.map(|v|v as f32);let c=self.segments[i].map(|v|v as f32);
   if b.iter().chain(&c).any(|v|!v.is_finite()||v.abs()>1024.)||b[1]-b[0]<1e-4{return None}
   // Require well-resolved knots, otherwise use FP64 reference.
   if (b[0]as f64-bounds[0]).abs().max((b[1]as f64-bounds[1]).abs())>(bounds[1]-bounds[0])*1e-5{return None}
   data.push(b);data.push(c);
  }
  Some((data,if self.extrapolation==Extrapolation::Hold{1}else{0}))
 }
}
