pub mod sync;
use douno_core::*;
mod fft;
pub mod adaptive;
use fft::Fft;
const N:usize=2048; const H:usize=480;
pub fn analyze(x:&[f32],hash:String)->MusicMap { analyze_impl(x,hash,false).0 }
pub fn analyze_adaptive(x:&[f32],hash:String)->MusicMap { analyze_impl(x,hash,true).0 }
pub fn analyze_with_trace(x:&[f32],hash:String)->(MusicMap,Vec<adaptive::TempoPoint>){analyze_impl(x,hash,true)}
// Onset = flat log-magnitude spectral flux, plus the same flux
// restricted to <250 Hz (`onset_low`) for beat-phase reward in the
// adaptive tracker: with total flux alone a quiet offbeat hat
// outscored the kick and the grid landed on the contratiempo, while
// weighting the total flux toward lows broke the tempo trace into
// double time (both measured with demanding material,
// tests/material_exigente.rs).
fn analyze_impl(x:&[f32],hash:String,local:bool)->(MusicMap,Vec<adaptive::TempoPoint>) {
 let fft=Fft::new(N);let mut input=vec![(0.0f32,0.0f32);N];let window:Vec<f32>=(0..N).map(|j|0.5-0.5*(std::f32::consts::TAU*j as f32/(N-1) as f32).cos()).collect();let mut prev=vec![0.0;N/2+1];let mut onset=vec![];let mut onset_low=vec![];let mut energy=vec![];
 for (i,frame) in x.windows(N).step_by(H).enumerate(){for (j,v) in input.iter_mut().enumerate(){*v=(frame[j]*window[j],0.0);}fft.forward(&mut input);let mut flux=0.0;let mut flux_low=0.0;let mut bands=[0.0;3];for (k,c) in input[..N/2+1].iter().enumerate(){let mag=c.0.hypot(c.1);let l=(1.0+mag).ln();let hz=k as f32*SR as f32/N as f32;let d=(l-prev[k]).max(0.0);flux+=d;if hz<250.0{flux_low+=d;}prev[k]=l;bands[if hz<250.0{0}else if hz<4000.0{1}else{2}]+=mag*mag;}onset.push(if i==0{0.0}else{flux});onset_low.push(if i==0{0.0}else{flux_low});energy.push(Energy{sample:(i*H+N/2) as u64,low:bands[0].sqrt()/N as f32,mid:bands[1].sqrt()/N as f32,high:bands[2].sqrt()/N as f32,rms:(frame.iter().map(|v|v*v).sum::<f32>()/N as f32).sqrt()});}
 let mut beats=vec![];let mut bpm=None;let mut confidence=0.0;let mut meter=None;
 let mut trace=Vec::new();
 if !local&&onset.len()>200 {let mean=onset.iter().sum::<f32>()/onset.len() as f32;let y:Vec<_>=onset.iter().map(|v|(v-mean).max(0.0)).collect();let power=y.iter().map(|v|v*v).sum::<f32>();if power>1e-6 {let (lag,corr)=(30..=100).map(|l|{let c=y.iter().skip(l).zip(&y).map(|(a,b)|a*b).sum::<f32>()/power;(l,c)}).max_by(|a,b|a.1.total_cmp(&b.1)).unwrap();confidence=corr.clamp(0.0,1.0);if confidence>=0.15 {bpm=Some(6000.0/lag as f32);let max=y.iter().copied().fold(0.0,f32::max).max(1e-6);let mut score=vec![0.0;y.len()];let mut back=vec![None;y.len()];for i in 0..y.len(){let reward=y[i]/max;let mut best=0.0;for d in (lag*3/4).max(1)..=lag*5/4{if i>=d{let cost=2.0*((d as f32/lag as f32).ln()).powi(2);let s=score[i-d]-cost;if s>best{best=s;back[i]=Some(i-d);}}}score[i]=reward+best;}let mut i=(0..score.len()).max_by(|a,b|score[*a].total_cmp(&score[*b])).unwrap();loop{beats.push(Beat{sample:(i*H+N/2) as u64,confidence:(0.5*confidence+0.5*y[i]/max).clamp(0.0,1.0),downbeat_candidate:false});if let Some(j)=back[i]{i=j}else{break}}beats.reverse();if beats.len()>=8 {let phase=(0..4).max_by(|a,b|{let f=|p:usize|beats.iter().skip(p).step_by(4).map(|b|energy[((b.sample as usize-N/2)/H).min(energy.len()-1)].low).sum::<f32>();f(*a).total_cmp(&f(*b))}).unwrap();for (i,b) in beats.iter_mut().enumerate(){b.downbeat_candidate=i%4==phase;}meter=Some(4);}}}}
 if local {beats.clear();bpm=None;confidence=0.;meter=None;let (mut candidate,curve)=adaptive::track(&onset,&onset_low);trace=curve.clone();if candidate.len()>=4 {let c=candidate.iter().map(|b|b.confidence).sum::<f32>()/candidate.len() as f32;let mut tempos:Vec<_>=curve.iter().filter(|t|t.confidence>=0.15).map(|t|t.bpm).collect();tempos.sort_by(f32::total_cmp);if !tempos.is_empty(){bpm=Some(tempos[tempos.len()/2]);confidence=c;meter=adaptive::meter(&mut candidate,&energy);beats=candidate;}}}
 let mut sections=vec![];let mut start=None;for e in &energy{if e.rms<0.005{start.get_or_insert(e.sample);}else if let Some(s)=start.take()&& e.sample-s>=SR/4{sections.push(Section{span:Span{start:s,end:e.sample},kind:SectionKind::Silence,confidence:0.8});}}if let Some(s)=start&& x.len() as u64-s>=SR/4{sections.push(Section{span:Span{start:s,end:x.len() as u64},kind:SectionKind::Silence,confidence:0.8});}
 // One-second blocks, intentionally conservative and heuristic.
 let blocks:Vec<_>=energy.chunks(100).map(|c|{let n=c.len() as f32;(c[0].sample,c.iter().map(|e|e.rms).sum::<f32>()/n,c.iter().map(|e|e.low).sum::<f32>()/n,c.iter().map(|e|e.high).sum::<f32>()/n)}).collect();
 for z in blocks.windows(3){let (a,b,c)=(z[0],z[1],z[2]);if b.1>a.1*1.15 && c.1>b.1*1.15 && c.3>a.3*1.2{sections.push(Section{span:Span{start:a.0,end:c.0},kind:SectionKind::BuildUp,confidence:0.4});}if c.2>b.2*1.7 && c.1>b.1*1.3 && c.2>0.01{sections.push(Section{span:Span{start:c.0,end:(c.0+SR).min(x.len() as u64)},kind:SectionKind::Drop,confidence:0.4});}}
 (MusicMap{schema:SCHEMA,hash,analyzer:if local{"native-local-viterbi-v4".into()}else{"native-fft-dp-v2".into()},sample_rate:SR,duration:x.len() as u64,bpm,confidence,meter_candidate:meter,beats,energy,sections},trace)
}
#[cfg(test)]mod tests{use super::*;#[test]fn silence(){let m=analyze(&vec![0.;SR as usize*3],"x".into());assert!(m.bpm.is_none());assert!(m.beats.is_empty());assert!(!m.sections.is_empty());}#[test]fn click_track(){let mut x=vec![0.;SR as usize*10];for i in (0..x.len()-256).step_by(24000){for j in 0..256{x[i+j]=if j%2==0{0.8}else{-0.8};}}let m=analyze(&x,"x".into());let b=m.bpm.unwrap();assert!((b-120.).abs()<3. || (b-60.).abs()<3.);}}

pub mod recognition;

pub mod dsp;

pub mod editorial;

pub mod separation;
pub mod dialogue;

pub mod acoustic;

pub mod cleanup;

pub mod audio_dsp;
pub mod audio_stretch;

pub mod loudness;
pub mod realtime;
pub mod reverb;
pub mod true_peak;

pub mod restauracion;

pub mod grafo_consumidor;
