//! Opt-in compositor bridge: straight sRGB RGBA8 -> linear premultiplied EdiT Pixel.
//! Preview only; never claim this is original precision or use it for export.
use douno_core::Result;
use douno_color::{craft_bridge::ColorBridge,craft_full::{ColorPipeline,ColorSpace,Range}};
use douno_media_io::{craft_channel,vfr::Index};
use crate::compositor::{Canvas,Pixel,Blend};
use std::path::Path;
pub struct Preview{color:ColorBridge}
impl Preview{
 pub fn new()->Result<Self>{craft_channel::capabilities()?;Self::local()}
 fn local()->Result<Self>{Ok(Self{color:ColorBridge::new(ColorSpace::Srgb,Range::Full,ColorPipeline::REC709,ColorSpace::Srgb,None).ok_or("invalid color bridge")?})}
 /// No hidden reuse across revisions. Caller supplies validated source ID/index and cancellation.
 pub fn request(&self,path:&Path,sha:&str,index:&Index,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<craft_channel::Batch>{craft_channel::video(path,sha,index,start,count,cancel)}
 /// Uses the existing normal premultiplied compositor over opaque black.
 /// Build one canvas at a time; cap pixel count at 4K. Preserve alpha until compositing.
 pub fn composite(&self,w:u32,h:u32,rgba:&[u8])->Result<Vec<u8>>{
  let n=(w as usize).checked_mul(h as usize).ok_or("geometry overflow")?;
  if n==0||n>3840*2160||rgba.len()!=n*4{return Err("preview compositor budget".into())}
  let mut canvas=Canvas::new(w as usize,h as usize)?;
  for (dst,src)in canvas.pixels.iter_mut().zip(rgba.chunks_exact(4)){
   let input=[src[0]as f32/255.,src[1]as f32/255.,src[2]as f32/255.];
   let rgb=self.color.working_rgb(input).ok_or("invalid input color")?;
   *dst=Pixel::from_straight(rgb,src[3]as f32/255.).over(Pixel{rgb:[0.;3],a:1.},Blend::Normal);
  }
  let mut out=Vec::new();canvas.rgb8_display(&mut out);Ok(out)
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn alpha_and_color(){let p=Preview::local().unwrap();let out=p.composite(2,1,&[255,0,0,255,255,255,255,0]).unwrap();assert_eq!(out,[255,0,0,0,0,0]);assert!(p.composite(2,1,&[0;4]).is_err());}
}

/// Source audition only: prepare outside the transport lock, then publish with existing epoch guard.
/// Mono duplicates to stereo explicitly; stereo remains unmodified. Not the mixed timeline.
pub fn prepare_audio(path:&Path,sha:&str,plan:crate::audio_queue::FillPlan,cancel:&dyn Fn()->bool)->Result<Vec<[f32;2]>>{
 let w=craft_channel::audio(path,sha,plan.at,plan.count,cancel)?;
 stereo(&w)
}
fn stereo(w:&craft_channel::AudioWindow)->Result<Vec<[f32;2]>>{
 if w.rate!=48000||!matches!(w.channels,1|2)||w.pcm.len()!=w.frames as usize*usize::from(w.channels)||w.pcm.iter().any(|x|!x.is_finite()){return Err("invalid audition PCM".into())}
 Ok(if w.channels==1{w.pcm.iter().map(|&x|[x,x]).collect()}else{w.pcm.chunks_exact(2).map(|x|[x[0],x[1]]).collect()})
}
#[cfg(test)]mod audio_tests{use super::*;use crate::audio_queue::AudioQueue;
 #[test]fn audition_epoch(){let mut q=AudioQueue::new(2);let p=q.plan(1,4,6,2).unwrap();let w=craft_channel::AudioWindow{start:4,frames:2,rate:48000,channels:1,pcm:vec![0.25,-0.5],ipc_us:0};let frames=stereo(&w).unwrap();assert!(!q.commit_frames(p,2,4,&frames));assert!(q.commit_frames(p,1,4,&frames));assert_eq!(q.pop(),Some([0.25,0.25]));assert_eq!(q.pop(),Some([-0.5,-0.5]));}
}

/// Consolidated source preview. A/V publication is atomic at the API boundary:
/// no output is returned unless the source, both channels and every composited frame pass.
pub struct SourcePreview{pub width:u32,pub height:u32,pub pts:Vec<i64>,pub timescale:u32,pub rgb:Vec<Vec<u8>>,pub audio_start:u64,pub stereo:Vec<[f32;2]>,pub transport_us:u64}
impl Preview{
 pub fn paired(&self,path:&Path,sha:&str,index:&Index,start:usize,count:usize,parallel:bool,cancel:&(dyn Fn()->bool+Sync))->Result<SourcePreview>{
  let batch=craft_channel::paired(path,sha,index,start,count,parallel,cancel)?;
  let mut rgb=Vec::with_capacity(count);let mut pts=Vec::with_capacity(count);
  for frame in &batch.video.frames{
   if cancel(){return Err("source preview cancelled".into())}
   rgb.push(self.composite(batch.video.width,batch.video.height,&frame.rgba)?);pts.push(frame.pts);
  }
  let stereo=stereo(&batch.audio)?;
  if cancel()||douno_media_io::hash(path)?!=sha{return Err("source changed during composition".into())}
  Ok(SourcePreview{width:batch.video.width,height:batch.video.height,pts,timescale:batch.video.timescale,rgb,audio_start:batch.audio.start,stereo,transport_us:batch.elapsed_us})
 }
}

/// Persist the source decoder across interactive preview requests.
/// The RGBA8 path is deliberately separate from full precision timeline export.
pub struct PersistentPreview{preview:Preview,session:craft_channel_session::Session}
use douno_media_io::craft_session as craft_channel_session;
pub struct PersistentFrames{pub width:u32,pub height:u32,pub pts:Vec<i64>,pub rgb:Vec<Vec<u8>>,pub decoder_opens:u32,pub packets_decoded:u64,pub request_id:u64,pub ipc_us:u64,pub pipe_payload_bytes:usize,pub mapped_payload_bytes:usize}
impl PersistentPreview{
 pub fn open(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{Ok(Self{preview:Preview::new()?,session:craft_channel_session::Session::open(path,sha,cancel)?})}
 pub fn open_shared(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{Ok(Self{preview:Preview::new()?,session:craft_channel_session::Session::open_shared(path,sha,cancel)?})}
 pub fn frames(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<PersistentFrames>{
  let preview=&self.preview;
  self.session.with_batch(start,count,cancel,|view,stats|{
   let mut pts=Vec::with_capacity(count);let mut rgb=Vec::with_capacity(count);
   for (p,rgba) in view.frames(){if cancel(){return Err("preview cancelled".into())}pts.push(p);rgb.push(preview.composite(view.width,view.height,rgba)?);}
   Ok(PersistentFrames{width:view.width,height:view.height,pts,rgb,decoder_opens:stats.decoder_opens,packets_decoded:stats.packets_decoded,request_id:stats.request_id,ipc_us:stats.ipc_us,pipe_payload_bytes:stats.pipe_payload_bytes,mapped_payload_bytes:stats.mapped_payload_bytes})
  })
 }
}
