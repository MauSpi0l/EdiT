//! Shared decoded A/V temporal contract. No container/codec provider here.
//! Immutable source identity per sampler; caller provides decoded presentation frames.
use crate::{err,Result,timebase::{Clock,FrameIndex},pcm_native};
use douno_linear_render::{MotionGrid,compositor::Pixel};
#[derive(Clone,Copy,Debug)]
pub struct Plan{clock:Clock,frames:u64,origin:u64,speed:u32,output:u64,consumed:u64}
impl Plan{
 pub fn new(clock:Clock,frames:u64,origin:u64,speed:u32,source_end:u64)->Result<Self>{
  clock.check_duration(frames)?;
  if !(500..=2000).contains(&speed){return Err(err("Unsupported native playback rate"));}
  let output=clock.boundary(frames)?;
  if output==0||output>30*48000{return Err(err("Native temporal window exceeds 30 seconds"));}
  // Constant-rate τ(t) in frame coordinates, converted to 48 kHz source
  // samples with a single ceiling: ceil(τ(frames) * 48000 * den / num).
  let tau=douno_core::tau::Tau::from_permille(douno_core::tau::TauUnit::Frames,
      &[(0,speed as i32),(frames,speed as i32)])?;
  let (whole,rem,den)=tau.phase_at(frames)?;
  let phase_num=i128::from(whole)*i128::from(den)+i128::from(rem);
  let num=phase_num*48000*i128::from(clock.rate.den);
  let den=i128::from(den)*i128::from(clock.rate.num);
  let consumed=u64::try_from((num+den-1)/den)?; // num,den > 0; i128::div_ceil unstable en 1.95
  if origin.checked_add(consumed).is_none_or(|n|n>source_end){return Err(err("Source coverage insufficient"));}
  Ok(Self{clock,frames,origin,speed,output,consumed})
 }
 pub fn frames(&self)->u64{self.frames}
 pub fn output_samples(&self)->u64{self.output}
 pub fn consumed_samples(&self)->u64{self.consumed}
 pub fn picture(&self,index:&FrameIndex<'_>,frame:u64)->Result<(usize,usize,f64)>{
  if frame>=self.frames{return Err(err("Output picture outside plan"));}
  index.cfr(self.clock,frame,self.origin,self.speed,1000)
 }
 /// The decoded PCM window begins at the same source origin as the video.
 /// Source audio rate must be known; all processing after decode is Rust.
 pub fn audio(&self,pcm:&[f32],channels:usize,rate:u32,cancel:&dyn Fn()->bool)->Result<Vec<f32>>{
  if !(1..=8).contains(&channels)||pcm.len()%channels!=0||!(8000..=192000).contains(&rate){return Err(err("Invalid decoded audio window"));}
  let need=u128::from(self.consumed)*u128::from(rate);
  let input_min=usize::try_from(need.div_ceil(48000))?;
  if pcm.len()/channels<input_min{return Err(err("Decoded audio does not cover temporal plan"));}
  let aligned=pcm_native::resample(pcm,channels,rate,48000,cancel)?;
  let out=usize::try_from(self.output)?;
  pcm_native::stretch(&aligned,channels,48000,self.speed,out,cancel)
 }
}
/// Two decoded frame buffers reused across requests. Caller provides an
/// immutable presentation-index source and a decoder callback. No full-video cache.
pub struct VideoSampler{width:usize,height:usize,frames:[Vec<Pixel>;2],ids:[Option<usize>;2],motion:MotionGrid}
impl VideoSampler{
 pub fn new(width:usize,height:usize)->Result<Self>{
  if width==0||height==0||width.checked_mul(height).is_none_or(|n|n>8_294_400){return Err(err("Decoded frame budget"));}
  Ok(Self{width,height,frames:[Vec::new(),Vec::new()],ids:[None,None],motion:MotionGrid::default()})
 }
 pub fn sample(&mut self,plan:&Plan,index:&FrameIndex<'_>,frame:u64,optical:bool,out:&mut[Pixel],mut load:impl FnMut(usize,&mut Vec<Pixel>)->Result<()>,cancel:&dyn Fn()->bool)->Result<bool>{
  let n=self.width*self.height;
  if out.len()!=n||cancel(){return Err(err("Invalid or cancelled picture output"));}
  let(a,b,t)=plan.picture(index,frame)?;
  let needed=if !optical||a==b||t==0.{let k=if t<0.5{a}else{b};[k,k]}else{[a,b]};
  // Preserve whichever adjacent frame is already in the second slot.
  if self.ids[1]==Some(needed[0])&&self.ids[0]!=Some(needed[0]){self.frames.swap(0,1);self.ids.swap(0,1);}
  for i in 0..2{
   if i==1&&needed[0]==needed[1]{break;}
   if self.ids[i]!=Some(needed[i]){
    self.ids[i]=None;self.frames[i].clear();load(needed[i],&mut self.frames[i])?;
    if self.frames[i].len()!=n||self.frames[i].iter().any(|p|!p.a.is_finite()||p.rgb.iter().any(|v|!v.is_finite())){return Err(err("Invalid decoded picture"));}
    self.ids[i]=Some(needed[i]);
   }
  }
  if needed[0]==needed[1]{out.copy_from_slice(&self.frames[0]);return Ok(false);}
  Ok(self.motion.interpolate((0,a as u64,b as u64),&self.frames[0],&self.frames[1],self.width,self.height,t as f32,out,cancel)?)
 }
}
#[cfg(test)]mod tests{
 use super::*;use douno_core::time::Rate;
 #[test]fn native_av_exact_ntsc(){
  let c=Clock::new(Rate::FPS_29_97).unwrap();let p=Plan::new(c,30,0,1250,100000).unwrap();
  assert_eq!(p.output_samples(),48048);assert_eq!(p.consumed_samples(),60060);
  let pcm:Vec<f32>=(0..61000).map(|i|(i as f64*440.*std::f64::consts::TAU/48000.).sin()as f32).collect();
  let y=p.audio(&pcm,1,48000,&||false).unwrap();assert_eq!(y.len(),48048);
  let crossing=y.windows(2).filter(|s|s[0]<=0.&&s[1]>0.).count();assert!((crossing as i32-440).abs()<10);
  assert!(Plan::new(c,30,0,1250,60059).is_err());
 }
 #[test]fn native_video_pair_cache(){
  let c=Clock::new(Rate::FPS_60).unwrap();let p=Plan::new(c,5,0,1000,4800).unwrap();
  let index=FrameIndex::new(&[0,1600,3200],4800).unwrap();let mut v=VideoSampler::new(2,2).unwrap();
  let mut o=vec![Pixel::from_straight([0.;3],1.);4];let mut calls=0;
  for i in 0..5{v.sample(&p,&index,i,false,&mut o,|k,d|{calls+=1;d.resize(4,Pixel::from_straight([k as f32;3],1.));Ok(())},&||false).unwrap();}
  assert_eq!(calls,3);assert_eq!(o[0].rgb,[2.;3]);
 }
}

/// File-level acceptance of the native clock, nearest sampling, PCM retime
/// and native storage. No provider process and no compressed codec claim.
#[test]fn native_av_file_roundtrip(){
 use std::io::Write;
 use douno_core::time::Rate;
 use douno_media_io::{native::Y4m,pcm24};
 let stage=crate::Temp::new(&std::env::temp_dir()).unwrap();
 let video=stage.0.join("source.y4m");let audio=stage.0.join("source.wav");
 let mut f=std::fs::File::create(&video).unwrap();
 f.write_all(b"YUV4MPEG2 W32 H32 F30:1 Ip A1:1 C420jpeg\n").unwrap();
 for i in 0..60u8{f.write_all(b"FRAME\n").unwrap();f.write_all(&[16+i;1024]).unwrap();f.write_all(&[128;512]).unwrap();}
 drop(f);
 let pcm:Vec<f32>=(0..96000).flat_map(|i|{let x=0.5*(i as f64*440.*std::f64::consts::TAU/48000.).sin()as f32;[x,-x]}).collect();
 pcm24::write_stereo(&mut std::fs::File::create(&audio).unwrap(),&pcm).unwrap();
 let mut v=Y4m::open_strict(&video).unwrap();
 let pts:Vec<i64>=(0..v.frame_count()).map(|i|i as i64*1600).collect();
 let index=FrameIndex::new(&pts,v.duration()as i64).unwrap();
 let plan=Plan::new(Clock::new(Rate::FPS_60).unwrap(),60,0,1250,v.duration()).unwrap();
 let out_video=stage.0.join("out.y4m");let mut f=std::fs::File::create(&out_video).unwrap();
 f.write_all(b"YUV4MPEG2 W32 H32 F60:1 Ip A1:1 C420jpeg\n").unwrap();
 let mut buf=Vec::new();
 for i in 0..plan.frames(){
  let(a,b,t)=plan.picture(&index,i).unwrap();v.read_ordinal(if t<0.5{a}else{b},&mut buf).unwrap();
  f.write_all(b"FRAME\n").unwrap();f.write_all(&buf).unwrap();
 }
 drop(f);
 let mut raw=Vec::new();pcm24::decode(&audio,0,72000,&mut raw,||false).unwrap();
 let decoded:Vec<f32>=raw.chunks_exact(4).map(|x|f32::from_le_bytes(x.try_into().unwrap())).collect();
 let samples=plan.audio(&decoded,2,48000,&||false).unwrap();
 let out_audio=stage.0.join("out.wav");pcm24::write_stereo(&mut std::fs::File::create(&out_audio).unwrap(),&samples).unwrap();
 let mut picture=Y4m::open_strict(&out_video).unwrap();assert_eq!(picture.frame_count(),60);assert_eq!(picture.duration(),48000);
 picture.read_ordinal(59,&mut buf).unwrap();assert_eq!(buf[0],53);
 let mut result=Vec::new();pcm24::decode(&out_audio,0,48000,&mut result,||false).unwrap();assert_eq!(result.len(),48000*8);
 assert!(pcm24::decode(&out_audio,48000,1,&mut Vec::new(),||false).is_err());
 let v:Vec<f32>=result.chunks_exact(8).map(|x|f32::from_le_bytes(x[..4].try_into().unwrap())).collect();
 let count=v.windows(2).filter(|p|p[0]<=0.&&p[1]>0.).count();assert!((count as i32-440).abs()<10);
}
