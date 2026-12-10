//! PR017 R3: read-only audiovisual review from verified RGB and supplied
//! aligned 48 kHz mono PCM. Reuses native CYGNUS and MusicMap. No VFR/PTS claim.
use super::*;
use douno_audio_analysis::editorial as cy;
use douno_core::{MusicMap,OutputProfile,Rational,SR};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config{manifest_sha256:String,pcm_sha256:String,fps_num:u32,fps_den:u32,style:String,clear:Vec<[u64;2]>,protected:Vec<[u64;2]>,locked:Vec<[u64;2]>,allowed_boundaries:Vec<usize>}
#[derive(Deserialize)]
struct Manifest{source_sha256:String,width:usize,height:usize,raster_sha256:Vec<String>}
fn digest(b:&[u8])->String{format!("{:x}",Sha256::digest(b))}
fn bounded(path:&Path,limit:u64)->Result<Vec<u8>>{let f=File::open(path)?;let mut b=vec![];f.take(limit+1).read_to_end(&mut b)?;if b.len()as u64>limit{return Err(err("Editorial input budget"))}Ok(b)}
fn intersects(a:[u64;2],b:[u64;2])->bool{a[0]<b[1]&&b[0]<a[1]}
fn style(s:&str)->Result<cy::Style>{Ok(match s{"dialogue"=>cy::Style::Dialogue,"music_video"=>cy::Style::MusicVideo,"cinematic"=>cy::Style::Cinematic,"product"=>cy::Style::Product,_=>return Err(err("Editorial style"))})}
fn action(a:cy::Action)->&'static str{match a{cy::Action::Hold=>"hold",cy::Action::Cut=>"cut",cy::Action::Dissolve=>"dissolve",cy::Action::Slide=>"slide",cy::Action::ColorPulse=>"color_pulse",cy::Action::GraphicAccent=>"graphic_accent"}}
fn decisions(m:&Manifest,c:&Config,raw:&[u8],map:&MusicMap,p:&OutputProfile)->Result<Vec<Value>>{
 let style=style(&c.style)?;let size=m.width*m.height*3;let beats=cy::candidates(map);let mut last=None;let mut out=vec![];
 let count=m.raster_sha256.len();
 for i in 0..count{
 let start=p.samples_at(i as u64);let end=p.samples_at(i as u64+1);
 let clear=c.clear.iter().any(|s|s[0]<=start&&s[1]>=end);
 let locked=c.locked.iter().any(|&s|intersects(s,[start,end]));let protected=c.protected.iter().any(|&s|intersects(s,[start,end]));
 let protection=if protected{cy::Protection::Protected}else if clear{cy::Protection::Clear}else{cy::Protection::Unknown};
 let visual=if i==0{None}else{cy::visual(&raw[(i-1)*size..i*size],&raw[i*size..(i+1)*size])};
 // Nearest beat to frame boundary, tie goes to earlier beat. Half-frame
 // tolerance bounded to 40ms. Signed error is retained, not rounded away.
 let j=beats.partition_point(|b|b.sample<start);
 let nearest=[j.checked_sub(1).and_then(|j|beats.get(j)),beats.get(j)].into_iter().flatten().min_by_key(|b|(b.sample.abs_diff(start),b.sample));
 let beat=nearest.filter(|b|b.sample.abs_diff(start)<=((end-start)/2).min(SR*40/1000));
 let context=cy::Context{sample:start,rhythm:beat.map_or(0.,|b|b.rhythm),accent:beat.map_or(0.,|b|b.accent),scene:visual.map_or(0.,|v|v.scene),motion:visual.map_or(0.,|v|v.motion_proxy),speech:protected,locked};
 // No transition overlap claimed. Do not allow source cuts except at
 // caller-approved boundaries. This is a review cue, not an edit.
 let proposal=cy::propose(context,style,last,protection,0);
 let mut a=proposal.decision.action;let mut reason=proposal.decision.reason;
 if i==0||matches!(a,cy::Action::Cut|cy::Action::Dissolve|cy::Action::Slide)&&!c.allowed_boundaries.contains(&i){a=cy::Action::Hold;reason="boundary not authorized";}
 if a!=cy::Action::Hold{last=Some(start)}
 out.push(json!({"frame":i,"raster_sha256":m.raster_sha256[i],"sample":start,"end_sample":end,"beat_sample":beat.map(|b|b.sample),"beat_error_samples":beat.map(|b|b.sample as i64-start as i64),"rhythm":context.rhythm,"accent":context.accent,"scene_proxy":context.scene,"motion_proxy":context.motion,"protection":if locked{"locked"}else if protected{"protected"}else if clear{"clear"}else{"unknown"},"action":action(a),"score":proposal.decision.score,"reason":reason,"sound_accent":a!=cy::Action::Hold&&proposal.sound_accent}));
 }Ok(out)
}
pub fn run(bundle:&Path,pcm:&Path,config:&Path,out:&Path,r:&Runner)->Result<Value>{
 let cb=bounded(config,65536)?;let c:Config=serde_json::from_slice(&cb)?;
 let mb=bounded(&bundle.join("manifest.json"),2*1024*1024)?;let m:Manifest=serde_json::from_slice(&mb)?;
 if digest(&mb)!=c.manifest_sha256||m.source_sha256.len()!=64||!m.source_sha256.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))||!(16..=192).contains(&m.width)||!(16..=192).contains(&m.height)||!(1..=120).contains(&m.raster_sha256.len())||c.fps_num==0||c.fps_den==0||c.fps_num>240000||c.fps_den>10000||(c.fps_num as f64/c.fps_den as f64)<4.||(c.fps_num as f64/c.fps_den as f64)>120.{return Err(err("Editorial source/time contract"))}
 let p=OutputProfile{width:m.width as u32,height:m.height as u32,fps:Rational{num:c.fps_num,den:c.fps_den}};
 let n=p.samples_at(m.raster_sha256.len()as u64);if !(2048..=30*SR).contains(&n){return Err(err("Editorial audio duration"))}
 for spans in [&c.clear,&c.protected,&c.locked]{if spans.len()>256||spans.iter().any(|s|s[0]>=s[1]||s[1]>n){return Err(err("Protection interval"))}}
 if c.allowed_boundaries.len()>120||c.allowed_boundaries.iter().any(|&i|i==0||i>=m.raster_sha256.len()){return Err(err("Boundary authorization"))}
 style(&c.style)?;
 let raw=bounded(&bundle.join("frames.rgb"),120*192*192*3)?;let size=m.width*m.height*3;
 if raw.len()!=size*m.raster_sha256.len()||raw.chunks_exact(size).zip(&m.raster_sha256).any(|(b,h)|digest(b)!=*h){return Err(err("Editorial raster identity"))}
 let bytes=bounded(pcm,30*SR*4)?;if bytes.len()as u64!=n*4||digest(&bytes)!=c.pcm_sha256{return Err(err("PCM alignment length or identity"))}
 let x:Vec<f32>=bytes.chunks_exact(4).map(|b|f32::from_le_bytes(b.try_into().unwrap())).collect();
 if x.iter().any(|v|!v.is_finite()||v.abs()>1.){return Err(err("PCM sample range"))}
 r.check()?;let map=douno_audio_analysis::analyze_adaptive(&x,c.pcm_sha256.clone());r.check()?;
 let rows=decisions(&m,&c,&raw,&map,&p)?;
 let report=json!({"source_sha256":m.source_sha256,"manifest_sha256":c.manifest_sha256,"pcm_sha256":c.pcm_sha256,"config_sha256":digest(&cb),"fps":[c.fps_num,c.fps_den],"sample_rate":SR,"duration_samples":n,"music_map":map,"frames":rows,"applied":false,"scope":"caller-aligned CFR and mono f32le PCM; native MusicMap/CYGNUS cues; protection supplied explicitly, not speech recognition or physical sync certification"});
 save_new(out,&report)?;Ok(json!({"frames":m.raster_sha256.len(),"duration_samples":n,"applied":false}))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn rational_clock_and_unknown_protection(){
 let p=OutputProfile{width:16,height:16,fps:Rational{num:30000,den:1001}};
 assert_eq!(p.samples_at(30),48048);
 let m=Manifest{source_sha256:"a".repeat(64),width:16,height:16,raster_sha256:vec!["a".repeat(64);3]};
 let mut c=Config{manifest_sha256:String::new(),pcm_sha256:String::new(),fps_num:30000,fps_den:1001,style:"music_video".into(),clear:vec![],protected:vec![],locked:vec![],allowed_boundaries:vec![1]};
 let raw=[vec![0;768],vec![255;768],vec![0;768]].concat();
 let map:MusicMap=serde_json::from_value(json!({"schema":1,"hash":"fixture","analyzer":"fixture","sample_rate":48000,"duration":p.samples_at(3),"bpm":120.,"confidence":1.,"meter_candidate":4,"beats":[{"sample":p.samples_at(1)+7,"confidence":1.,"downbeat_candidate":true}],"energy":[{"sample":p.samples_at(1),"low":1.,"mid":0.,"high":0.,"rms":1.}],"sections":[]})).unwrap();
 let x=decisions(&m,&c,&raw,&map,&p).unwrap();assert_eq!(x[1]["action"],"hold");assert_eq!(x[1]["beat_error_samples"],7);
 c.clear=vec![[0,p.samples_at(3)]];let x=decisions(&m,&c,&raw,&map,&p).unwrap();assert_ne!(x[1]["action"],"hold");
 c.protected=vec![[p.samples_at(1),p.samples_at(2)]];assert_eq!(decisions(&m,&c,&raw,&map,&p).unwrap()[1]["action"],"hold");
 }
}
