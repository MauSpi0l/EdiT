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
  let num=u128::from(frames)*48000*u128::from(clock.rate.den)*u128::from(speed);
  let den=u128::from(clock.rate.num)*1000;
  let consumed=u64::try_from(num.div_ceil(den))?;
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
