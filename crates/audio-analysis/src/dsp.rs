//! Bounded mono f32 little-endian STFT restoration, 48 kHz. Noise-only calibration is explicit.
use crate::fft::Fft;
use std::io::{self,Read,Write};
const N:usize=1024; const H:usize=N/2;
fn invalid(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s)}
fn read_hop(r:&mut impl Read,b:&mut [f32])->io::Result<usize>{b.fill(0.);let mut n=0;for v in b{let mut bytes=[0;4];let mut k=0;while k<4{let a=r.read(&mut bytes[k..])?;if a==0{if k!=0{return Err(invalid("partial f32 sample"))}return Ok(n)}k+=a;}*v=f32::from_le_bytes(bytes);if !v.is_finite()||v.abs()>16.{return Err(invalid("invalid PCM"))}n+=1;}Ok(n)}
fn spectrum(fft:&Fft,x:&[f32],w:&[f32],a:&mut [(f32,f32)]){for i in 0..N{a[i]=(x[i]*w[i],0.);}fft.forward(a);}
/// Single known echo inverse. This is NOT blind room dereverberation.
pub struct Echo{ring:Vec<f32>,pos:usize,gain:f32}
impl Echo{pub fn new(delay:usize,gain:f32)->io::Result<Self>{if !(1..=24000).contains(&delay)||!gain.is_finite()||gain.abs()>0.8{return Err(invalid("echo delay 1..24000 samples, gain ±0.8"))}Ok(Self{ring:vec![0.;delay],pos:0,gain})}pub fn sample(&mut self,x:f32)->f32{let y=x-self.gain*self.ring[self.pos];self.ring[self.pos]=y;self.pos=(self.pos+1)%self.ring.len();y}}
/// Noise power profile from 0.25–10 seconds of explicitly selected noise-only PCM.
pub fn restore(mut input:impl Read,mut noise:impl Read,mut output:impl Write,reduction_db:f32,mut echo:Option<Echo>)->io::Result<u64>{
 if !(0.0..=24.).contains(&reduction_db){return Err(invalid("reduction 0..24 dB"))}let fft=Fft::new(N);let w:Vec<_>=(0..N).map(|i|(0.5-0.5*(std::f32::consts::TAU*(i as f32+0.5)/N as f32).cos()).sqrt()).collect();let mut x=vec![0.;N];let mut a=vec![(0.,0.);N];let mut power=vec![0.;N];let mut blocks=0;let mut count=0;
 loop{let n=read_hop(&mut noise,&mut x)?;count+=n;if count>480000{return Err(invalid("noise calibration exceeds 10 seconds"))}if n<N{break}spectrum(&fft,&x,&w,&mut a);for (p,(r,i)) in power.iter_mut().zip(&a){*p+=r*r+i*i;}blocks+=1;}
 if count<12000||blocks==0{return Err(invalid("provide at least 0.25 seconds noise-only PCM"))}for p in &mut power{*p/=blocks as f32;}
 x.fill(0.);let mut tail=vec![0.;H];let mut previous=0usize;let mut total=0u64;let floor=10f32.powf(-reduction_db/20.);let mut gain=vec![1.;N];
 loop{let n=read_hop(&mut input,&mut x[H..])?;if let Some(e)=&mut echo{for v in &mut x[H..n+H]{*v=e.sample(*v);}}spectrum(&fft,&x,&w,&mut a);for k in 0..N{let (r,i)=a[k];let p=r*r+i*i;let target=(1.-power[k]/p.max(1e-12)).max(floor*floor).sqrt();gain[k]=0.25*gain[k]+0.75*target;a[k]=(r*gain[k],-i*gain[k]);}fft.forward(&mut a);
 for i in 0..H{let y=tail[i]+a[i].0*w[i]/N as f32;tail[i]=a[H+i].0*w[H+i]/N as f32;if i<previous{if !y.is_finite(){return Err(invalid("invalid output"))}output.write_all(&y.to_le_bytes())?;total+=1;}}
 if n==0{break}x.copy_within(H..N,0);previous=n;}
 output.flush()?;Ok(total)
}
#[cfg(test)]mod tests{use super::*;fn bytes(v:&[f32])->Vec<u8>{v.iter().flat_map(|x|x.to_le_bytes()).collect()}#[test]fn unity_and_length(){let x:Vec<_>=(0..12345).map(|i|(i as f32*0.07).sin()*0.3).collect();let z=bytes(&vec![0.;12000]);let mut out=vec![];assert_eq!(restore(&bytes(&x)[..],&z[..],&mut out,0.,None).unwrap(),12345);for (b,v) in out.chunks_exact(4).zip(x){assert!((f32::from_le_bytes(b.try_into().unwrap())-v).abs()<2e-5);}}#[test]fn known_echo(){let mut e=Echo::new(4,0.5).unwrap();let x=[1.,0.,0.,0.,0.5,0.,0.,0.,0.];let y:Vec<_>=x.into_iter().map(|v|e.sample(v)).collect();assert_eq!(y,[1.,0.,0.,0.,0.,0.,0.,0.,0.]);}#[test]fn invalid_noise(){assert!(restore(&[][..],&[][..],Vec::new(),12.,None).is_err());}}
