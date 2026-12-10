//! Shared aesthetic profiles and bounded temporal decisions. Sample time = 48 kHz.
use super::*;
#[derive(Clone,Copy,Debug,Serialize)]
pub struct Aesthetic{pub id:&'static str,pub tone:&'static str,pub min_ms:u64,pub target_ms:u64,pub max_ms:u64,pub audio:f32,pub visual:f32,pub motion:f32,pub dialogue_first:bool}
macro_rules! p{($id:literal,$tone:literal,$min:literal,$target:literal,$max:literal,$a:literal,$v:literal,$m:literal,$d:literal)=>{Aesthetic{id:$id,tone:$tone,min_ms:$min,target_ms:$target,max_ms:$max,audio:$a,visual:$v,motion:$m,dialogue_first:$d}}}
pub const PROFILES:&[Aesthetic]=&[
 p!("cinematic","cine",1600,4000,8000,0.35,0.45,0.20,false),
 p!("fashion","cine",700,2100,5000,0.45,0.35,0.20,false),
 p!("luxury","calm",1400,4000,9000,0.30,0.45,0.25,false),
 p!("music_video","hype",300,1300,4000,0.60,0.25,0.15,false),
 p!("dance","hype",300,1100,3500,0.55,0.15,0.30,false),
 p!("sports","hype",350,1400,4000,0.45,0.25,0.30,false),
 p!("travel","balanced",800,2700,6000,0.40,0.35,0.25,false),
 p!("lifestyle","balanced",750,2400,5500,0.40,0.40,0.20,false),
 p!("product","balanced",900,2600,6000,0.35,0.50,0.15,false),
 p!("food","balanced",700,2200,5500,0.40,0.45,0.15,false),
 p!("beauty","calm",1200,3200,7000,0.35,0.50,0.15,false),
 p!("short_social","hype",350,1300,3500,0.50,0.35,0.15,false),
 p!("trailer","hype",450,1700,5000,0.50,0.30,0.20,false),
 p!("documentary","cine",1800,4500,10000,0.15,0.60,0.25,true),
 p!("interview","calm",2500,5500,12000,0.10,0.70,0.20,true),
 p!("tutorial","balanced",1500,4000,12000,0.10,0.70,0.20,true),
 p!("ugc","balanced",1000,2800,6500,0.25,0.55,0.20,true),
 p!("ambient","calm",2500,6500,15000,0.20,0.50,0.30,false),
 p!("asmr","calm",2000,6000,15000,0.15,0.55,0.30,true),
 p!("animation","balanced",500,2000,5500,0.45,0.30,0.25,false),
 p!("news","balanced",1400,3800,9000,0.10,0.75,0.15,true),
 p!("event","balanced",800,2600,7000,0.35,0.40,0.25,true),
 p!("gaming","hype",350,1600,5000,0.40,0.30,0.30,true),
 p!("architecture","calm",1500,4500,10000,0.25,0.50,0.25,false),
];
pub fn profile(id:&str)->Option<&'static Aesthetic>{PROFILES.iter().find(|p|p.id==id)}
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]
pub struct Cue{pub sample:u64,pub audio:f32,pub visual:f32,pub motion:f32}
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]
pub struct Snap{pub sample:u64,pub score:f32,pub offset_samples:i64}
fn unit(x:f32)->f32{if x.is_finite(){x.clamp(0.,1.)}else{0.}}
/// No manufactured candidate: absent evidence returns None. Protected intervals include edges.
pub fn snap(target:u64,lo:u64,hi:u64,radius:u64,cues:&[Cue],protected:&[Span],p:&Aesthetic)->Option<Snap>{
 if lo>hi||radius==0||radius>SR*10{return None}
 cues.iter().filter_map(|c|{let dist=c.sample.abs_diff(target);if c.sample<lo||c.sample>hi||dist>radius||protected.iter().any(|s|s.start<=c.sample&&c.sample<s.end){return None}
 let evidence=p.audio*unit(c.audio)+p.visual*unit(c.visual)+p.motion*unit(c.motion);if evidence<0.15{return None}
 let score=evidence-0.15*dist as f32/radius as f32;
 Some(Snap{sample:c.sample,score,offset_samples:if c.sample>=target{dist as i64}else{-(dist as i64)}})
 }).max_by(|a,b|a.score.total_cmp(&b.score).then_with(||b.sample.abs_diff(target).cmp(&a.sample.abs_diff(target))).then_with(||b.sample.cmp(&a.sample)))
}
/// Reuses existing beat and low/mid/high energy maps; no second FFT.
pub fn music_cues(m:&MusicMap)->Vec<Cue>{
 m.beats.iter().filter(|b|b.confidence.is_finite()&&b.confidence>=0.35&&b.sample<m.duration).map(|b|{
 let idx=m.energy.partition_point(|e|e.sample<b.sample);let e=m.energy.get(idx).or_else(||m.energy.last());
 let prior=&m.energy[idx.saturating_sub(50)..idx.min(m.energy.len())];
 let accent=e.map(|e|{let cur=e.low+e.mid+e.high;let avg=if prior.is_empty(){cur}else{prior.iter().map(|x|x.low+x.mid+x.high).sum::<f32>()/prior.len() as f32};if cur>1e-6{unit(cur/(2.*avg.max(1e-6)))}else{0.}}).unwrap_or(0.);
 Cue{sample:b.sample,audio:unit(0.65*b.confidence+0.25*accent+if b.downbeat_candidate{0.1}else{0.}),visual:0.,motion:0.}
 }).collect()
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn profiles_valid(){let mut ids=std::collections::HashSet::new();for p in PROFILES{assert!(ids.insert(p.id));assert!(p.min_ms<=p.target_ms&&p.target_ms<=p.max_ms);assert!((p.audio+p.visual+p.motion-1.).abs()<1e-6)}}
 #[test]fn strong_cue_wins_and_protection(){let p=profile("music_video").unwrap();let cues=[Cue{sample:48000,audio:0.35,visual:0.,motion:0.},Cue{sample:49600,audio:1.,visual:0.,motion:0.}];assert_eq!(snap(48000,40000,60000,8000,&cues,&[],p).unwrap().sample,49600);assert_eq!(snap(48000,40000,60000,8000,&cues,&[Span{start:49000,end:50000}],p).unwrap().sample,48000);assert!(snap(48000,40000,60000,8000,&[],&[],p).is_none())}
}

/// Recurrent energy accents, estimated from the existing 10 ms FFT energy map.
/// Not instrument recognition or repeated melody identification.
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]
pub struct Pulse{pub sample:u64,pub strength:f32,pub recurrence:f32,pub trough_before:bool,pub interval_samples:Option<u64>}
pub fn pulses(m:&MusicMap)->Vec<Pulse>{
 if m.sample_rate!=SR||m.duration==0||m.energy.len()>180001||m.energy.windows(2).any(|w|w[0].sample>=w[1].sample){return vec![]}
 let mut bins=Vec::<(u64,f32,[f32;3],u64)>::new();
 // Bins are aligned by timestamps, not assumed contiguous.
 for e in &m.energy{if e.sample>=m.duration||![e.rms,e.low,e.mid,e.high].iter().all(|x|x.is_finite()&&*x>=0.){continue}let t=e.sample/(SR/20)*(SR/20);let b=[e.low,e.mid,e.high];if let Some(last)=bins.last_mut().filter(|x|x.0==t){if e.rms>last.1{*last=(t,e.rms,b,e.sample)}}else{bins.push((t,e.rms,b,e.sample))}}
 if bins.len()<5{return vec![]}
 let mut rms:Vec<_>=bins.iter().map(|x|x.1).collect();rms.sort_by(f32::total_cmp);let scale=rms[(rms.len()-1)*9/10].max(0.005);
 let mut peaks:Vec<(u64,f32,[f32;3],bool)>=vec![];
 for i in 2..bins.len()-2{let(_,e,b,t)=bins[i];if e<scale*0.35||e<=bins[i-1].1||e<bins[i+1].1{continue}
 let baseline=bins[i-2].1.max(bins[i-1].1);if e<baseline*1.25||e-baseline<0.005{continue}
 if peaks.last().is_some_and(|x|t-x.0<SR/10){continue}
 let sum=b.iter().sum::<f32>();let bands=if sum>1e-9{b.map(|v|v/sum)}else{[0.;3]};
 let trough=bins[i.saturating_sub(8)..i].iter().any(|x|x.1<(e*0.12).max(0.002));
 peaks.push((t,unit(e/scale),bands,trough));
 }
 let mut out=vec![];
 for (i,&(t,strength,b,trough)) in peaks.iter().enumerate(){
 let mut recurrence=0.;let mut interval=None;
 // Compare at most the previous eight accents. Require two similarly spaced intervals.
 for j in i.saturating_sub(8)..i{let lag=t-peaks[j].0;if !(SR/5..=SR*4).contains(&lag){continue}
 for k in j.saturating_sub(8)..j{let prev=peaks[j].0-peaks[k].0;if prev.abs_diff(lag)>lag/8+SR/20{continue}
 let similarity=|a:[f32;3],b:[f32;3]|1.-a.iter().zip(b).map(|(x,y)|(*x-y).abs()).sum::<f32>()/2.;
 let amp=1.-(strength-peaks[j].1).abs().max((strength-peaks[k].1).abs());
 let score=unit(similarity(b,peaks[j].2).min(similarity(b,peaks[k].2))*amp);
 if score>recurrence{recurrence=score;interval=Some(lag)}
 }}
 out.push(Pulse{sample:t,strength,recurrence,trough_before:trough,interval_samples:interval});
 }out
}
#[cfg(test)]mod pulse_tests{use super::*;#[test]fn repeating_energy_not_silence(){let mut m=MusicMap{schema:SCHEMA,hash:"test".into(),analyzer:"test".into(),sample_rate:SR,duration:SR*3,bpm:None,confidence:0.,meter_candidate:None,beats:vec![],energy:(0..300).map(|i|{let v=if i%50==20{0.5}else{0.001};Energy{sample:i*480,low:v,mid:0.,high:0.,rms:v}}).collect(),sections:vec![]};let p=pulses(&m);assert!(p.iter().any(|x|x.recurrence>0.9&&x.trough_before));for e in &mut m.energy{e.rms=0.;e.low=0.;}assert!(pulses(&m).is_empty());}}
