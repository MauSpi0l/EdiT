//! Stereo 48 kHz excerpt loudness, based on ITU-R BS.1770-5 Annex 1.
//! Coefficients are published mathematical constants, not upstream code.
//! Zero initial filter state at excerpt boundary. No true peak or compliance claim.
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
#[derive(Clone,Debug,Serialize)]
pub struct Meter{pub integrated_lufs:Option<f64>,pub momentary_max_lufs:Option<f64>,pub short_term_max_lufs:Option<f64>,pub absolute_gate_blocks:usize,pub relative_gate_blocks:usize,pub complete_blocks:usize,pub relative_gate_lufs:Option<f64>,pub stereo_correlation:Option<f64>,pub mono_fold_loss_db:Option<f64>,pub left_dc:f64,pub right_dc:f64,pub left_rms_dbfs:Option<f64>,pub right_rms_dbfs:Option<f64>}
fn power_db(e:f64)->Option<f64>{(e>1e-20).then(||10.*e.log10())}
pub fn measure(x:&[[f32;2]],r:&Runner)->Result<Meter>{measure_scaled(x,1.,r)}
pub(crate) fn measure_scaled(x:&[[f32;2]],gain:f64,r:&Runner)->Result<Meter>{
 if x.is_empty()||x.len()>MAX||!gain.is_finite()||!(0.0..=1.).contains(&gain){return Err(err("Invalid excerpt meter range/gain"))}
 let mut filters=[[Filter::default();2];2];let mut hops=Vec::with_capacity(x.len()/HOP);let mut segment=0.;let(mut l,mut rr,mut cross,mut dc_l,mut dc_r)=(0.,0.,0.,0.,0.);
 for (i,p) in x.iter().enumerate(){
  if i%HOP==0{r.check()?}
  let a=p[0]as f64*gain;let b=p[1]as f64*gain;
  if p.iter().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid meter sample"))}
  l+=a*a;rr+=b*b;cross+=a*b;dc_l+=a;dc_r+=b;
  for (ch,v) in [a,b].into_iter().enumerate(){let y=filters[ch][0].step(v,SHELF);let y=filters[ch][1].step(y,RLB);segment+=y*y;}
  if (i+1)%HOP==0{hops.push(segment/HOP as f64);segment=0.;}
 }
 let blocks:Vec<_>=hops.windows(4).map(|w|w.iter().sum::<f64>()/4.).collect();
 let short=hops.windows(30).map(|w|w.iter().sum::<f64>()/30.).max_by(f64::total_cmp).filter(|e|*e>1e-20).map(lu);
 let (integrated,abs,rel,threshold)=gate(&blocks);
 let n=x.len()as f64;
 Ok(Meter{integrated_lufs:integrated,momentary_max_lufs:blocks.iter().copied().max_by(f64::total_cmp).filter(|e|*e>1e-20).map(lu),short_term_max_lufs:short,absolute_gate_blocks:abs,relative_gate_blocks:rel,complete_blocks:blocks.len(),relative_gate_lufs:threshold,stereo_correlation:if l*rr>1e-20{Some((cross/(l*rr).sqrt()).clamp(-1.,1.))}else{None},mono_fold_loss_db:if l+rr>1e-20{Some(10.*((l+rr+2.*cross)/(2.*(l+rr))).clamp(1e-15,1.).log10())}else{None},left_dc:dc_l/n,right_dc:dc_r/n,left_rms_dbfs:power_db(l/n),right_rms_dbfs:power_db(rr/n)})
}
#[cfg(test)]mod tests{
 use super::*;
 fn tone(hz:f64,amp:f64,seconds:usize,phase:f32)->Vec<[f32;2]>{(0..seconds*48000).map(|i|{let v=(amp*(2.*std::f64::consts::PI*hz*i as f64/48000.).sin())as f32;[v,v*phase]}).collect()}
 #[test]fn reference_tone_and_gain(){let r=Runner::default();let x=tone(997.,0.1,3,1.);let a=measure(&x,&r).unwrap();let b=measure_scaled(&x,0.5,&r).unwrap();assert!((a.integrated_lufs.unwrap()+20.).abs()<0.15,"{:?}",a);assert!((a.integrated_lufs.unwrap()-b.integrated_lufs.unwrap()-6.0206).abs()<0.001);assert_eq!(a.complete_blocks,27);assert!(a.short_term_max_lufs.is_some());}
 #[test]fn phase_and_short_silence(){let r=Runner::default();let a=measure(&tone(440.,0.1,1,-1.),&r).unwrap();assert!(a.stereo_correlation.unwrap()< -0.999);assert!(a.mono_fold_loss_db.unwrap()< -100.);assert!(a.integrated_lufs.is_some());let b=measure(&vec![[0.;2];48000],&r).unwrap();assert!(b.integrated_lufs.is_none());assert!(b.stereo_correlation.is_none());assert!(measure(&vec![[0.1;2];19199],&r).unwrap().integrated_lufs.is_none());}
 #[test]fn gates_exclude_quiet(){let r=Runner::default();let mut x=tone(997.,0.1,2,1.);x.extend(tone(997.,0.0001,2,1.));let a=measure(&x,&r).unwrap();assert!(a.relative_gate_blocks<a.complete_blocks);assert!(a.integrated_lufs.unwrap()> -22.);assert!(measure(&[[f32::NAN,0.]],&r).is_err());}
}
