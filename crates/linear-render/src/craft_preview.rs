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
