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

 /// CYGNUS baseline: compare equally sized RGB24 thumbnails, preserving caller timestamps.
 /// Motion proxy is pixel difference, not optical flow.
 #[derive(Clone,Copy,Debug,PartialEq)]pub struct VisualEvidence{pub luminance_change:f32,pub motion_proxy:f32,pub histogram_change:f32,pub scene:f32}
 pub fn visual(a:&[u8],b:&[u8])->Option<VisualEvidence>{
 if a.is_empty()||a.len()!=b.len()||!a.len().is_multiple_of(3){return None}
 let n=(a.len()/3)as f32;let(mut la,mut lb,mut delta)=(0.,0.,0.);let mut ha=[0u64;16];let mut hb=[0u64;16];
 let y=|p:&[u8]|(0.2126*p[0]as f32+0.7152*p[1]as f32+0.0722*p[2]as f32)/255.;
 for(p,q)in a.chunks_exact(3).zip(b.chunks_exact(3)){let x=y(p);let z=y(q);la+=x;lb+=z;ha[((x*16.)as usize).min(15)]+=1;hb[((z*16.)as usize).min(15)]+=1;delta+=p.iter().zip(q).map(|(u,v)|u.abs_diff(*v)as f32/255.).sum::<f32>()/3.;}
 let luminance_change=((la-lb)/n).abs();let motion_proxy=delta/n;let histogram_change=ha.iter().zip(hb).map(|(u,v)|u.abs_diff(v)as f32).sum::<f32>()/(2.*n);
 Some(VisualEvidence{luminance_change,motion_proxy,histogram_change,scene:unit(0.5*histogram_change+0.3*motion_proxy+0.2*luminance_change)})
 }
 #[cfg(test)]mod visual_tests{use super::*;#[test]fn static_scene(){assert_eq!(visual(&[20,30,40],&[20,30,40]).unwrap().scene,0.);}#[test]fn hard_change(){assert!(visual(&[0,0,0],&[255,255,255]).unwrap().scene>0.95);}#[test]fn malformed(){assert!(visual(&[0],&[0]).is_none());}}

 /// Autonomous proposal contract. Unknown protection state fails closed.
 #[derive(Clone,Copy,Debug,PartialEq)]pub enum Protection{Unknown,Protected,Clear}
 #[derive(Clone,Copy,Debug,PartialEq)]pub enum Material{None,HardCut,Dissolve,DirectionalSlide,ColorPulse,LowerThird}
 #[derive(Clone,Copy,Debug,PartialEq)]pub struct Proposal{pub decision:Decision,pub material:Material,pub duration_samples:u64,pub sound_accent:bool}
 pub fn propose(mut c:Context,style:Style,last:Option<u64>,protection:Protection,available_overlap:u64)->Proposal{
 c.speech|=protection!=Protection::Clear;
 let mut d=decide(c,style,last);
 let (material,duration)=match d.action{
 Action::Hold=>(Material::None,0),Action::Cut=>(Material::HardCut,0),
 Action::Dissolve if available_overlap>=SR/4=>(Material::Dissolve,available_overlap.min(SR/2)),
 Action::Slide if available_overlap>=SR/8=>(Material::DirectionalSlide,available_overlap.min(SR/4)),
 Action::Dissolve|Action::Slide=>{d.action=Action::Cut;d.reason="insufficient transition overlap";(Material::HardCut,0)},
 Action::ColorPulse=>(Material::ColorPulse,SR/8),Action::GraphicAccent=>(Material::LowerThird,SR*3)};
 Proposal{decision:d,material,duration_samples:duration,sound_accent:style==Style::MusicVideo&&d.action!=Action::Hold&&unit(c.accent)>=0.85}
 }
 #[cfg(test)]mod proposal_tests{use super::*;fn context()->Context{Context{sample:SR*4,rhythm:1.,accent:1.,scene:1.,motion:0.,speech:false,locked:false}}#[test]fn unknown_is_safe(){assert_eq!(propose(context(),Style::MusicVideo,None,Protection::Unknown,SR).material,Material::None);}#[test]fn overlap_fallback(){assert_eq!(propose(context(),Style::Cinematic,None,Protection::Clear,0).material,Material::HardCut);}#[test]fn overlap_bounded(){assert_eq!(propose(context(),Style::Cinematic,None,Protection::Clear,SR).duration_samples,SR/2);}}
