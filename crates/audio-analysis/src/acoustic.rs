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
 let theta=0.5*(2.*b).atan2(a-d);let(mut u,mut v)=(theta.cos(),theta.sin());if u.abs()>=v.abs(){if u<0.{u = -u; v = -v;}}else if v<0.{u = -u; v = -v;}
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

// Experimental variance-normalized delayed prediction, independently per channel.
// Four complex taps, two reweighted iterations, ridge, capped subtraction.
// This is a bounded WPE-inspired candidate, not a parity implementation of NARA-WPE.
const FN:usize=1024;const FH:usize=512;const BINS:usize=FN/2+1;const DELAY:usize=4;const TAPS:usize=4;const DIM:usize=2*TAPS;
fn solve(mut a:[[f64;DIM];DIM],mut b:[f64;DIM])->Option<[f64;DIM]>{
 for i in 0..DIM{let pivot=(i..DIM).max_by(|&j,&k|a[j][i].abs().total_cmp(&a[k][i].abs()))?;if a[pivot][i].abs()<1e-12{return None}a.swap(i,pivot);b.swap(i,pivot);let div=a[i][i];for j in i..DIM{a[i][j]/=div;}b[i]/=div;let row=a[i];let rhs=b[i];for j in 0..DIM{if j==i{continue}let m=a[j][i];for k in i..DIM{a[j][k]-=m*row[k];}b[j]-=m*rhs;}}
 if b.iter().all(|v|v.is_finite()){Some(b)}else{None}
}
pub fn delayed_prediction(x:&[Stereo],strength:f32,cancel:&dyn Fn()->bool)->Result<Vec<Stereo>,String>{
 if x.is_empty()||x.len()>48000*30||!x.iter().all(|&v|valid(v))||!(0.0..=1.0).contains(&strength){return Err("invalid delayed-prediction audition".into())}if strength==0.{return Ok(x.to_vec())}
 use crate::fft::Fft;let fft=Fft::new(FN);let w:Vec<_>=(0..FN).map(|i|(0.5-0.5*(std::f32::consts::TAU*(i as f32+0.5)/FN as f32).cos()).sqrt()).collect();
 let frames=x.len().div_ceil(FH)+FN/FH;let start=|f:usize|f as isize*FH as isize-FN as isize;let mut out=vec![[0.;2];x.len()];let mut weight=vec![0f32;x.len()];
 for ch in 0..2{
  let mut z=vec![(0f32,0f32);frames*BINS];let mut work=vec![(0f32,0f32);FN];
  for f in 0..frames{if f%32==0&&cancel(){return Err("cancelled".into())}for j in 0..FN{let i=start(f)+j as isize;work[j]=(if i>=0&&(i as usize)<x.len(){x[i as usize][ch]*w[j]}else{0.},0.);}fft.forward(&mut work);z[f*BINS..(f+1)*BINS].copy_from_slice(&work[..BINS]);}
  let mut clean=z.clone();
  for k in 0..BINS{
   if k%8==0&&cancel(){return Err("cancelled".into())}
   let mean=z.iter().skip(k).step_by(BINS).map(|&(r,i)|f64::from(r).powi(2)+f64::from(i).powi(2)).sum::<f64>()/frames as f64;if mean<1e-10||frames<DELAY+TAPS+8{continue}
   for _ in 0..2{
    let mut a=[[0f64;DIM];DIM];let mut b=[0f64;DIM];
    for f in DELAY+TAPS-1..frames{
     let (yr,yi)=z[f*BINS+k];let (er,ei)=clean[f*BINS+k];let wt=1./(f64::from(er).powi(2)+f64::from(ei).powi(2)).max(mean*0.03);
     let mut r=[0.;DIM];let mut im=[0.;DIM];for t in 0..TAPS{let (u,v)=z[(f-DELAY-t)*BINS+k];r[2*t]=f64::from(u);r[2*t+1] = -f64::from(v);im[2*t]=f64::from(v);im[2*t+1]=f64::from(u);}
     for i in 0..DIM{b[i]+=wt*(r[i]*f64::from(yr)+im[i]*f64::from(yi));for j in 0..DIM{a[i][j]+=wt*(r[i]*r[j]+im[i]*im[j]);}}
    }
    let ridge=(0..DIM).map(|i|a[i][i]).sum::<f64>()*0.02/DIM as f64+1e-8;for i in 0..DIM{a[i][i]+=ridge;}
    if let Some(g)=solve(a,b){for f in DELAY+TAPS-1..frames{let(yr,yi)=z[f*BINS+k];let(mut pr,mut pi)=(0f64,0f64);for t in 0..TAPS{let(u,v)=z[(f-DELAY-t)*BINS+k];pr+=g[2*t]*f64::from(u)-g[2*t+1]*f64::from(v);pi+=g[2*t]*f64::from(v)+g[2*t+1]*f64::from(u);}let cap=(0.7*f64::from(yr.hypot(yi))/pr.hypot(pi).max(1e-15)).min(1.)*f64::from(strength);clean[f*BINS+k]=((f64::from(yr)-cap*pr)as f32,(f64::from(yi)-cap*pi)as f32);}}
   }
  }
  for f in 0..frames{for k in 0..FN{let(r,i)=clean[f*BINS+k.min(FN-k)];work[k]=(r,if k==0||k==FN/2{0.}else if k<FN/2{-i}else{i});}fft.forward(&mut work);for j in 0..FN{let i=start(f)+j as isize;if i>=0&&(i as usize)<x.len(){let i=i as usize;out[i][ch]+=work[j].0*w[j]/FN as f32;if ch==0{weight[i]+=w[j]*w[j];}}}}
 }
 for (i,y)in out.iter_mut().enumerate(){if weight[i]<1e-8{return Err("WOLA support".into())}for v in y{*v/=weight[i];if !v.is_finite()||v.abs()>16.{return Err("prediction amplitude outside budget".into())}}}Ok(out)
}
#[cfg(test)]mod prediction_tests{use super::*;#[test]fn unity_silence_and_finite(){let x:Vec<_>=(0..16001).map(|i|{let v=(i as f32*0.13).sin()*0.2;[v,-v]}).collect();assert_eq!(delayed_prediction(&x,0.,&||false).unwrap(),x);let y=delayed_prediction(&x,0.5,&||false).unwrap();assert_eq!(y.len(),x.len());assert!(y.iter().all(|v|(v[0]+v[1]).abs()<2e-6));let z=vec![[0.;2];14003];assert_eq!(delayed_prediction(&z,1.,&||false).unwrap(),z);assert!(delayed_prediction(&x,1.,&||true).is_err());}}
