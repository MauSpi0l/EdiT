//! Conservative deterministic SDR correction, with explicit abstention and a
//! fixed clip-wide grade. Inputs are bounded linear RGB samples from originals.
use crate::{color_program::VisualGrade,looks::luma};
use douno_core::Result;
use serde::Serialize;
#[derive(Clone,Debug,Serialize)]
pub struct Diagnosis{pub samples:usize,pub p05:f32,pub p50:f32,pub p95:f32,pub p99:f32,pub black_fraction:f32,pub white_fraction:f32,pub neutral_fraction:f32,pub neutral_rgb:[f32;3],pub temporal_ev_span:f32}
#[derive(Clone,Debug,Serialize)]
pub struct Advice{pub before:Diagnosis,pub after:Diagnosis,pub target_median:f32,pub confidence:f32,pub grade:VisualGrade,pub objective_before:f32,pub objective_after:f32,pub accepted:bool,pub reason:&'static str}
fn q(x:&[f32],p:f32)->f32{x[((x.len()-1)as f32*p).round()as usize]}
pub fn diagnose(frames:&[Vec<[f32;3]>])->Result<Diagnosis>{
 if frames.is_empty()||frames.len()>5||frames.iter().any(|f|f.is_empty()||f.len()>40000||f.iter().flatten().any(|v|!v.is_finite()||!(0.0..=1.).contains(v))){return Err("Invalid color analysis samples".into())}
 let mut values=Vec::new();let mut medians=Vec::new();let mut neutral:[Vec<f32>;3]=Default::default();let mut black=0;let mut white=0;
 for f in frames{
  let mut y=Vec::with_capacity(f.len());for &x in f{let v=luma(x);y.push(v);let hi=x.iter().copied().fold(0.,f32::max);let lo=x.iter().copied().fold(1.,f32::min);if hi<=0.003{black+=1}if hi>=0.997{white+=1}
   // Only plausible near-neutral midtone samples; gray-world is not assumed for saturated scenes.
   if (0.025..=0.8).contains(&v)&&hi-lo<=0.22*v.max(0.05){for k in 0..3{neutral[k].push(x[k]/v.max(0.0001));}}
  }y.sort_by(f32::total_cmp);medians.push(q(&y,0.5));values.extend(y);
 }
 values.sort_by(f32::total_cmp);let n=values.len();let count=neutral[0].len();let mut ratios=[1.;3];if count>0{for k in 0..3{neutral[k].sort_by(f32::total_cmp);ratios[k]=q(&neutral[k],0.5)}}
 let lo=medians.iter().copied().fold(1.,f32::min).max(0.001);let hi=medians.iter().copied().fold(0.,f32::max).max(lo);
 Ok(Diagnosis{samples:n,p05:q(&values,0.05),p50:q(&values,0.5),p95:q(&values,0.95),p99:q(&values,0.99),black_fraction:black as f32/n as f32,white_fraction:white as f32/n as f32,neutral_fraction:count as f32/n as f32,neutral_rgb:ratios,temporal_ev_span:(hi/lo).log2()})
}
fn range(d:&Diagnosis)->f32{(d.p95.max(0.002)/d.p05.max(0.002)).log2()}
fn objective(d:&Diagnosis,target:f32,neutral:Option<[f32;3]>,ref_range:Option<f32>)->f32{
 let exp=(d.p50.max(0.001)/target.max(0.001)).log2().abs();
 let wb=neutral.map_or(0.,|n|d.neutral_rgb.iter().zip(n).map(|(a,b)|(a-b).abs()).sum::<f32>()/3.);
 exp+wb*2.+4.*d.white_fraction+2.*d.black_fraction+ref_range.map_or(0.,|v|0.15*(range(d)-v).abs())
}
fn evaluate(frames:&[Vec<[f32;3]>],grade:&VisualGrade)->Result<Diagnosis>{
 let layer=grade.compile(1)?;let active=layer.active(0);
 let out:Vec<_>=frames.iter().map(|f|f.iter().map(|&x|active.as_ref().map_or(x,|a|a.apply(x,0.5,0.5))).collect()).collect();
 diagnose(&out)
}
pub fn propose(frames:&[Vec<[f32;3]>],reference:Option<&Diagnosis>,strength:u32,protect_hue:Option<u32>)->Result<Advice>{
 if strength>1000000||protect_hue.is_some_and(|h|h>360){return Err("Auto grade bounds".into())}
 let before=diagnose(frames)?;let target=reference.map_or(0.18,|r|r.p50.clamp(0.04,0.65));
 let neutral=if before.neutral_fraction>=0.12&&reference.is_none_or(|r|r.neutral_fraction>=0.12){Some(reference.map_or([1.;3],|r|r.neutral_rgb))}else{None};
 let ref_range=reference.map(range);let score=objective(&before,target,neutral,ref_range);let mut best=Advice{before:before.clone(),after:before.clone(),target_median:target,confidence:0.,grade:VisualGrade::default(),objective_before:score,objective_after:score,accepted:false,reason:"no safe improvement"};
 if strength==0||before.p50<0.003||before.p95-before.p05<0.008||before.temporal_ev_span>2.0{best.reason="insufficient detail or inconsistent sampled frames";return Ok(best)}
 // Bound the gain by measured highlight headroom. Raise dark nonzero zones
 // separately; clipped samples contain no recoverable source information.
 let ev=(target/before.p50.max(0.001)).log2().clamp(-1.5,1.5).min((0.95/before.p99.max(0.01)).log2().max(0.));
 let ratios=std::array::from_fn::<_,3,_>(|i|neutral.map_or(1.,|n|(n[i]/before.neutral_rgb[i].max(0.1)).clamp(0.85,1.18)));
 let shadow=if before.p05>0.003&&before.p05<0.035&&ev>0.{(0.035/before.p05).log2().min(0.5)}else{0.};
 let mut proposed=VisualGrade{auto_origin:true,exposure_milli_ev:(ev*1000.).round()as i32,zones_milli_ev:[0,(shadow*1000.).round()as i32,(shadow*500.).round()as i32,0,0,0,0],shoulder_ppm:if before.p99>0.9&&ev>0.{250000}else{0},..Default::default()};
 // Balance via bounded independent gains, before existing creative nodes.
 proposed.primaries.gain_ppm=ratios.map(|v|(v*1000000.).round()as u32);
 if let Some(h)=protect_hue{proposed.qualifier=Some(crate::color_program::VisualQualifier{hue_deg:Some(h),hue_width_deg:25,min_chroma_ppm:20000,luma_min_ppm:0,luma_max_ppm:1000000,feather_ppm:40000,invert:true});}
 let contrast=ref_range.map_or(1.,|v|(v/range(&before).max(0.5)).clamp(0.85,1.15));
 let contrasts=if (contrast-1.).abs()<0.0001{vec![1.]}else{vec![1.,contrast]};
 for contrast in contrasts{for fraction in [1000000u64,750000,500000,250000]{
  let mut g=proposed.clone();g.contrast_ppm=(contrast*1000000.).round()as u32;g.strength_ppm=(u64::from(strength)*fraction/1000000)as u32;
  let after=evaluate(frames,&g)?;let cost=objective(&after,target,neutral,ref_range);
  // No new clipping above 0.5 percentage points; don't improve a pooled
  // objective by hiding a single bad sampled frame.
  if (neutral.is_some()&&after.neutral_fraction<before.neutral_fraction*0.5)||after.white_fraction>before.white_fraction+0.005||after.black_fraction>before.black_fraction+0.005||after.temporal_ev_span>before.temporal_ev_span+0.15||cost+0.01>=best.objective_after{continue}
  let mut safe=true;for frame in frames{let single=[frame.clone()];let a=diagnose(&single)?;let b=evaluate(&single,&g)?;if b.white_fraction>a.white_fraction+0.005||b.black_fraction>a.black_fraction+0.005||objective(&b,target,neutral,ref_range)>objective(&a,target,neutral,ref_range)+0.05{safe=false;break}}
  if safe{best.after=after;best.grade=g;best.objective_after=cost;best.accepted=true;best.reason="bounded measured improvement on sampled SDR pixels";best.confidence=((1.-before.temporal_ev_span/2.).clamp(0.,1.)*if neutral.is_some(){0.85}else{0.55}).clamp(0.,1.);}
 }}
 Ok(best)
}
#[cfg(test)]mod tests{use super::*;
 fn gray(scale:f32)->Vec<[f32;3]>{(0..256).map(|i|[scale*(0.1+0.8*i as f32/255.);3]).collect()}
 #[test]fn dark_ramp_improves_without_clipping(){let f=vec![gray(0.15),gray(0.16),gray(0.14)];let a=propose(&f,None,1000000,None).unwrap();assert!(a.accepted);assert!(a.after.p50>a.before.p50&&a.objective_after<a.objective_before);assert!(a.after.white_fraction<=a.before.white_fraction+0.005);}
 #[test]fn flat_and_inconsistent_abstain(){assert!(!propose(&[vec![[0.;3];256]],None,1000000,None).unwrap().accepted);assert!(!propose(&[gray(0.04),gray(1.)],None,1000000,None).unwrap().accepted);}
 #[test]fn saturated_scene_does_not_assume_neutral(){let f=vec![(1..256).map(|i|[i as f32/256.,0.02,0.02]).collect()];let a=propose(&f,None,1000000,None).unwrap();assert!(a.before.neutral_fraction<0.12);assert_eq!(a.grade.primaries.gain_ppm,[1000000;3]);}
 #[test]fn reference_and_protection(){let f=vec![gray(0.25)];let r=diagnose(&[gray(0.5)]).unwrap();let a=propose(&f,Some(&r),1000000,Some(0)).unwrap();assert!(a.accepted);assert!(a.grade.qualifier.unwrap().invert);assert!(a.objective_after<a.objective_before);}
}
