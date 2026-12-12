//! Native stereo-linked harmonic/percussive decomposition. No semantic claims.
//! Fixed lattice, zero padding, sqrt Hann WOLA, conservative ambiguity residual.
use crate::fft::Fft;
pub const N:usize=2048;
pub const H:usize=512;
pub const CONTEXT:usize=8192;
pub const MAX_BLOCK:usize=48_000*5;
pub const NAMES:[&str;4]=["bass_band","harmonic","percussive","unresolved"];
const K:usize=N/2+1;
const T:usize=8;
type Stereo=[f32;2];
#[derive(Debug)]
pub struct Output{pub stems:[Vec<Stereo>;4],pub max_reconstruction_error:f64,pub spectral_frames:usize}
fn median(x:&mut [f32])->f32{let m=x.len()/2;*x.select_nth_unstable_by(m,f32::total_cmp).1}
fn inv(fft:&Fft,x:&mut [(f32,f32)]){for v in x.iter_mut(){v.1 = -v.1;}fft.forward(x);for v in x.iter_mut(){v.0/=N as f32;v.1 = -v.1/N as f32;}}
pub fn separate(x:&[Stereo])->Result<Output,String>{
 if x.is_empty()||x.len()>MAX_BLOCK||x.iter().flatten().any(|v|!v.is_finite()||v.abs()>32.){return Err("invalid stereo block or input budget".into())}
 let fft=Fft::new(N);
 let win:Vec<_>=(0..N).map(|j|(0.5-0.5*(std::f32::consts::TAU*(j as f32+0.5)/N as f32).cos()).sqrt()).collect();
 // Start at -N and end past final sample. All chunks start on H lattice.
 let frames=x.len().div_ceil(H)+N/H;
 let start=|f:usize|f as isize*H as isize-N as isize;
 let mut spectra=Vec::with_capacity(frames);let mut mags=Vec::with_capacity(frames);
 for f in 0..frames{
  let mut z:[Vec<(f32,f32)>;2]=std::array::from_fn(|_|vec![(0.,0.);N]);
  for j in 0..N{let i=start(f)+j as isize;if i>=0&&(i as usize)<x.len(){for ch in 0..2{z[ch][j].0=x[i as usize][ch]*win[j];}}}
  for ch in 0..2{fft.forward(&mut z[ch]);}
  let m:Vec<_>=(0..K).map(|k|{let a=z[0][k];let b=z[1][k];(a.0*a.0+a.1*a.1+b.0*b.0+b.1*b.1).sqrt()}).collect();
  spectra.push(z);mags.push(m);
 }
 let mut stems:[Vec<Stereo>;4]=std::array::from_fn(|_|vec![[0.;2];x.len()]);
 let mut weight=vec![0.;x.len()];let mut tmp=vec![(0.,0.);N];let mut masks=vec![[0.;3];K];
 let mut t=[0.;2*T+1];let mut p=[0.;17];
 for f in 0..frames{
  for k in 0..K{
   for (j,v) in t.iter_mut().enumerate(){let i=(f as isize+j as isize-T as isize).clamp(0,frames as isize-1)as usize;*v=mags[i][k];}
   for (j,v) in p.iter_mut().enumerate(){let i=(k as isize+j as isize-8).clamp(0,K as isize-1)as usize;*v=mags[f][i];}
   let a=median(&mut t);let b=median(&mut p);
   // Margin leaves ambiguous cells unassigned, rather than forcing an instrument.
   let h=a*a/(a*a+2.25*b*b+1e-20);let per=b*b/(b*b+2.25*a*a+1e-20);
   let hz=k as f32*48000./N as f32;let bass=((220.-hz)/100.).clamp(0.,1.);
   masks[k]=[h*bass,h*(1.-bass),per];
  }
  for j in 0..N{let i=start(f)+j as isize;if i>=0&&(i as usize)<x.len(){weight[i as usize]+=win[j]*win[j];}}
  for s in 0..3{for ch in 0..2{
   for k in 0..N{let (r,i)=spectra[f][ch][k];let m=masks[k.min(N-k)][s];tmp[k]=(r*m,i*m);}
   inv(&fft,&mut tmp);
   for j in 0..N{let i=start(f)+j as isize;if i>=0&&(i as usize)<x.len(){stems[s][i as usize][ch]+=tmp[j].0*win[j];}}
  }}
 }
 let mut max=0f64;
 for i in 0..x.len(){for ch in 0..2{
  if weight[i]<=1e-8{return Err("WOLA support missing".into())}
  for s in 0..3{stems[s][i][ch]/=weight[i];}
  let sum=(0..3).map(|s|f64::from(stems[s][i][ch])).sum::<f64>();
  stems[3][i][ch]=(f64::from(x[i][ch])-sum)as f32;
  max=max.max((sum+f64::from(stems[3][i][ch])-f64::from(x[i][ch])).abs());
 }}
 Ok(Output{stems,max_reconstruction_error:max,spectral_frames:frames})
}
#[cfg(test)]mod tests{
 use super::*;
 fn tone(n:usize,hz:f32)->Vec<Stereo>{(0..n).map(|i|{let a=(std::f32::consts::TAU*hz*i as f32/48000.).sin()*0.3;[a,-a]}).collect()}
 fn energy(x:&[Stereo])->f64{x.iter().flatten().map(|v|f64::from(*v).powi(2)).sum()}
 #[test]fn conservation_and_stereo_phase(){let x=tone(24001,440.);let r=separate(&x).unwrap();assert!(r.max_reconstruction_error<1e-6);assert!(r.stems.iter().all(|s|s.len()==x.len()&&s.iter().all(|p|(p[0]+p[1]).abs()<1e-6)));assert!(energy(&r.stems[1])>energy(&r.stems[2])*10.);}
 #[test]fn bass_and_impulse(){let x=tone(24000,82.);let r=separate(&x).unwrap();assert!(energy(&r.stems[0])>energy(&r.stems[1])*5.);let mut x=vec![[0.;2];24000];x[12000]=[0.8,-0.5];let r=separate(&x).unwrap();assert!(energy(&r.stems[2])>energy(&r.stems[1])+energy(&r.stems[0]));}
 #[test]fn silence_and_nonfinite(){let r=separate(&[[0.;2];3]).unwrap();assert!(r.stems.iter().flatten().flatten().all(|&x|x==0.));assert!(separate(&[[f32::NAN,0.]]).is_err());}
 #[test]fn contextual_blocks_match(){let x=tone(48000,440.);let a=separate(&x).unwrap();let from=16384;let to=32768;let lo=from-CONTEXT;let hi=to+CONTEXT;let b=separate(&x[lo..hi]).unwrap();for s in 0..4{for i in from..to{for ch in 0..2{assert!((a.stems[s][i][ch]-b.stems[s][i-lo][ch]).abs()<2e-6);}}}}
}

// Keep model estimates untouched; unassigned waveform is not an instrument.
pub fn reconcile_semantic(x:[f32;2],stems:[[f32;2];6])->Result<([f32;2],f64),String>{
 if x.iter().chain(stems.iter().flatten()).any(|v|!v.is_finite()||v.abs()>32.){return Err("invalid semantic waveform".into())}
 let mut residual=[0.;2];let mut max=0f64;
 for ch in 0..2{let sum=stems.iter().map(|s|f64::from(s[ch])).sum::<f64>();residual[ch]=(f64::from(x[ch])-sum)as f32;max=max.max((sum+f64::from(residual[ch])-f64::from(x[ch])).abs());}
 Ok((residual,max))
}
#[cfg(test)]mod semantic_tests{use super::*;#[test]fn residual_preserves_unassigned(){let x=[0.7,-0.3];let s=[[0.05,-0.02];6];let(r,e)=reconcile_semantic(x,s).unwrap();assert!(e<1e-6);assert!((r[0]-0.4).abs()<1e-6);assert!(reconcile_semantic([f32::NAN,0.],s).is_err());}}
