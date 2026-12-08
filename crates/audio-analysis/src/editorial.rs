//! Editorial decisions from the existing adaptive music map. Time is 48 kHz samples.
use douno_core::*;
#[derive(Clone,Copy,Debug,PartialEq)]pub enum Style{Dialogue,MusicVideo,Cinematic,Product}
#[derive(Clone,Copy,Debug,PartialEq)]pub enum Action{Hold,Cut,Dissolve,Slide,ColorPulse,GraphicAccent}
#[derive(Clone,Copy,Debug)]pub struct Context{pub sample:u64,pub rhythm:f32,pub accent:f32,pub scene:f32,pub motion:f32,pub speech:bool,pub locked:bool}
#[derive(Clone,Copy,Debug,PartialEq)]pub struct Decision{pub sample:u64,pub action:Action,pub score:f32,pub reason:&'static str}
fn unit(x:f32)->f32{if x.is_finite(){x.clamp(0.,1.)}else{0.}}
pub fn decide(c:Context,style:Style,last:Option<u64>)->Decision{
 let r=unit(c.rhythm);let a=unit(c.accent);let s=unit(c.scene);let m=unit(c.motion);
 let score=match style{Style::MusicVideo=>0.45*r+0.35*a+0.2*s,Style::Dialogue=>0.15*r+0.15*a+0.7*s,Style::Cinematic=>0.2*r+0.2*a+0.6*s,Style::Product=>0.3*r+0.3*a+0.4*s};
 let min=match style{Style::MusicVideo=>SR/3,Style::Dialogue=>SR*2,Style::Cinematic=>SR*2,Style::Product=>SR};
 let (action,reason)=if c.locked{(Action::Hold,"locked region")}else if c.speech{(Action::Hold,"protected speech")}else if last.is_some_and(|p|c.sample.saturating_sub(p)<min){(Action::Hold,"minimum spacing")}else if score>=0.65&&s>=0.5{(if style==Style::Cinematic&&m<0.3{Action::Dissolve}else if style==Style::MusicVideo&&m>0.7{Action::Slide}else{Action::Cut},"rhythm and visual evidence")}else if style==Style::MusicVideo&&r>=0.6&&a>=0.6{(Action::ColorPulse,"accent without scene boundary")}else if style==Style::Product&&r>=0.6&&a>=0.6{(Action::GraphicAccent,"product graphic accent")}else{(Action::Hold,"insufficient evidence")};
 Decision{sample:c.sample,action,score,reason}
}
pub fn candidates(map:&MusicMap)->Vec<Context>{map.beats.iter().map(|b|{let i=map.energy.partition_point(|e|e.sample<b.sample);let a=map.energy.get(i).or_else(||map.energy.last()).map(|e|e.low).unwrap_or(0.);let start=i.saturating_sub(100);let end=i.min(map.energy.len());let mean=if start<end{map.energy[start..end].iter().map(|e|e.low).sum::<f32>()/(end-start)as f32}else{a};Context{sample:b.sample,rhythm:b.confidence,accent:unit(a/(mean.max(0.00001)*2.)),scene:0.,motion:0.,speech:false,locked:false}}).collect()}
#[cfg(test)]mod tests{use super::*;fn c()->Context{Context{sample:SR*3,rhythm:1.,accent:1.,scene:1.,motion:0.,speech:false,locked:false}}#[test]fn speech_and_lock(){let mut x=c();x.speech=true;assert_eq!(decide(x,Style::MusicVideo,None).action,Action::Hold);x.speech=false;x.locked=true;assert_eq!(decide(x,Style::MusicVideo,None).action,Action::Hold);}#[test]fn accent_is_not_cut(){let mut x=c();x.scene=0.;assert_eq!(decide(x,Style::MusicVideo,None).action,Action::ColorPulse);assert_eq!(decide(x,Style::Dialogue,None).action,Action::Hold);}#[test]fn spacing(){assert_eq!(decide(c(),Style::MusicVideo,Some(SR*3-1)).action,Action::Hold);}#[test]fn scene_cut(){assert_eq!(decide(c(),Style::MusicVideo,None).action,Action::Cut);}}
