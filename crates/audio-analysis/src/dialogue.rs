//! Stereo-linked calibrated speech enhancement. Streaming WOLA, no model, no semantic identity.
//! Explicit noise-only reference; a known echo inverse is not blind dereverberation.
#![forbid(unsafe_code)]
use crate::{fft::Fft,dsp::Echo};
use std::io::{self,Read,Write};
const N:usize=1024;
const H:usize=N/2;
const K:usize=N/2+1;
type Stereo=[f32;2];
#[derive(Clone,Copy,Debug,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings{pub reduction_db:f32,pub echo:Option<Reflection>}
#[derive(Clone,Copy,Debug,serde::Serialize,serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reflection{pub delay_samples:usize,pub gain:f32}
#[derive(Debug,Default,serde::Serialize)]
pub struct Report{pub samples_per_channel:u64,pub calibration_samples:u64,pub spectral_windows:u64,pub input_energy:f64,pub enhanced_energy:f64,pub residual_energy:f64,pub input_peak:f32,pub enhanced_peak:f32,pub residual_peak:f32,pub max_reconstruction_error:f64,pub clipped_input_samples:u64,pub over_unity_output_samples:u64}
fn bad(s:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidData,s)}
fn read_hop(r:&mut impl Read,out:&mut [Stereo])->io::Result<usize>{
 out.fill([0.;2]);let mut bytes=[0u8;H*8];let mut n=0;
 while n<out.len()*8{let k=r.read(&mut bytes[n..out.len()*8])?;if k==0{break}n+=k;}
 if n%8!=0{return Err(bad("partial stereo PCM sample"))}
 for (dst,b) in out.iter_mut().zip(bytes[..n].chunks_exact(8)){
  for ch in 0..2{let v=f32::from_le_bytes(b[ch*4..ch*4+4].try_into().unwrap());if !v.is_finite()||v.abs()>16.{return Err(bad("nonfinite or out-of-range PCM"))}dst[ch]=v;}
 }Ok(n/8)
}
fn spectra(fft:&Fft,x:&[Stereo],w:&[f32],z:&mut [Vec<(f32,f32)>;2]){
 for ch in 0..2{for j in 0..N{z[ch][j]=(x[j][ch]*w[j],0.);}fft.forward(&mut z[ch]);}
}
fn power(z:&[Vec<(f32,f32)>;2],k:usize)->f32{let(a,b)=z[0][k];let(c,d)=z[1][k];(a*a+b*b+c*c+d*d)*0.5}
fn echoes(s:Settings)->io::Result<Option<[Echo;2]>>{s.echo.map(|e|Ok([Echo::new(e.delay_samples,e.gain)?,Echo::new(e.delay_samples,e.gain)?])).transpose()}
fn apply_echo(x:&mut [Stereo],e:&mut Option<[Echo;2]>)->io::Result<()>{if let Some(e)=e{for v in x{for ch in 0..2{v[ch]=e[ch].sample(v[ch]);if !v[ch].is_finite()||v[ch].abs()>80.{return Err(bad("echo inverse overflow"))}}}}Ok(())}
fn valid(x:&[Stereo])->bool{x.iter().flatten().all(|v|v.is_finite()&&v.abs()<=16.)}
/// Push-based spectral restoration for block pipelines. Calibration takes
/// the bounded noise-only profile in memory (0.25–10 s); programme then
/// streams in blocks of any size with O(window) state. Arithmetic and
/// hop order are identical to `restore`, so output is bit-exact for any
/// block partitioning. Output lags input by one hop (512 frames);
/// `finish` flushes the tail so total output equals total input.
pub struct RestoreStream {
    settings: Settings,
    echo: Option<[Echo; 2]>,
    fft: Fft,
    w: Vec<f32>,
    x: Vec<Stereo>,
    z: [Vec<(f32, f32)>; 2],
    psd: Vec<f32>,
    floor: f32,
    prior: Vec<f32>,
    gain: Vec<f32>,
    target: Vec<f32>,
    tail: Vec<Stereo>,
    prev: Vec<Stereo>,
    orig: Vec<Stereo>,
    buffered: usize,
    previous: usize,
    pub report: Report,
}
impl RestoreStream {
    pub fn new(noise: &[Stereo], settings: Settings) -> io::Result<Self> {
        if !settings.reduction_db.is_finite() || !(0. ..=24.).contains(&settings.reduction_db) {
            return Err(bad("reduction must be 0..24 dB"));
        }
        if noise.len() > 480000 {
            return Err(bad("noise calibration exceeds 10 seconds"));
        }
        if !valid(noise) {
            return Err(bad("nonfinite or out-of-range PCM"));
        }
        let mut noise_echo = echoes(settings)?;
        let fft = Fft::new(N);
        let w: Vec<_> = (0..N)
            .map(|i| (0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / N as f32).cos()).sqrt())
            .collect();
        let mut x = vec![[0.; 2]; N];
        let mut z: [Vec<(f32, f32)>; 2] = std::array::from_fn(|_| vec![(0., 0.); N]);
        let mut psd = vec![0f64; K];
        let mut blocks = 0u64;
        // Calibration uses overlapping complete frames and the same known
        // inverse as input; the first hop only primes the window.
        let mut first = true;
        let mut at = 0;
        loop {
            let n = (noise.len() - at).min(H);
            x[H..].fill([0.; 2]);
            x[H..H + n].copy_from_slice(&noise[at..at + n]);
            at += n;
            apply_echo(&mut x[H..H + n], &mut noise_echo)?;
            if n < H {
                break;
            }
            if !first {
                spectra(&fft, &x, &w, &mut z);
                for k in 0..K {
                    psd[k] += f64::from(power(&z, k));
                }
                blocks += 1;
            }
            first = false;
            x.copy_within(H..N, 0);
        }
        if noise.len() < 12000 || blocks == 0 {
            return Err(bad("noise-only calibration must be 0.25..10 seconds"));
        }
        let psd: Vec<f32> = psd.iter().map(|p| (p / blocks as f64) as f32).collect();
        x.fill([0.; 2]);
        Ok(Self {
            settings,
            echo: echoes(settings)?,
            fft,
            w,
            x,
            z,
            psd,
            floor: 10f32.powf(-settings.reduction_db / 20.),
            prior: vec![0f32; K],
            gain: vec![1f32; K],
            target: vec![1f32; K],
            tail: vec![[0.; 2]; H],
            prev: vec![[0.; 2]; H],
            orig: vec![[0.; 2]; H],
            buffered: 0,
            previous: 0,
            report: Report { calibration_samples: noise.len() as u64, ..Default::default() },
        })
    }
    fn hop(&mut self, n: usize, enhanced: &mut Vec<Stereo>, removed: &mut Vec<Stereo>) -> io::Result<()> {
        self.x[H..].copy_from_slice(&self.orig);
        apply_echo(&mut self.x[H..H + n], &mut self.echo)?;
        spectra(&self.fft, &self.x, &self.w, &mut self.z);
        for k in 0..K {
            let p = power(&self.z, k);
            let noise = self.psd[k];
            // Decision-directed Wiener estimate, with rapid onset recovery
            // and a conservative floor.
            let g = if noise <= 1e-16 || self.settings.reduction_db == 0. {
                1.
            } else {
                let gamma = p / noise.max(1e-16);
                let xi = (0.75 * self.prior[k] + 0.25 * (gamma - 1.).max(0.)).min(1e8);
                let fast = (gamma - 1.).max(0.) * 0.25;
                let xi = xi.max(fast);
                (xi / (1. + xi)).sqrt().clamp(self.floor, 1.)
            };
            self.target[k] = g;
        }
        for k in 0..K {
            let left = self.target[k.saturating_sub(1)];
            let right = self.target[(k + 1).min(K - 1)];
            let g = (0.15 * left + 0.7 * self.target[k] + 0.15 * right).max(self.floor);
            let a = if g > self.gain[k] { 0.9 } else { 0.65 };
            self.gain[k] = self.gain[k] * (1. - a) + g * a;
            self.prior[k] = if self.psd[k] > 1e-16 {
                (self.gain[k] * self.gain[k] * power(&self.z, k) / self.psd[k]).min(1e8)
            } else {
                0.
            };
        }
        for ch in 0..2 {
            for k in 0..N {
                let g = self.gain[k.min(N - k)];
                self.z[ch][k].0 *= g;
                self.z[ch][k].1 *= -g;
            }
            self.fft.forward(&mut self.z[ch]);
        }
        for i in 0..H {
            let mut y = [0.; 2];
            for ch in 0..2 {
                y[ch] = self.tail[i][ch] + self.z[ch][i].0 * self.w[i] / N as f32;
                self.tail[i][ch] = self.z[ch][H + i].0 * self.w[H + i] / N as f32;
            }
            if i < self.previous {
                let mut removed_frame = [0.; 2];
                for ch in 0..2 {
                    let v = self.prev[i][ch];
                    let a = y[ch];
                    let b = (f64::from(v) - f64::from(a)) as f32;
                    if !a.is_finite() || !b.is_finite() {
                        return Err(bad("nonfinite restoration output"));
                    }
                    self.report.input_energy += f64::from(v).powi(2);
                    self.report.enhanced_energy += f64::from(a).powi(2);
                    self.report.residual_energy += f64::from(b).powi(2);
                    self.report.input_peak = self.report.input_peak.max(v.abs());
                    self.report.enhanced_peak = self.report.enhanced_peak.max(a.abs());
                    self.report.residual_peak = self.report.residual_peak.max(b.abs());
                    self.report.clipped_input_samples += u64::from(v.abs() >= 1.);
                    self.report.over_unity_output_samples += u64::from(a.abs() > 1.);
                    self.report.max_reconstruction_error = self
                        .report
                        .max_reconstruction_error
                        .max((f64::from(a) + f64::from(b) - f64::from(v)).abs());
                    removed_frame[ch] = b;
                }
                enhanced.push(y);
                removed.push(removed_frame);
                self.report.samples_per_channel += 1;
            }
        }
        self.report.spectral_windows += 1;
        if n > 0 {
            self.x.copy_within(H..N, 0);
            self.prev.copy_from_slice(&self.orig);
            self.previous = n;
        }
        Ok(())
    }
    pub fn push(
        &mut self,
        input: &[Stereo],
        enhanced: &mut Vec<Stereo>,
        removed: &mut Vec<Stereo>,
    ) -> io::Result<()> {
        if !valid(input) {
            return Err(bad("nonfinite or out-of-range PCM"));
        }
        let mut at = 0;
        while at < input.len() {
            let take = (H - self.buffered).min(input.len() - at);
            self.orig[self.buffered..self.buffered + take]
                .copy_from_slice(&input[at..at + take]);
            self.buffered += take;
            at += take;
            if self.buffered == H {
                self.hop(H, enhanced, removed)?;
                self.orig.fill([0.; 2]);
                self.buffered = 0;
            }
        }
        Ok(())
    }
    pub fn finish(mut self, enhanced: &mut Vec<Stereo>, removed: &mut Vec<Stereo>) -> io::Result<Report> {
        if self.buffered > 0 {
            let n = self.buffered;
            self.hop(n, enhanced, removed)?;
            self.orig.fill([0.; 2]);
            self.buffered = 0;
        }
        self.hop(0, enhanced, removed)?;
        Ok(self.report)
    }
    pub fn state_bytes(&self) -> usize {
        self.w.capacity() * 4
            + self.x.capacity() * 8
            + self.z.iter().map(|v| v.capacity() * 8).sum::<usize>()
            + (self.psd.capacity() + self.prior.capacity() + self.gain.capacity()
                + self.target.capacity())
                * 4
            + (self.tail.capacity() + self.prev.capacity() + self.orig.capacity()) * 8
            + std::mem::size_of::<Self>()
    }
}
pub fn restore(mut input:impl Read,mut noise:impl Read,mut enhanced:impl Write,mut removed:impl Write,settings:Settings,cancel:&dyn Fn()->bool)->io::Result<Report>{
 // The noise profile is bounded (<=10 s); read it hop by hop so an
 // oversized or partial profile fails exactly as before, then stream the
 // programme through the same push core used by block pipelines.
 let mut profile:Vec<Stereo>=Vec::new();
 loop{
  if cancel(){return Err(bad("cancelled"))}
  let mut hop=vec![[0.;2];H];
  let n=read_hop(&mut noise,&mut hop)?;
  if profile.len()+n>480000{return Err(bad("noise calibration exceeds 10 seconds"))}
  profile.extend_from_slice(&hop[..n]);
  if n<H{break}
 }
 let mut stream=RestoreStream::new(&profile,settings)?;
 let (mut out,mut res)=(Vec::new(),Vec::new());
 loop{
  if cancel(){return Err(bad("cancelled"))}
  let mut hop=vec![[0.;2];H];
  let n=read_hop(&mut input,&mut hop)?;
  if n==0{break}
  stream.push(&hop[..n],&mut out,&mut res)?;
  for f in out.drain(..){for v in f{enhanced.write_all(&v.to_le_bytes())?;}}
  for f in res.drain(..){for v in f{removed.write_all(&v.to_le_bytes())?;}}
 }
 let report=stream.finish(&mut out,&mut res)?;
 for f in out.drain(..){for v in f{enhanced.write_all(&v.to_le_bytes())?;}}
 for f in res.drain(..){for v in f{removed.write_all(&v.to_le_bytes())?;}}
 enhanced.flush()?;removed.flush()?;Ok(report)
}
#[cfg(test)]mod tests{
 use super::*;fn bytes(v:&[Stereo])->Vec<u8>{v.iter().flatten().flat_map(|x|x.to_le_bytes()).collect()}
 fn values(v:&[u8])->Vec<f32>{v.chunks_exact(4).map(|b|f32::from_le_bytes(b.try_into().unwrap())).collect()}
 fn run(x:&[Stereo],noise:&[Stereo],s:Settings)->(Vec<f32>,Vec<f32>,Report){let(mut a,mut b)=(vec![],vec![]);let r=restore(&bytes(x)[..],&bytes(noise)[..],&mut a,&mut b,s,&||false).unwrap();(values(&a),values(&b),r)}
 #[test]fn unity_length_stereo_and_residual(){let x:Vec<_>=(0..12345).map(|i|{let v=(i as f32*0.07).sin()*0.3;[v,-v]}).collect();let(a,b,r)=run(&x,&vec![[0.;2];12000],Settings{reduction_db:0.,echo:None});assert_eq!(r.samples_per_channel,12345);for (i,&v) in x.iter().flatten().enumerate(){assert!((a[i]-v).abs()<2e-6);assert!((a[i]+b[i]-v).abs()<2e-6);}assert!(r.max_reconstruction_error<1e-6);}
 #[test]fn known_reflection_inverse(){let mut x=vec![[0.;2];2501];x[0]=[0.5,-0.3];x[400]=[0.25,-0.15];let(a,_,r)=run(&x,&vec![[0.;2];12000],Settings{reduction_db:0.,echo:Some(Reflection{delay_samples:400,gain:0.5})});assert!((a[0]-0.5).abs()<2e-6);assert!(a[2..].iter().all(|v|v.abs()<2e-6));assert_eq!(r.samples_per_channel,2501);}
 #[test]fn push_stream_bit_exact_any_partition(){
  let mut seed=12345u32;let mut rnd=move||{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);seed as f32/u32::MAX as f32*2.-1.};
  let noise:Vec<Stereo>=(0..48000).map(|_|{let v=rnd()*0.03;[v,v*0.8]}).collect();
  let x:Vec<Stereo>=(0..100003).map(|i|{let v=(i as f32*0.11).sin()*0.25+rnd()*0.03;[v,-v*0.7]}).collect();
  let s=Settings{reduction_db:12.,echo:Some(Reflection{delay_samples:300,gain:0.4})};
  let(a,b,r)=run(&x,&noise,s);
  for chunk in [1usize,7,512,4093,48000]{
   let mut stream=RestoreStream::new(&noise,s).unwrap();
   let(mut out,mut res)=(Vec::new(),Vec::new());
   for block in x.chunks(chunk){stream.push(block,&mut out,&mut res).unwrap();}
   let report=stream.finish(&mut out,&mut res).unwrap();
   assert_eq!(out.len(),x.len());assert_eq!(res.len(),x.len());
   assert_eq!(out.iter().flatten().copied().collect::<Vec<_>>(),a,"chunk {chunk}");
   assert_eq!(res.iter().flatten().copied().collect::<Vec<_>>(),b,"chunk {chunk}");
   assert_eq!(report.samples_per_channel,r.samples_per_channel);
   assert_eq!(report.spectral_windows,r.spectral_windows);
   assert_eq!(report.enhanced_energy,r.enhanced_energy);
  }
  // Empty programme and oversized profile.
  let stream=RestoreStream::new(&noise,s).unwrap();
  let(mut out,mut res)=(Vec::new(),Vec::new());
  let report=stream.finish(&mut out,&mut res).unwrap();
  assert!(out.is_empty()&&report.samples_per_channel==0);
  assert!(RestoreStream::new(&vec![[0.;2];480001],s).is_err());
 }
 #[test]fn invalid_and_cancel(){let z=bytes(&vec![[0.;2];12000]);let s=Settings{reduction_db:12.,echo:None};assert!(restore(&[1u8][..],&z[..],Vec::new(),Vec::new(),s,&||false).is_err());assert!(restore(&[][..],&z[..],Vec::new(),Vec::new(),s,&||true).is_err());}
}

// Known, aligned interference reference, not blind music separation. Fit two
// independent calibration halves; refuse poor correlation or gain disagreement.
#[derive(Debug,Clone,Copy)]pub struct ReferenceFit{pub gains:[f64;2],pub min_correlation:f64}
pub fn fit_reference(mix:&[Stereo],reference:&[Stereo])->Result<ReferenceFit,String>{
 if mix.len()!=reference.len()||!(24000..=480000).contains(&mix.len())||!valid(mix)||!valid(reference){return Err("invalid reference calibration extent".into())}
 let mut gains=[0.;2];let mut corr=1f64;
 for ch in 0..2{let mut estimates=[0.;2];for h in 0..2{let a=h*mix.len()/2;let b=(h+1)*mix.len()/2;let(mut xx,mut yy,mut xy)=(0.,0.,0.);for i in a..b{let x=f64::from(reference[i][ch]);let y=f64::from(mix[i][ch]);xx+=x*x;yy+=y*y;xy+=x*y;}if xx<1e-6||yy<1e-6{return Err("reference calibration silent".into())}let c=xy/(xx*yy).sqrt();let g=xy/xx;if c<0.98||!(0.05..=2.).contains(&g){return Err("reference calibration not reliably aligned or isolated".into())}corr=corr.min(c);estimates[h]=g;}if (estimates[0]-estimates[1]).abs()>0.05*estimates[0].max(estimates[1]){return Err("reference gain unstable".into())}gains[ch]=(estimates[0]+estimates[1])*0.5;}
 Ok(ReferenceFit{gains,min_correlation:corr})
}
pub fn remove_reference(x:Stereo,reference:Stereo,fit:ReferenceFit)->Result<Stereo,String>{
 if !valid(&[x,reference])||fit.gains.iter().any(|v|!(0.05..=2.).contains(v)){return Err("invalid reference sample or gain".into())}
 let y=std::array::from_fn(|ch|(f64::from(x[ch])-fit.gains[ch]*f64::from(reference[ch]))as f32);if !valid(&[y]){return Err("reference output exceeds budget".into())}Ok(y)
}

#[cfg(test)]mod reference_tests{use super::*;
 #[test]fn stable_reference_and_rejection(){let a:Vec<_>=(0..48000).map(|i|{let x=(i as f32*0.037).sin()*0.2;[x,-x]}).collect();let b:Vec<_>=a.iter().map(|x|[x[0]*0.7,x[1]*0.85]).collect();let f=fit_reference(&b,&a).unwrap();assert!((f.gains[0]-0.7).abs()<1e-6);assert!(remove_reference(b[123],a[123],f).unwrap()[0].abs()<1e-6);let mut bad=b.clone();bad[24000..].iter_mut().for_each(|x|{x[0]*=0.5;x[1]*=0.5;});assert!(fit_reference(&bad,&a).is_err());}}
