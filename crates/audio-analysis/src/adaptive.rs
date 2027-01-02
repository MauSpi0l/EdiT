//! Local periodicity + bounded candidate DP. Independent implementation.
use douno_core::*;
const H:u64=480;
const CENTER:u64=1024;
#[derive(Clone,Copy,Debug,serde::Serialize)]pub struct TempoPoint{pub sample:u64,pub bpm:f32,pub confidence:f32}
// Normalized autocorrelation plus continuity in log-tempo space; retain octave ambiguity.
fn candidates(y:&[f32],center:usize)->Vec<f32>{let a=center.saturating_sub(400);let b=(center+400).min(y.len());(28..=150).map(|lag|{if b-a<=lag*2{return 0.}let(mut xy,mut xx,mut yy)=(0.,0.,0.);for i in a+lag..b{let(u,v)=(y[i],y[i-lag]);xy+=u*v;xx+=u*u;yy+=v*v;}xy/(xx*yy).sqrt().max(1e-9)}).collect()}
fn tempo_path(y:&[f32])->Vec<(usize,f32)>{let obs:Vec<_>=(0..y.len()).step_by(100).map(|i|candidates(y,i)).collect();if obs.is_empty(){return vec![]}let n=123;let mut score=vec![0.;n];let mut back=vec![vec![0usize;n];obs.len()];for (t,row) in obs.iter().enumerate(){let mut next=vec![0.;n];for j in 0..n{let lag=(j+28) as f32;let prior=0.025*(lag/50.).ln().abs();if t==0{next[j]=row[j]-prior;continue}let (k,v)=(0..n).map(|k|{let d=(lag/(k+28)as f32).ln();(k,score[k]-0.36*d.abs()-0.18*d*d)}).max_by(|a,b|a.1.total_cmp(&b.1)).unwrap();back[t][j]=k;next[j]=v+row[j]-prior;}let max=next.iter().copied().fold(f32::NEG_INFINITY,f32::max);for v in &mut next{*v-=max}score=next;}let mut j=(0..n).max_by(|&a,&b|score[a].total_cmp(&score[b])).unwrap();let mut result=vec![(50,0.);obs.len()];for t in (0..obs.len()).rev(){let row=&obs[t];let c=row[j];let rival=row.iter().enumerate().filter(|(k,_)|k.abs_diff(j)>5).map(|(_,v)|*v).fold(0.,f32::max);result[t]=(j+28,(c*(0.6+0.4*((c-rival)/0.20).clamp(0.,1.))).clamp(0.,1.));j=back[t][j];}result}
/// Local autocorrelation on 8-second windows, a new estimate each second, followed by DP on onset candidates.
/// Reports low-confidence sections instead of forcing a grid on noise or silence.
/// `low_onsets` is the same spectral flux restricted to <250 Hz. The
/// beat-phase reward includes it: with total flux alone a quiet offbeat
/// hat outscored the kick and the grid landed on the contratiempo
/// (measured with demanding material, tests/material_exigente.rs);
/// the pulse lives in the low band, as `meter` already assumes.
pub fn track(onsets:&[f32],low_onsets:&[f32])->(Vec<Beat>,Vec<TempoPoint>){if onsets.len()<200{return(vec![],vec![])}let norm=|x:&[f32]|{let mut y=vec![0.;x.len()];let mut sum=0.;for i in 0..x.len(){sum+=x[i];if i>=25{sum-=x[i-25];}y[i]=(x[i]-sum/(i+1).min(25) as f32).max(0.);}let max=y.iter().copied().fold(0.,f32::max);if max>=1e-5{for v in &mut y{*v=(*v/max).sqrt();}}y};let y=norm(onsets);if y.iter().copied().fold(0.,f32::max)<1e-5{return(vec![],vec![])}let ly=if low_onsets.len()==onsets.len(){norm(low_onsets)}else{vec![0.;onsets.len()]};
 let local:Vec<_>=tempo_path(&y);let curve:Vec<_>=local.iter().enumerate().map(|(i,&(l,c))|TempoPoint{sample:i as u64*100*H+CENTER,bpm:6000./l as f32,confidence:c.clamp(0.,1.)}).collect();
 let peaks:Vec<usize>=(1..y.len()-1).filter(|&i|y[i]>=0.08&&y[i]>=y[i-1]&&y[i]>y[i+1]&&local[(i/100).min(local.len()-1)].1>=0.12).collect();if peaks.is_empty(){return(vec![],curve)}
 let mut scores=vec![0.;peaks.len()];let mut back=vec![None;peaks.len()];for (i,&t) in peaks.iter().enumerate(){let(lag,conf)=local[t/100];let reward=0.5+y[t]+0.6*ly[t]+0.3*conf;let mut best=0.;for j in (0..i).rev(){let gap=t-peaks[j];if gap>lag*3{break}if gap<lag*2/3{continue}let ratio=gap as f32/lag as f32;let cost=if ratio>1.6{1.1+4.*(ratio/2.).ln().powi(2)}else{4.*ratio.ln().powi(2)};let v=scores[j]-cost;if v>best{best=v;back[i]=Some(j);}}scores[i]=reward+best;}
 // Backtrack the best chain, then recover earlier chains the DP
 // restarted across a tempo ramp: with demanding material (90->140 BPM)
 // the single best chain began at 14 s and silently dropped the first
 // half. Each recovered chain ends strictly before the next chain's
 // first beat minus a minimum gap, so chains never overlap or repeat.
 let chain=|mut i:usize|{let mut v=Vec::new();loop{v.push(i);if let Some(j)=back[i]{i=j}else{break}}v.reverse();v};
 let i=(0..scores.len()).max_by(|&a,&b|scores[a].total_cmp(&scores[b])).unwrap();
 let mut chains=vec![chain(i)];
 loop{let first=peaks[chains[0][0]];let lag=local[(first/100).min(local.len()-1)].0;let limit=first.saturating_sub(lag*2/3);
  let Some(j)=(0..peaks.len()).filter(|&j|peaks[j]<limit).max_by(|&a,&b|scores[a].total_cmp(&scores[b])) else{break};
  if scores[j]<=0.{break} chains.insert(0,chain(j));}
 let beats=chains.into_iter().flatten().map(|i|{let t=peaks[i];let (_,c)=local[(t/100).min(local.len()-1)];Beat{sample:t as u64*H+CENTER,confidence:(0.65*c+0.35*y[t]).clamp(0.,1.),downbeat_candidate:false}}).collect();(beats,curve)
}
pub fn meter(beats:&mut [Beat],energy:&[Energy])->Option<u8>{if beats.len()<12{return None}let vals:Vec<f32>=beats.iter().map(|b|{let i=energy.partition_point(|e|e.sample<b.sample).min(energy.len().saturating_sub(1));energy.get(i).map(|e|e.low+0.2*e.rms).unwrap_or(0.)}).collect();let avg=vals.iter().sum::<f32>()/vals.len() as f32;if avg<1e-5{return None}let mut choices=Vec::new();for m in [3usize,4,5,6,7]{if vals.len()<m*3{continue}for phase in 0..m{let mut strong=0.;let mut weak=0.;let(mut ns,mut nw)=(0,0);for(i,v)in vals.iter().enumerate(){if i%m==phase{strong+=v;ns+=1}else{weak+=v;nw+=1}}let score=(strong/ns as f32-weak/nw as f32)/avg;choices.push((score,m,phase));}}choices.sort_by(|a,b|b.0.total_cmp(&a.0));let &(score,m,phase)=choices.first()?;let rival=choices.iter().find(|x|x.1!=m).map(|x|x.0).unwrap_or(0.);if score<0.18||score-rival<0.08{return None}for(i,b)in beats.iter_mut().enumerate(){b.downbeat_candidate=i%m==phase;}Some(m as u8)}
#[cfg(test)]mod tests{use super::*;#[test]fn local_tempo_change(){let mut x=vec![0.;2400];for i in (20..1200).step_by(50){x[i]=1.;}for i in (1200..2400).step_by(40){x[i]=1.;}let(b,t)=track(&x,&x);assert!(b.len()>30);assert!((t[5].bpm-120.).abs()<4.);assert!((t[19].bpm-150.).abs()<4.);}#[test]fn silence(){assert!(track(&vec![0.;1000],&vec![0.;1000]).0.is_empty());}}
#[derive(serde::Serialize)]pub struct RhythmDetail{pub schema:u32,pub intervals:Vec<TempoInterval>,pub phrases:Vec<Phrase>,pub meter:Option<u8>,pub note:&'static str}
#[derive(serde::Serialize)]pub struct TempoInterval{pub start:u64,pub end:u64,pub bpm:f32,pub confidence:f32}
#[derive(serde::Serialize)]pub struct Phrase{pub sample:u64,pub bars:u8,pub confidence:f32}
/// Derived candidates only: four-bar boundaries and local beat-to-beat tempo, not semantic verse labels.
pub fn detail(m:&MusicMap)->RhythmDetail{let intervals=m.beats.windows(2).filter_map(|w|{let dt=w[1].sample.checked_sub(w[0].sample)?;if dt==0{return None}Some(TempoInterval{start:w[0].sample,end:w[1].sample,bpm:60.*SR as f32/dt as f32,confidence:w[0].confidence.min(w[1].confidence)})}).collect();let phrases=if m.meter_candidate.is_some(){m.beats.iter().filter(|b|b.downbeat_candidate).step_by(4).map(|b|Phrase{sample:b.sample,bars:4,confidence:b.confidence*0.6}).collect()}else{vec![]};RhythmDetail{schema:1,intervals,phrases,meter:m.meter_candidate,note:"Beat intervals may contain half/double tempo ambiguity; four-bar phrases are candidates."}}
