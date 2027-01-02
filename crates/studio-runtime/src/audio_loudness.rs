//! Stereo 48 kHz excerpt loudness, based on ITU-R BS.1770-5 Annex 1.
//! Coefficients are published mathematical constants, not upstream code.
//! Zero initial filter state at excerpt boundary. True peak uses the Annex 2
//! four-phase interpolator; loudness range follows EBU Tech 3342. No compliance claim.
#![forbid(unsafe_code)]
use super::*;
const HOP:usize=4800;const MAX:usize=30*48000;
const SHELF:[f64;5]=[1.53512485958697,-2.69169618940638,1.19839281085285,-1.69065929318241,0.73248077421585];
const RLB:[f64;5]=[1.,-2.,1.,-1.99004745483398,0.99007225036621];
#[derive(Clone,Copy,Default)]struct Filter{z:[f64;2]}
impl Filter{fn step(&mut self,x:f64,c:[f64;5])->f64{let y=c[0]*x+self.z[0];self.z=[c[1]*x-c[3]*y+self.z[1],c[2]*x-c[4]*y];y}}
fn lu(e:f64)->f64{-0.691+10.*e.max(1e-30).log10()}
fn mean(x:&[f64])->Option<f64>{if x.is_empty(){None}else{Some(x.iter().sum::<f64>()/x.len()as f64)}}
fn gate(blocks:&[f64])->(Option<f64>,usize,usize,Option<f64>){
 let abs:Vec<_>=blocks.iter().copied().filter(|v|lu(*v)>-70.).collect();
 let Some(avg)=mean(&abs)else{return(None,0,0,None)};
 let relative=lu(avg)-10.;let selected:Vec<_>=abs.iter().copied().filter(|v|lu(*v)>relative).collect();
 (mean(&selected).map(lu),abs.len(),selected.len(),Some(relative))
}
/// EBU Tech 3342 loudness range from 100 ms hop energies: 3 s short-term
/// loudness, absolute gate at -70 LUFS, relative gate 20 LU below the
/// absolute-gated mean, then the 95th minus 10th percentile (linear
/// interpolation between closest ranks).
fn loudness_range(hops:&[f64])->Option<f64>{
 let mut values:Vec<f64>=hops.windows(30).map(|w|w.iter().sum::<f64>()/30.).filter(|e|lu(*e)>-70.).collect();
 if values.len()<2{return None}
 let threshold=lu(mean(&values)?)-20.;
 values.retain(|e|lu(*e)>threshold);
 if values.len()<2{return None}
 let mut loud:Vec<f64>=values.iter().map(|e|lu(*e)).collect();
 loud.sort_by(f64::total_cmp);
 let percentile=|q:f64|{let k=q*(loud.len()-1)as f64;let i=k.floor()as usize;let j=k.ceil()as usize;loud[i]+(loud[j]-loud[i])*(k-i as f64)};
 Some(percentile(0.95)-percentile(0.10))
}
/// Deterministic linear normalization plan: the single rule lives in
/// `douno_core::normalization` so delivery presets apply exactly the same
/// gain decision as this meter. Kept under the historical name here.
pub type Normalization = douno_core::normalization::NormalizationPlan;
pub fn normalization_gain(integrated_lufs:f64,true_peak_dbtp:f64,target_lufs:f64,ceiling_dbtp:f64)->Option<Normalization>{
 douno_core::normalization::normalization_gain(integrated_lufs,true_peak_dbtp,target_lufs,ceiling_dbtp)
}
#[derive(Clone,Debug,PartialEq,Serialize)]
pub struct Meter{pub integrated_lufs:Option<f64>,pub momentary_max_lufs:Option<f64>,pub short_term_max_lufs:Option<f64>,pub absolute_gate_blocks:usize,pub relative_gate_blocks:usize,pub complete_blocks:usize,pub relative_gate_lufs:Option<f64>,pub stereo_correlation:Option<f64>,pub mono_fold_loss_db:Option<f64>,pub left_dc:f64,pub right_dc:f64,pub left_rms_dbfs:Option<f64>,pub right_rms_dbfs:Option<f64>,pub sample_peak_dbfs:Option<f64>,pub true_peak_dbtp:Option<f64>,pub loudness_range_lu:Option<f64>}
fn power_db(e:f64)->Option<f64>{(e>1e-20).then(||10.*e.log10())}
pub fn measure(x:&[[f32;2]],r:&Runner)->Result<Meter>{measure_scaled(x,1.,r)}
pub(crate) fn measure_scaled(x:&[[f32;2]],gain:f64,r:&Runner)->Result<Meter>{
 if x.is_empty()||x.len()>MAX||!gain.is_finite()||!(0.0..=1.).contains(&gain){return Err(err("Invalid excerpt meter range/gain"))}
 let mut filters=[[Filter::default();2];2];let mut hops=Vec::with_capacity(x.len()/HOP);let mut segment=0.;let mut peak=InterPeak::new();let mut sample_peak=0f64;let(mut l,mut rr,mut cross,mut dc_l,mut dc_r)=(0.,0.,0.,0.,0.);
 for (i,p) in x.iter().enumerate(){
  if i%HOP==0{r.check()?}
  let a=p[0]as f64*gain;let b=p[1]as f64*gain;
  if p.iter().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid meter sample"))}
  l+=a*a;rr+=b*b;cross+=a*b;dc_l+=a;dc_r+=b;peak.step([a,b]);sample_peak=sample_peak.max(a.abs()).max(b.abs());
  for (ch,v) in [a,b].into_iter().enumerate(){let y=filters[ch][0].step(v,SHELF);let y=filters[ch][1].step(y,RLB);segment+=y*y;}
  if (i+1)%HOP==0{hops.push(segment/HOP as f64);segment=0.;}
 }
 for _ in 0..12{peak.step([0.;2]);}
 let blocks:Vec<_>=hops.windows(4).map(|w|w.iter().sum::<f64>()/4.).collect();
 let short=hops.windows(30).map(|w|w.iter().sum::<f64>()/30.).max_by(f64::total_cmp).filter(|e|*e>1e-20).map(lu);
 let (integrated,abs,rel,threshold)=gate(&blocks);
 let n=x.len()as f64;
 Ok(Meter{integrated_lufs:integrated,momentary_max_lufs:blocks.iter().copied().max_by(f64::total_cmp).filter(|e|*e>1e-20).map(lu),short_term_max_lufs:short,absolute_gate_blocks:abs,relative_gate_blocks:rel,complete_blocks:blocks.len(),relative_gate_lufs:threshold,stereo_correlation:if l*rr>1e-20{Some((cross/(l*rr).sqrt()).clamp(-1.,1.))}else{None},mono_fold_loss_db:if l+rr>1e-20{Some(10.*((l+rr+2.*cross)/(2.*(l+rr))).clamp(1e-15,1.).log10())}else{None},left_dc:dc_l/n,right_dc:dc_r/n,left_rms_dbfs:power_db(l/n),right_rms_dbfs:power_db(rr/n),sample_peak_dbfs:(sample_peak>0.).then(||20.*sample_peak.log10()),true_peak_dbtp:(peak.peak>0.).then(||20.*peak.peak.log10()),loudness_range_lu:loudness_range(&hops)})
}
/// Streaming BS.1770 meter for material beyond the 30 s excerpt bound.
/// State is O(1) in duration: K-weighting filters, a 30-hop ring, the
/// true-peak interpolator, running sums, and two fixed loudness
/// histograms (0.01 LU bins from -70 to +30 LUFS) that stand in for the
/// block list the excerpt meter keeps. Every field is bit-identical to
/// `measure` for the same frames except the two-stage relative gate and
/// loudness range, which read the histograms: the bin straddling the
/// gate threshold contributes proportionally, bounding integrated
/// loudness error below 0.02 LU and LRA error below 0.05 LU (both
/// asserted against `measure` in tests). `relative_gate_blocks` is the
/// rounded histogram estimate; all other counts are exact.
pub struct StreamingMeter {
    filters: [[Filter; 2]; 2],
    segment: f64,
    frames: u64,
    hops: std::collections::VecDeque<f64>,
    peak: InterPeak,
    sample_peak: f64,
    l: f64,
    rr: f64,
    cross: f64,
    dc_l: f64,
    dc_r: f64,
    block_hist: Vec<(u64, f64)>,
    short_hist: Vec<(u64, f64)>,
    complete_blocks: usize,
    momentary_max: f64,
    short_max: f64,
}
const HIST_BINS: usize = 10000; // -70..+30 LUFS in 0.01 LU bins
fn hist_add(hist: &mut [(u64, f64)], energy: f64) {
    let loudness = lu(energy);
    if loudness > -70. {
        let at = (((loudness + 70.) * 100.).floor() as usize).min(HIST_BINS - 1);
        hist[at].0 += 1;
        hist[at].1 += energy;
    }
}
impl Default for StreamingMeter {
    fn default() -> Self {
        Self::new()
    }
}
impl StreamingMeter {
    pub fn new() -> Self {
        Self {
            filters: [[Filter::default(); 2]; 2],
            segment: 0.,
            frames: 0,
            hops: std::collections::VecDeque::with_capacity(30),
            peak: InterPeak::new(),
            sample_peak: 0.,
            l: 0.,
            rr: 0.,
            cross: 0.,
            dc_l: 0.,
            dc_r: 0.,
            block_hist: vec![(0, 0.); HIST_BINS],
            short_hist: vec![(0, 0.); HIST_BINS],
            complete_blocks: 0,
            momentary_max: 0.,
            short_max: 0.,
        }
    }
    pub fn feed(&mut self, x: &[[f32; 2]]) -> Result<()> {
        if x.iter().flatten().any(|v| !v.is_finite() || v.abs() > 16.) {
            return Err(err("Invalid meter sample"));
        }
        for p in x {
            let a = p[0] as f64;
            let b = p[1] as f64;
            self.l += a * a;
            self.rr += b * b;
            self.cross += a * b;
            self.dc_l += a;
            self.dc_r += b;
            self.peak.step([a, b]);
            self.sample_peak = self.sample_peak.max(a.abs()).max(b.abs());
            for (ch, v) in [a, b].into_iter().enumerate() {
                let y = self.filters[ch][0].step(v, SHELF);
                let y = self.filters[ch][1].step(y, RLB);
                self.segment += y * y;
            }
            self.frames += 1;
            if self.frames % HOP as u64 == 0 {
                if self.hops.len() == 30 {
                    self.hops.pop_front();
                }
                self.hops.push_back(self.segment / HOP as f64);
                self.segment = 0.;
                let n = self.hops.len();
                if n >= 4 {
                    let block = self.hops.iter().skip(n - 4).sum::<f64>() / 4.;
                    self.complete_blocks += 1;
                    self.momentary_max = self.momentary_max.max(block);
                    hist_add(&mut self.block_hist, block);
                }
                if n == 30 {
                    let short = self.hops.iter().sum::<f64>() / 30.;
                    self.short_max = self.short_max.max(short);
                    hist_add(&mut self.short_hist, short);
                }
            }
        }
        Ok(())
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    pub fn state_bytes(&self) -> usize {
        (self.block_hist.capacity() + self.short_hist.capacity()) * 16
            + self.hops.capacity() * 8
            + std::mem::size_of::<Self>()
    }
    pub fn finish(mut self) -> Meter {
        for _ in 0..12 {
            self.peak.step([0.; 2]);
        }
        let gated = |hist: &[(u64, f64)], threshold: f64| {
            let (mut count, mut energy) = (0f64, 0f64);
            for (k, (c, e)) in hist.iter().enumerate() {
                if *c == 0 {
                    continue;
                }
                let hi = -70. + 0.01 * (k + 1) as f64;
                let fraction = ((hi - threshold) / 0.01).clamp(0., 1.);
                count += *c as f64 * fraction;
                energy += e * fraction;
            }
            (count, energy)
        };
        let abs_blocks: u64 = self.block_hist.iter().map(|(c, _)| *c).sum();
        let abs_energy: f64 = self.block_hist.iter().map(|(_, e)| *e).sum();
        let (integrated, relative_blocks, relative_gate) = if abs_blocks == 0 {
            (None, 0, None)
        } else {
            let relative = lu(abs_energy / abs_blocks as f64) - 10.;
            let (count, energy) = gated(&self.block_hist, relative);
            (
                (count > 0.).then(|| lu(energy / count)),
                count.round() as usize,
                Some(relative),
            )
        };
        let loudness_range = {
            let count: u64 = self.short_hist.iter().map(|(c, _)| *c).sum();
            let energy: f64 = self.short_hist.iter().map(|(_, e)| *e).sum();
            if count < 2 {
                None
            } else {
                let threshold = lu(energy / count as f64) - 20.;
                let retained: Vec<(f64, f64)> = self
                    .short_hist
                    .iter()
                    .enumerate()
                    .filter(|(_, (c, _))| *c > 0)
                    .map(|(k, (c, _))| {
                        let lo = -70. + 0.01 * k as f64;
                        let fraction = ((lo + 0.01 - threshold) / 0.01).clamp(0., 1.);
                        (lo, *c as f64 * fraction)
                    })
                    .filter(|(_, c)| *c > 0.)
                    .collect();
                let total: f64 = retained.iter().map(|(_, c)| *c).sum();
                if total < 2. {
                    None
                } else {
                    let percentile = |q: f64| {
                        let rank = q * (total - 1.);
                        let mut acc = 0f64;
                        for (lo, c) in &retained {
                            if rank < acc + c {
                                return lo + 0.01 * ((rank - acc) / c).clamp(0., 1.);
                            }
                            acc += c;
                        }
                        retained.last().map_or(0., |(lo, _)| lo + 0.01)
                    };
                    Some(percentile(0.95) - percentile(0.10))
                }
            }
        };
        let n = self.frames.max(1) as f64;
        Meter {
            integrated_lufs: integrated,
            momentary_max_lufs: (self.momentary_max > 1e-20).then(|| lu(self.momentary_max)),
            short_term_max_lufs: (self.short_max > 1e-20).then(|| lu(self.short_max)),
            absolute_gate_blocks: abs_blocks as usize,
            relative_gate_blocks: relative_blocks,
            complete_blocks: self.complete_blocks,
            relative_gate_lufs: relative_gate,
            stereo_correlation: if self.l * self.rr > 1e-20 {
                Some((self.cross / (self.l * self.rr).sqrt()).clamp(-1., 1.))
            } else {
                None
            },
            mono_fold_loss_db: if self.l + self.rr > 1e-20 {
                Some(
                    10. * ((self.l + self.rr + 2. * self.cross) / (2. * (self.l + self.rr)))
                        .clamp(1e-15, 1.)
                        .log10(),
                )
            } else {
                None
            },
            left_dc: self.dc_l / n,
            right_dc: self.dc_r / n,
            left_rms_dbfs: power_db(self.l / n),
            right_rms_dbfs: power_db(self.rr / n),
            sample_peak_dbfs: (self.sample_peak > 0.).then(|| 20. * self.sample_peak.log10()),
            true_peak_dbtp: (self.peak.peak > 0.).then(|| 20. * self.peak.peak.log10()),
            loudness_range_lu: loudness_range,
        }
    }
}
#[cfg(test)]mod tests{
 use super::*;
 fn tone(hz:f64,amp:f64,seconds:usize,phase:f32)->Vec<[f32;2]>{(0..seconds*48000).map(|i|{let v=(amp*(2.*std::f64::consts::PI*hz*i as f64/48000.).sin())as f32;[v,v*phase]}).collect()}
 #[test]fn reference_tone_and_gain(){let r=Runner::default();let x=tone(997.,0.1,3,1.);let a=measure(&x,&r).unwrap();let b=measure_scaled(&x,0.5,&r).unwrap();assert!((a.integrated_lufs.unwrap()+20.).abs()<0.15,"{:?}",a);assert!((a.integrated_lufs.unwrap()-b.integrated_lufs.unwrap()-6.0206).abs()<0.001);assert_eq!(a.complete_blocks,27);assert!(a.short_term_max_lufs.is_some());}
 #[test]fn phase_and_short_silence(){let r=Runner::default();let a=measure(&tone(440.,0.1,1,-1.),&r).unwrap();assert!(a.stereo_correlation.unwrap()< -0.999);assert!(a.mono_fold_loss_db.unwrap()< -100.);assert!(a.integrated_lufs.is_some());let b=measure(&vec![[0.;2];48000],&r).unwrap();assert!(b.integrated_lufs.is_none());assert!(b.stereo_correlation.is_none());assert!(measure(&vec![[0.1;2];19199],&r).unwrap().integrated_lufs.is_none());}
 #[test]fn gates_exclude_quiet(){let r=Runner::default();let mut x=tone(997.,0.1,2,1.);x.extend(tone(997.,0.0001,2,1.));let a=measure(&x,&r).unwrap();assert!(a.relative_gate_blocks<a.complete_blocks);assert!(a.integrated_lufs.unwrap()> -22.);assert!(measure(&[[f32::NAN,0.]],&r).is_err());}
}

// Bounded offline pass after audition. Same K weighting and gating as measure().
// Uses the Annex 2 reference coefficients; full EBU corpus compliance is not yet established.
#[derive(Clone,Debug)]
pub struct ExcerptSummary{
 pub integrated_lufs:Option<f64>,pub momentary_max_lufs:Option<f64>,
 pub short_term_max_lufs:Option<f64>,pub estimated_true_peak_db:Option<f64>,pub loudness_range_lu:Option<f64>
}
// ITU-R BS.1770-5 (11/2023), Annex 2, pp.18–19: published numerical
// 48 coefficient, four-phase interpolator. Float64 needs no integer headroom shift.
const TP_COEFF:[[f64;12];4]=[
 [0.001708984375,0.010986328125,-0.0196533203125,0.033203125,-0.0594482421875,0.1373291015625,0.97216796875,-0.102294921875,0.047607421875,-0.026611328125,0.014892578125,-0.00830078125],
 [-0.0291748046875,0.029296875,-0.0517578125,0.089111328125,-0.16650390625,0.465087890625,0.77978515625,-0.2003173828125,0.1015625,-0.0582275390625,0.0330810546875,-0.0189208984375],
 [-0.0189208984375,0.0330810546875,-0.0582275390625,0.1015625,-0.2003173828125,0.77978515625,0.465087890625,-0.16650390625,0.089111328125,-0.0517578125,0.029296875,-0.0291748046875],
 [-0.00830078125,0.014892578125,-0.026611328125,0.047607421875,-0.102294921875,0.97216796875,0.1373291015625,-0.0594482421875,0.033203125,-0.0196533203125,0.010986328125,0.001708984375]
];
struct InterPeak{history:[[f64;2];12],pos:usize,peak:f64}
impl InterPeak{
 fn new()->Self{Self{history:[[0.;2];12],pos:0,peak:0.}}
 fn step(&mut self,p:[f64;2]){
  self.peak=self.peak.max(p[0].abs()).max(p[1].abs());
  self.history[self.pos]=p;self.pos=(self.pos+1)%12;
  for c in &TP_COEFF{let mut out=[0.;2];for (k,v) in c.iter().enumerate(){let f=self.history[(self.pos+k)%12];out[0]+=v*f[0];out[1]+=v*f[1];}self.peak=self.peak.max(out[0].abs()).max(out[1].abs());}
 }
}
pub(crate) fn measure_raw_excerpt(path:&Path,count:u64,r:&Runner)->Result<ExcerptSummary>{
 if count==0||count>MAX as u64||fs::metadata(path)?.len()!=count*8{return Err(err("Invalid raw excerpt"))}
 let mut f=File::open(path)?;measure_raw_stream(&mut f,count,r)
}
pub(crate) fn measure_raw_stream(f:&mut impl Read,count:u64,r:&Runner)->Result<ExcerptSummary>{
 if count==0||count>LIVE_MAX{return Err(err("Invalid raw excerpt length"))}
 let mut buf=[0u8;4096*8];let mut filters=[[Filter::default();2];2];let mut hops=Vec::with_capacity(count as usize/HOP);
 let mut peak=InterPeak::new();let(mut seg,mut n)=(0.,0usize);let mut left=count as usize;
 while left!=0{r.check()?;let take=left.min(4096);f.read_exact(&mut buf[..take*8])?;
  for b in buf[..take*8].chunks_exact(8){
   let p=[f32::from_le_bytes(b[..4].try_into()?)as f64,f32::from_le_bytes(b[4..].try_into()?)as f64];
   if p.iter().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid meter sample"))}
   peak.step(p);
   for (ch,v) in p.into_iter().enumerate(){let y=filters[ch][0].step(v,SHELF);let y=filters[ch][1].step(y,RLB);seg+=y*y;}
   n+=1;if n%HOP==0{hops.push(seg/HOP as f64);seg=0.;}
  }left-=take;
 }
 for _ in 0..12{peak.step([0.;2]);}
 let blocks:Vec<_>=hops.windows(4).map(|w|w.iter().sum::<f64>()/4.).collect();
 let max_lu=|x:Option<f64>|x.filter(|e|*e>1e-20).map(lu);
 Ok(ExcerptSummary{integrated_lufs:gate(&blocks).0,momentary_max_lufs:max_lu(blocks.iter().copied().max_by(f64::total_cmp)),short_term_max_lufs:max_lu(hops.windows(30).map(|w|w.iter().sum::<f64>()/30.).max_by(f64::total_cmp)),estimated_true_peak_db:(peak.peak>0.).then(||20.*peak.peak.log10()),loudness_range_lu:loudness_range(&hops)})
}
#[test]fn audio_meter_interpolated_peak_detects_intersample(){
 let mut p=InterPeak::new();for n in 0..2048{let x=0.9*(std::f64::consts::FRAC_PI_2*n as f64+std::f64::consts::FRAC_PI_4).sin();p.step([x,x]);}
 assert!(p.peak>0.85&&p.peak<1.1,"{}",p.peak);
}
#[test]fn audio_meter_streamed_loudness_matches_excerpt(){
 let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let path=tmp.0.join("meter.raw");
 let x:Vec<[f32;2]>=(0..48000).map(|i|{let v=(0.1*(2.*std::f64::consts::PI*997.*i as f64/48000.).sin())as f32;[v,v]}).collect();
 let mut f=File::create(&path).unwrap();for p in &x{for s in p{f.write_all(&s.to_le_bytes()).unwrap();}}drop(f);
 let a=measure(&x,&r).unwrap();let b=measure_raw_excerpt(&path,x.len()as u64,&r).unwrap();assert!((a.integrated_lufs.unwrap()-b.integrated_lufs.unwrap()).abs()<1e-10);
 assert_eq!(a.momentary_max_lufs,b.momentary_max_lufs);assert_eq!(a.short_term_max_lufs,b.short_term_max_lufs);
}

#[test]fn audio_meter_ebu_3341_synthetic_15_to_19(){
 // Analytically generated versions, not the official downloaded recordings.
 for (freq,amp,phase,target) in [(12000.,0.5,0.,-6.),(12000.,0.5,45.,-6.),(8000.,0.5,60.,-6.),(6000.,0.5,67.5,-6.),(12000.,1.41,45.,3.)]{
  let mut p=InterPeak::new();let n=48000usize;
  for i in 0..n{let fade=(i.min(n-1-i)as f64/480.).min(1.);let x=amp*fade*(2.*std::f64::consts::PI*freq*i as f64/48000.+phase*std::f64::consts::PI/180.).sin();p.step([x,x]);}
  for _ in 0..12{p.step([0.;2]);}
  let db=20.*p.peak.log10();assert!((target-0.4..=target+0.2).contains(&db),"{} Hz, {} deg: {}",freq,phase,db);
 }
}

/// Internal, authorized reference recordings only. No files are converted on disk,
/// no audio is played, and the original recordings never enter CI artifacts.
#[test]
#[ignore = "requires authorized local EBU originals v5.0, cases 15–23, FFmpeg and ffprobe"]
fn audio_meter_ebu_official_corpus(){
 use std::process::{Command,Stdio};
 assert_eq!(env::var("EDIT_EBU_AUTHORIZED").ok().as_deref(),Some("1"),"Confirm permitted internal R&D use or separate EBU permission first");
 let dir=PathBuf::from(env::var_os("EDIT_EBU_TP_DIR").expect("set EDIT_EBU_TP_DIR to authorized original WAV folder"));
 let runner=Runner::default();
 for i in 15..=23{
  let prefix=format!("seq-3341-{i}-");
  let matches:Vec<_>=fs::read_dir(&dir).unwrap().map(|e|e.unwrap().path()).filter(|p|p.file_name().and_then(|n|n.to_str()).is_some_and(|s|s.to_ascii_lowercase().starts_with(&prefix)&&s.to_ascii_lowercase().ends_with(".wav"))).collect();
  assert_eq!(matches.len(),1,"Missing or ambiguous original EBU case {i}");
  let path=&matches[0];let source_hash=hash(path).unwrap();
  let probe=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_entries","stream=codec_name,channels,sample_rate,duration_ts,time_base","-of","json"]).arg(path).output().unwrap();
  assert!(probe.status.success(),"ffprobe failed");
  let info:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();let s=&info["streams"][0];
  assert_eq!(s["sample_rate"],"48000");assert_eq!(s["channels"],2);assert_eq!(s["time_base"],"1/48000");assert!(s["codec_name"].as_str().is_some_and(|v|v.starts_with("pcm_")));
  let count=s["duration_ts"].as_u64().unwrap();assert!(count>0&&count<=MAX as u64);
  let mut child=Command::new("ffmpeg").args(["-nostdin","-v","error","-i"]).arg(path).args(["-map","0:a:0","-c:a","pcm_f32le","-f","f32le","pipe:1"]).stdout(Stdio::piped()).spawn().unwrap();
  let report=(||->Result<ExcerptSummary>{let mut stream=child.stdout.take().ok_or("Missing decoded PCM")?;let result=measure_raw_stream(&mut stream,count,&runner)?;let mut tail=[0;1];if stream.read(&mut tail)?!=0{return Err(err("Unexpected decoded PCM length"))}Ok(result)})();
  if report.is_err(){let _=child.kill();}assert!(child.wait().unwrap().success(),"EBU decoding failed");let report=report.unwrap();
  assert_eq!(hash(path).unwrap(),source_hash,"Original WAV changed during evaluation");
  let peak=report.estimated_true_peak_db.unwrap();let expected=if i<=18{-6.}else if i==19{3.}else{0.};
  println!("EBU case {i} © EBU original_sha256={source_hash} dBTP={peak:.5} expected={expected}");assert!((expected-0.4..=expected+0.2).contains(&peak),"EBU case {i}: {peak}");
 }
}

// Streaming stereo K-weighted analysis on the PCM feeder, never the device callback.
// Exact 100 ms hops, 400 ms/3 s sliding windows, full-session two-stage gate.
// Exact gated prefix, bounded by the existing two-hour sequence timebase.
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]
pub struct LiveReading{pub end_frame:u64,pub momentary:Option<f64>,pub short_term:Option<f64>,pub integrated:Option<f64>}
pub(crate) const LIVE_MAX:u64=48000*crate::timebase::MAX_SECONDS;
// AVL order-statistic energy index. Positive finite energies only; duplicate
// values coalesce. Augmented subtree count/sum makes gated queries O(log n).
type EnergyTree=Option<Box<EnergyNode>>;
struct EnergyNode{e:f64,multiplicity:u64,height:i32,count:u64,sum:f64,left:EnergyTree,right:EnergyTree}
impl EnergyNode{
 fn height(t:&EnergyTree)->i32{t.as_ref().map_or(0,|n|n.height)}
 fn aggregate(t:&EnergyTree)->(u64,f64){t.as_ref().map_or((0,0.),|n|(n.count,n.sum))}
 fn refresh(&mut self){let(a,x)=Self::aggregate(&self.left);let(b,y)=Self::aggregate(&self.right);self.count=a+b+self.multiplicity;self.sum=x+y+self.e*self.multiplicity as f64;self.height=1+Self::height(&self.left).max(Self::height(&self.right));}
 fn rotate_right(mut n:Box<Self>)->Box<Self>{let mut x=n.left.take().expect("AVL left");n.left=x.right.take();n.refresh();x.right=Some(n);x.refresh();x}
 fn rotate_left(mut n:Box<Self>)->Box<Self>{let mut x=n.right.take().expect("AVL right");n.right=x.left.take();n.refresh();x.left=Some(n);x.refresh();x}
 fn insert(t:EnergyTree,e:f64)->Box<Self>{
  let Some(mut n)=t else{return Box::new(Self{e,multiplicity:1,height:1,count:1,sum:e,left:None,right:None})};
  match e.total_cmp(&n.e){std::cmp::Ordering::Less=>n.left=Some(Self::insert(n.left.take(),e)),std::cmp::Ordering::Greater=>n.right=Some(Self::insert(n.right.take(),e)),std::cmp::Ordering::Equal=>n.multiplicity+=1}
  n.refresh();let bal=Self::height(&n.left)-Self::height(&n.right);
  if bal>1{let l=n.left.as_ref().unwrap();if Self::height(&l.left)<Self::height(&l.right){n.left=Some(Self::rotate_left(n.left.take().unwrap()));}return Self::rotate_right(n)}
  if bal< -1{let r=n.right.as_ref().unwrap();if Self::height(&r.right)<Self::height(&r.left){n.right=Some(Self::rotate_right(n.right.take().unwrap()));}return Self::rotate_left(n)}
  n
 }
 fn above(t:&EnergyTree,threshold:f64)->(u64,f64){
  let Some(n)=t else{return(0,0.)};
  if lu(n.e)<=threshold{return Self::above(&n.right,threshold)}
  let(a,x)=Self::aggregate(&n.right);let(b,y)=Self::above(&n.left,threshold);
  (a+b+n.multiplicity,x+y+n.e*n.multiplicity as f64)
 }
 fn integrated(t:&EnergyTree)->Option<f64>{let(n,s)=Self::aggregate(t);if n==0{return None}let(k,v)=Self::above(t,lu(s/n as f64)-10.);(k>0).then(||lu(v/k as f64))}
}
pub(crate) struct LiveAnalyzer{filters:[[Filter;2];2],sum:f64,frames:u64,hops:std::collections::VecDeque<f64>,blocks:EnergyTree}
impl Default for LiveAnalyzer{fn default()->Self{Self{filters:[[Filter::default();2];2],sum:0.,frames:0,hops:std::collections::VecDeque::with_capacity(30),blocks:None}}}
impl LiveAnalyzer{
 // Feed the existing packed stereo window using fixed stack scratch, not a second PCM allocation.
 pub(crate) fn feed_bytes(&mut self,at:u64,pcm:&[u8])->Result<Vec<LiveReading>>{
  if pcm.len()%8!=0||at!=self.frames{return Err(err("Live PCM identity/length mismatch"))}
  let mut rows=Vec::with_capacity(pcm.len()/8/HOP+1);let mut scratch=[[0f32;2];256];let mut cursor=at;
  for bytes in pcm.chunks(256*8){let n=bytes.len()/8;for (dst,p) in scratch[..n].iter_mut().zip(bytes.chunks_exact(8)){*dst=[f32::from_le_bytes(p[..4].try_into().unwrap()),f32::from_le_bytes(p[4..].try_into().unwrap())];}
   if !self.feed(cursor,&scratch[..n],&mut rows){return Err(err("Invalid live PCM samples"))}cursor+=n as u64;
  }Ok(rows)
 }
 pub(crate) fn feed(&mut self,at:u64,pcm:&[[f32;2]],out:&mut Vec<LiveReading>)->bool{
  if at!=self.frames||pcm.len() as u64>LIVE_MAX-self.frames||pcm.iter().flatten().any(|x|!x.is_finite()||x.abs()>16.){return false}
  for p in pcm{
   for (ch,v) in p.iter().enumerate(){let y=self.filters[ch][0].step(*v as f64,SHELF);let y=self.filters[ch][1].step(y,RLB);self.sum+=y*y;}
   self.frames+=1;
   if self.frames%HOP as u64==0{
    if self.hops.len()==30{self.hops.pop_front();}self.hops.push_back(self.sum/HOP as f64);self.sum=0.;
    let n=self.hops.len();let power=|width:usize|if n>=width{Some(self.hops.iter().skip(n-width).sum::<f64>()/width as f64)}else{None};
    let moment=power(4);let short=power(30);
    if let Some(e)=moment.filter(|e|lu(*e)>-70.){self.blocks=Some(EnergyNode::insert(self.blocks.take(),e));}
    let integrated=EnergyNode::integrated(&self.blocks);
    let display=|v:Option<f64>|v.filter(|x|*x>1e-20).map(lu);
    out.push(LiveReading{end_frame:self.frames,momentary:display(moment),short_term:display(short),integrated});
   }
  }true
 }
}
#[test]fn audio_meter_live_loudness_chunk_and_prefix_parity(){
 let r=Runner::default();let x:Vec<[f32;2]>=(0..192000).map(|i|{let amp=if i<96000{0.1}else{0.025};let v=(amp*(2.*std::f64::consts::PI*997.*i as f64/48000.).sin())as f32;[v,-v]}).collect();
 let mut a=LiveAnalyzer::default();let mut out=Vec::new();let mut at=0;
 for chunk in x.chunks(4093){assert!(a.feed(at,chunk,&mut out));at+=chunk.len()as u64;}
 assert_eq!(out.len(),40);assert!(out[2].momentary.is_none());assert!(out[28].short_term.is_none());
 for i in [3,19,29,39]{let read=out[i];let prefix=measure(&x[..read.end_frame as usize],&r).unwrap();assert!((read.integrated.unwrap()-prefix.integrated_lufs.unwrap()).abs()<1e-10);}
 assert!(!a.feed(0,&x[..1],&mut out));assert_eq!(out.len(),40);
}

#[test]fn audio_meter_live_loudness_exceeds_old_thirty_second_limit(){
 let mut a=LiveAnalyzer::default();let mut out=Vec::new();let pcm=vec![[0.0,0.0];4800];for i in 0..310{assert!(a.feed(i*4800,&pcm,&mut out));}assert_eq!(a.hops.len(),30);assert_eq!(out.last().unwrap().end_frame,31*48000);assert!(out.last().unwrap().integrated.is_none());
}

#[test]fn audio_meter_live_loudness_tree_matches_reference(){let mut t=None;let mut values=vec![];for i in 0..72000{let e=10f64.powf(-6.+((i*7919)%72000)as f64/12000.);if lu(e)>-70.{values.push(e);t=Some(EnergyNode::insert(t,e));}if [100,1000,10000,71999].contains(&i){let a=EnergyNode::integrated(&t).unwrap();let b=gate(&values).0.unwrap();assert!((a-b).abs()<1e-9);assert!(EnergyNode::height(&t)<40);}}}
#[test]fn audio_meter_live_loudness_packed_chunks(){let pcm=[0.1f32.to_le_bytes(),(-0.1f32).to_le_bytes()].concat().repeat(19200);let mut a=LiveAnalyzer::default();let rows=a.feed_bytes(0,&pcm).unwrap();assert_eq!(rows.len(),4);assert_eq!(rows[3].end_frame,19200);assert!(rows[3].momentary.is_some());assert!(a.feed_bytes(0,&pcm).is_err());}

#[cfg(test)]
mod known_value_tests {
    use super::*;
    fn tone(hz: f64, amp: f64, seconds: usize) -> Vec<[f32; 2]> {
        (0..seconds * 48000)
            .map(|i| {
                let v = (amp * (2. * std::f64::consts::PI * hz * i as f64 / 48000.).sin()) as f32;
                [v, v]
            })
            .collect()
    }
    // Independent expectations: K-weighting magnitude from the published
    // BS.1770 coefficients evaluated in the frequency domain. A stereo sine
    // of amplitude A reads -0.691 + 20*log10(A*|H(f)|) LUFS, and |H| is
    // +0.691 dB at 997 Hz by construction of the -0.691 offset.
    #[test]
    fn loudness_known_frequency_response_and_channels() {
        let r = Runner::default();
        for (hz, expected) in [(50., -24.63), (100., -21.82), (997., -20.0), (10000., -16.65)] {
            let m = measure(&tone(hz, 0.1, 3), &r).unwrap();
            let got = m.integrated_lufs.unwrap();
            assert!((got - expected).abs() < 0.12, "{hz} Hz: {got} vs {expected}");
        }
        // Steady tone: momentary and short-term maxima equal integrated.
        let m = measure(&tone(997., 0.1, 5), &r).unwrap();
        assert!((m.momentary_max_lufs.unwrap() - m.integrated_lufs.unwrap()).abs() < 0.1);
        assert!((m.short_term_max_lufs.unwrap() - m.integrated_lufs.unwrap()).abs() < 0.1);
        assert!(m.loudness_range_lu.unwrap() < 0.2, "steady tone LRA {:?}", m.loudness_range_lu);
        // One silent channel costs exactly 10*log10(2) LU.
        let left: Vec<[f32; 2]> = tone(997., 0.1, 3).into_iter().map(|p| [p[0], 0.]).collect();
        let m = measure(&left, &r).unwrap();
        assert!((m.integrated_lufs.unwrap() + 23.01).abs() < 0.12, "{:?}", m.integrated_lufs);
        // -23 LUFS reference level (EBU R128 programme target).
        let m = measure(&tone(997., 10f64.powf(-23. / 20.), 3), &r).unwrap();
        assert!((m.integrated_lufs.unwrap() + 23.).abs() < 0.1);
    }
    #[test]
    fn loudness_absolute_gate_dc_and_silence() {
        let r = Runner::default();
        // -80 LUFS is below the -70 LUFS absolute gate: no integrated value,
        // but the peaks are still reported at their known level.
        let m = measure(&tone(997., 1e-4, 2), &r).unwrap();
        assert!(m.integrated_lufs.is_none());
        assert!((m.true_peak_dbtp.unwrap() + 80.).abs() < 0.15);
        assert!((m.sample_peak_dbfs.unwrap() + 80.).abs() < 0.15);
        // Just above the gate it measures at its known level.
        let m = measure(&tone(997., 10f64.powf(-69. / 20.), 2), &r).unwrap();
        assert!((m.integrated_lufs.unwrap() + 69.).abs() < 0.2);
        // DC is rejected by the RLB high-pass; DC offsets are reported raw.
        // (A hard DC step is a genuine transient and does measure; ramp in.)
        let dc: Vec<[f32; 2]> = (0..96000)
            .map(|i| {
                let g = (i as f64 / 24000.).min(1.) as f32;
                [0.5 * g, -0.25 * g]
            })
            .collect();
        let m = measure(&dc, &r).unwrap();
        assert!(m.integrated_lufs.is_none_or(|v| v < -50.), "{:?}", m.integrated_lufs);
        assert!((m.left_dc - 0.4375).abs() < 0.001 && (m.right_dc + 0.21875).abs() < 0.001);
        let m = measure(&vec![[0.; 2]; 96000], &r).unwrap();
        assert!(m.integrated_lufs.is_none() && m.true_peak_dbtp.is_none());
        assert!(m.sample_peak_dbfs.is_none() && m.loudness_range_lu.is_none());
    }
    #[test]
    fn loudness_relative_gate_and_range_known_values() {
        let r = Runner::default();
        // 3 s at -20 LUFS + 3 s at -50 LUFS: the -10 LU relative gate drops
        // the quiet half, so integrated stays at the loud level instead of
        // the ungated mean near -23 LUFS.
        let mut x = tone(997., 0.1, 3);
        x.extend(tone(997., 10f64.powf(-50. / 20.), 3));
        let m = measure(&x, &r).unwrap();
        assert!((m.integrated_lufs.unwrap() + 20.).abs() < 0.5, "{:?}", m.integrated_lufs);
        assert!(m.relative_gate_blocks < m.absolute_gate_blocks);
        // Two sustained levels 20 LU apart give LRA near 20 LU (EBU 3342
        // 10th/95th percentiles of gated short-term loudness).
        let mut x = tone(997., 0.1, 15);
        x.extend(tone(997., 0.01, 15));
        let m = measure(&x, &r).unwrap();
        let lra = m.loudness_range_lu.unwrap();
        assert!((lra - 20.).abs() < 1.5, "LRA {lra}");
    }
    #[test]
    fn true_peak_intersample_sinc_impulse() {
        let r = Runner::default();
        // Band-limited impulse centred half a sample off-grid: true peak is
        // exactly 1.0 (0 dBTP) while the largest sample is sinc(0.5)=0.6366
        // (-3.92 dBFS). A sample-peak meter misses 3.92 dB here.
        let mut x = vec![[0f32; 2]; 48000];
        for n in -512i64..512 {
            let t = n as f64 - 0.5;
            let v = ((std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)) as f32;
            x[(24000 + n) as usize] = [v, v];
        }
        let m = measure(&x, &r).unwrap();
        assert!((m.sample_peak_dbfs.unwrap() + 3.92).abs() < 0.05, "{:?}", m.sample_peak_dbfs);
        let tp = m.true_peak_dbtp.unwrap();
        assert!(tp > -1.0 && tp < 0.3, "true peak {tp} dBTP, expected near 0");
        // On-grid impulse: sample peak and true peak coincide at 0 dB.
        let mut x = vec![[0f32; 2]; 48000];
        x[24000] = [1., -1.];
        let m = measure(&x, &r).unwrap();
        assert!(m.sample_peak_dbfs.unwrap().abs() < 1e-9);
        assert!(m.true_peak_dbtp.unwrap().abs() < 0.05);
    }
    #[test]
    fn normalization_plan_known_values() {
        let p = normalization_gain(-20., -6., -16., -1.5).unwrap();
        assert_eq!(p.gain_db, 4.);
        assert_eq!(p.predicted_lufs, -16.);
        assert_eq!(p.predicted_true_peak_dbtp, -2.);
        assert!(!p.limited_by_true_peak);
        let p = normalization_gain(-20., -0.5, -14., -1.5).unwrap();
        assert_eq!(p.gain_db, -1.);
        assert_eq!(p.predicted_lufs, -21.);
        assert!(p.limited_by_true_peak);
        // Attenuation to a quieter target is never peak-limited.
        let p = normalization_gain(-10., -0.2, -23., -1.).unwrap();
        assert_eq!(p.gain_db, -13.);
        assert!(!p.limited_by_true_peak);
        assert!(normalization_gain(f64::NAN, -1., -16., -1.5).is_none());
        assert!(normalization_gain(-20., -1., 3., -1.5).is_none());
        assert!(normalization_gain(-20., -1., -16., 0.5).is_none());
    }
    #[test]
    fn normalization_applied_hits_target_and_ceiling() {
        let r = Runner::default();
        // Quiet tone: gain is loudness-bound, re-measurement lands on target.
        let x = tone(997., 0.05, 3);
        let before = measure(&x, &r).unwrap();
        let plan = normalization_gain(
            before.integrated_lufs.unwrap(),
            before.true_peak_dbtp.unwrap(),
            -16.,
            -1.5,
        )
        .unwrap();
        assert!(!plan.limited_by_true_peak);
        let g = 10f64.powf(plan.gain_db / 20.) as f32;
        let y: Vec<[f32; 2]> = x.iter().map(|p| [p[0] * g, p[1] * g]).collect();
        let after = measure(&y, &r).unwrap();
        assert!((after.integrated_lufs.unwrap() + 16.).abs() < 0.05);
        assert!(after.true_peak_dbtp.unwrap() <= -1.5);
        // High-crest signal (quiet tone + one near-full-scale impulse): the
        // ceiling binds, the shortfall is predicted, and the applied result
        // respects the ceiling instead of clipping toward the target.
        let mut x = tone(997., 0.01, 3);
        x[72000] = [0.9, 0.9];
        let before = measure(&x, &r).unwrap();
        let plan = normalization_gain(
            before.integrated_lufs.unwrap(),
            before.true_peak_dbtp.unwrap(),
            -16.,
            -1.5,
        )
        .unwrap();
        assert!(plan.limited_by_true_peak, "{plan:?} before {before:?}");
        assert!(plan.predicted_lufs < -30.);
        let g = 10f64.powf(plan.gain_db / 20.) as f32;
        let y: Vec<[f32; 2]> = x.iter().map(|p| [p[0] * g, p[1] * g]).collect();
        let after = measure(&y, &r).unwrap();
        assert!(after.true_peak_dbtp.unwrap() <= -1.45, "{:?}", after.true_peak_dbtp);
        assert!((after.integrated_lufs.unwrap() - plan.predicted_lufs).abs() < 0.3);
    }
}

#[cfg(test)]
mod streaming_meter_tests {
    use super::*;
    fn programme() -> Vec<[f32; 2]> {
        // 30 s: loud/quiet halves for gates and LRA, stereo-asymmetric.
        let mut x = Vec::with_capacity(30 * 48000);
        for i in 0..30 * 48000 {
            let t = i as f64 / 48000.;
            let amp = if i < 15 * 48000 { 0.1 } else { 0.01 };
            let v = amp * (2. * std::f64::consts::PI * 997. * t).sin()
                + 0.3 * amp * (2. * std::f64::consts::PI * 251. * t).sin();
            x.push([v as f32, (v * 0.6) as f32]);
        }
        x
    }
    #[test]
    fn streaming_meter_matches_excerpt_meter() {
        let r = Runner::default();
        let x = programme();
        let exact = measure(&x, &r).unwrap();
        for chunk in [4800usize, 4093, 48000] {
            let mut meter = StreamingMeter::new();
            for block in x.chunks(chunk) {
                meter.feed(block).unwrap();
            }
            assert_eq!(meter.frames(), x.len() as u64);
            let state = meter.state_bytes();
            let got = meter.finish();
            println!(
                "stream meter chunk {chunk} integrated {:?} exact {:?}; LRA {:?} exact {:?}; state {state}",
                got.integrated_lufs, exact.integrated_lufs, got.loudness_range_lu,
                exact.loudness_range_lu
            );
            assert!((got.integrated_lufs.unwrap() - exact.integrated_lufs.unwrap()).abs() < 0.02);
            assert!((got.loudness_range_lu.unwrap() - exact.loudness_range_lu.unwrap()).abs() < 0.05);
            assert_eq!(got.true_peak_dbtp, exact.true_peak_dbtp);
            assert_eq!(got.momentary_max_lufs, exact.momentary_max_lufs);
            assert_eq!(got.short_term_max_lufs, exact.short_term_max_lufs);
            assert_eq!(got.complete_blocks, exact.complete_blocks);
            assert_eq!(got.absolute_gate_blocks, exact.absolute_gate_blocks);
            assert!(got.relative_gate_blocks.abs_diff(exact.relative_gate_blocks) <= 2);
            assert_eq!(got.stereo_correlation, exact.stereo_correlation);
            assert_eq!(got.left_rms_dbfs, exact.left_rms_dbfs);
            assert!(state < 400_000, "meter state {state}");
        }
        // Chunk partitioning is bit-identical.
        let mut a = StreamingMeter::new();
        a.feed(&x).unwrap();
        let mut b = StreamingMeter::new();
        for block in x.chunks(7) {
            b.feed(block).unwrap();
        }
        assert_eq!(a.finish(), b.finish());
        // Silence and invalid input.
        let mut meter = StreamingMeter::new();
        meter.feed(&vec![[0.; 2]; 48000]).unwrap();
        let got = meter.finish();
        assert!(got.integrated_lufs.is_none() && got.true_peak_dbtp.is_none());
        assert!(StreamingMeter::new().feed(&[[f32::NAN, 0.]]).is_err());
    }
}
