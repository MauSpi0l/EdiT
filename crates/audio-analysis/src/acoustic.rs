//! E15.2: calibrated two-source spatial demixing, and bounded known-room inverse.
//! No blind or biometric speaker identification. Fixed instantaneous stereo model.
#![forbid(unsafe_code)]
pub type Stereo=[f32;2];
fn valid(x:Stereo)->bool{x.iter().all(|v|v.is_finite()&&v.abs()<=16.)}
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub struct SpatialFit{pub mixing:[[f64;2];2],pub determinant:f64,pub condition:f64,pub calibration_error:[f64;2]}
fn direction(x:&[Stereo])->Result<([f64;2],f64),String>{
 if !(12000..=480000).contains(&x.len())||x.iter().any(|&v|!valid(v)){return Err("invalid isolated speaker calibration".into())}
 let(mut a,mut b,mut d)=(0.,0.,0.);for v in x{a+=f64::from(v[0]).powi(2);d+=f64::from(v[1]).powi(2);b+=f64::from(v[0])*f64::from(v[1]);}
 let trace=a+d;if trace<1e-4{return Err("silent calibration".into())}
 let disc=(a-d).hypot(2.*b);let l=(trace+disc)*0.5;let err=(trace-l).max(0.)/trace;
 if err>0.01{return Err("calibration not rank one; moving or mixed speaker".into())}
 let theta=0.5*(2.*b).atan2(a-d);let(mut u,mut v)=(theta.cos(),theta.sin());if u.abs()>=v.abs(){if u<0.{u=-u;v=-v;}}else if v<0.{u=-u;v=-v;}
 Ok(([u,v],err))
}
pub fn fit(a:&[Stereo],b:&[Stereo])->Result<SpatialFit,String>{
 let(u,ea)=direction(a)?;let(v,eb)=direction(b)?;
 // Verify each calibration half yields the same spatial direction.
 for (x,z) in [(a,u),(b,v)]{if x.len()<24000{return Err("need >=0.5 seconds per speaker".into())}for y in [&x[..x.len()/2],&x[x.len()/2..]]{let(q,_)=direction(y)?;if (q[0]*z[0]+q[1]*z[1]).abs()<0.995{return Err("speaker spatial direction unstable".into())}}}
 let det=u[0]*v[1]-u[1]*v[0];let dot=(u[0]*v[0]+u[1]*v[1]).abs();let condition=((1.+dot)/(1.-dot).max(1e-12)).sqrt();
 if det.abs()<0.35||condition>5.5{return Err("spatially indistinguishable speakers; refuse demix".into())}
 Ok(SpatialFit{mixing:[[u[0],v[0]],[u[1],v[1]]],determinant:det,condition,calibration_error:[ea,eb]})
}
pub fn separate(x:Stereo,f:&SpatialFit)->Result<([Stereo;2],Stereo),String>{
 if !valid(x){return Err("invalid spatial sample".into())}let m=f.mixing;let a=(m[1][1]*f64::from(x[0])-m[0][1]*f64::from(x[1]))/f.determinant;let b=(-m[1][0]*f64::from(x[0])+m[0][0]*f64::from(x[1]))/f.determinant;
 let y=[[ (m[0][0]*a)as f32,(m[1][0]*a)as f32],[(m[0][1]*b)as f32,(m[1][1]*b)as f32]];
 let r=std::array::from_fn(|i|(f64::from(x[i])-f64::from(y[0][i])-f64::from(y[1][i]))as f32);
 if !valid(y[0])||!valid(y[1])||!valid(r){return Err("demix amplitude exceeds budget".into())}Ok((y,r))
}
#[derive(Clone,Copy,Debug,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tap{pub delay_samples:usize,pub gain:f64}
pub struct RoomInverse{taps:Vec<Tap>,history:Vec<[f64;2]>,pos:usize}
impl RoomInverse{
 pub fn new(taps:Vec<Tap>)->Result<Self,String>{
  if taps.is_empty()||taps.len()>32||taps.iter().any(|t|!(1..=24000).contains(&t.delay_samples)||!t.gain.is_finite())||taps.iter().map(|t|t.gain.abs()).sum::<f64>()>0.8{return Err("unstable or unsupported known room response".into())}
  let mut taps=taps;taps.sort_by_key(|t|t.delay_samples);if taps.windows(2).any(|w|w[0].delay_samples==w[1].delay_samples){return Err("duplicate reflection delay".into())}let n=taps.last().unwrap().delay_samples+1;
  Ok(Self{taps,history:vec![[0.;2];n],pos:0})
 }
 pub fn sample(&mut self,x:Stereo)->Result<Stereo,String>{
  if !valid(x){return Err("invalid room sample".into())}let mut y=x.map(f64::from);let n=self.history.len();
  for t in &self.taps{let i=(self.pos+n-t.delay_samples)%n;for ch in 0..2{y[ch]-=t.gain*self.history[i][ch];}}
  let out=y.map(|v|v as f32);if !valid(out){return Err("room inverse amplification outside budget".into())}self.history[self.pos]=y;self.pos=(self.pos+1)%n;Ok(out)
 }
}
#[cfg(test)]mod tests{use super::*;
 fn signal(n:usize,v:Stereo)->Vec<Stereo>{(0..n).map(|i|{let x=(i as f32*0.071).sin()*0.3;[x*v[0],x*v[1]]}).collect()}
 #[test]fn spatial_exact_and_reject(){let a=signal(24000,[1.,0.3]);let b=signal(24000,[0.2,1.]);let f=fit(&a,&b).unwrap();let(s,r)=separate([0.14,0.23],&f).unwrap();for ch in 0..2{assert!((s[0][ch]+s[1][ch]+r[ch]-[0.14,0.23][ch]).abs()<1e-6);}assert!(fit(&a,&a).is_err());}
 #[test]fn multiple_reflections(){let taps=vec![Tap{delay_samples:13,gain:0.3},Tap{delay_samples:39,gain:-0.2}];let mut f=RoomInverse::new(taps.clone()).unwrap();let x=signal(2000,[1.,-0.7]);for i in 0..x.len(){let mut y=x[i];for t in &taps{if i>=t.delay_samples{for ch in 0..2{y[ch]+=(t.gain*f64::from(x[i-t.delay_samples][ch]))as f32;}}}let z=f.sample(y).unwrap();assert!((z[0]-x[i][0]).abs()<1e-6);}assert!(RoomInverse::new(vec![Tap{delay_samples:1,gain:0.9}]).is_err());}
}
