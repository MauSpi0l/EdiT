//! Evidence-only narrowband mains-tone diagnostic. 50/60Hz families;
//! intentional bass is not a defect. No automatic notch or denoising.
#![forbid(unsafe_code)]
use super::*;
const N:usize=24000;const FS:f64=48000.;
const TONES:[f64;4]=[50.,60.,100.,120.];
#[derive(Clone,Debug,Serialize)]
pub struct Evidence{pub hz:f64,pub quiet_blocks:usize,pub active_blocks:usize,pub quiet_persistence:f64,pub active_persistence:f64,pub quiet_median_tone_dbfs:f64,pub review_band:audio_dsp::Band}
#[derive(Clone,Debug,Serialize)]
pub struct Diagnosis{pub blocks:usize,pub quiet_blocks:usize,pub active_blocks:usize,pub candidates:Vec<Evidence>}
fn db(e:f64)->f64{10.*e.max(1e-30).log10()}
fn energy(block:&[[f32;2]])->f64{block.iter().map(|p|(p[0]as f64).powi(2)+(p[1]as f64).powi(2)).sum::<f64>()/(2*N)as f64}
fn tone(block:&[[f32;2]],win:&[f64],hz:f64)->f64{
 let w=2.*std::f64::consts::PI*hz/FS;let c=2.*w.cos();let mut a=[0.;2];let mut b=[0.;2];
 for (p,&v) in block.iter().zip(win){for ch in 0..2{let q=p[ch]as f64*v+c*a[ch]-b[ch];b[ch]=a[ch];a[ch]=q;}}
 ((0..2).map(|i|a[i]*a[i]+b[i]*b[i]-c*a[i]*b[i]).sum::<f64>()/(0.25*(N as f64).powi(2))).max(0.)
}
pub fn diagnose(x:&[[f32;2]],r:&Runner)->Result<Diagnosis>{
 if x.is_empty()||x.len()>30*48000{return Err(err("Invalid hum diagnostic range"))}
 if x.iter().flatten().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid hum sample"))}
 let energies:Vec<_>=x.chunks_exact(N).map(energy).collect();let mut levels:Vec<_>=energies.iter().copied().map(db).collect();levels.sort_by(f64::total_cmp);
 let mut out=Diagnosis{blocks:levels.len(),quiet_blocks:0,active_blocks:0,candidates:vec![]};
 if levels.len()<6{return Ok(out)}
 let p90=levels[((levels.len()-1)as f64*0.9).round()as usize];if p90< -60.{return Ok(out)}
 let quiet:Vec<_>=energies.iter().enumerate().filter(|(_,e)|db(**e)>=-75.&&db(**e)<=p90-12.).map(|(i,_)|i).collect();
 let active:Vec<_>=energies.iter().enumerate().filter(|(_,e)|db(**e)>=p90-6.).map(|(i,_)|i).collect();
 out.quiet_blocks=quiet.len();out.active_blocks=active.len();
 if quiet.len()<3||active.len()<3{return Ok(out)}
 let win:Vec<_>=(0..N).map(|i|0.5-0.5*(2.*std::f64::consts::PI*i as f64/N as f64).cos()).collect();
 for hz in TONES{
  let mut q=vec![];let mut active_hits=0;
  for &i in quiet.iter().chain(&active){
   r.check()?;let block=&x[i*N..(i+1)*N];let e=tone(block,&win,hz);
   let side=(tone(block,&win,hz-6.)+tone(block,&win,hz+6.))/2.;
   let is_quiet=db(energies[i])<=p90-12.;
   // Quiet tone must dominate enough to distinguish from broad noise;
   // active tone only needs narrow prominence and non-negligible energy.
   if db(e)-db(side)>12.&&e/energies[i].max(1e-30)>=if is_quiet{0.15}else{0.001}{if is_quiet{q.push(db(e))}else{active_hits+=1}}
  }
  if q.len()*4>=quiet.len()*3&&active_hits*2>=active.len(){
   q.sort_by(f64::total_cmp);out.candidates.push(Evidence{hz,quiet_blocks:quiet.len(),active_blocks:active.len(),quiet_persistence:q.len()as f64/quiet.len()as f64,active_persistence:active_hits as f64/active.len()as f64,quiet_median_tone_dbfs:q[q.len()/2],review_band:audio_dsp::Band{hz,q:8.,db:-3.}});
  }
 }
 Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn persistent_60hz_with_separated_activity(){let r=Runner::default();let x:Vec<_>=(0..288000).map(|i|{let t=i as f64/FS;let h=0.02*(2.*std::f64::consts::PI*60.*t).sin();let v=if i<144000{h}else{h+0.2*(2.*std::f64::consts::PI*997.*t).sin()};[v as f32,v as f32]}).collect();let a=diagnose(&x,&r).unwrap();assert!(a.candidates.iter().any(|v|v.hz==60.));assert!(!a.candidates.iter().any(|v|v.hz==50.));}
 #[test]fn sustained_music_tone_does_not_imply_hum(){let r=Runner::default();let x:Vec<_>=(0..288000).map(|i|{let v=(0.1*(2.*std::f64::consts::PI*60.*i as f64/FS).sin())as f32;[v,v]}).collect();assert!(diagnose(&x,&r).unwrap().candidates.is_empty());assert!(diagnose(&vec![[0.;2];N*6],&r).unwrap().candidates.is_empty());}
}
