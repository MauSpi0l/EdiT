//! Region compositor. Local effects include a dependency halo; all spatial coordinates are global.
use crate::compositor::{Canvas,Layer,Image,Style,encode709,encode_srgb};
use crate::{gpu::Backend,looks::ColorLayer};
use douno_core::Result;
use douno_color::advanced::Lut3d;
use serde::{Serialize,Deserialize};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Default,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Provider{#[default] Cpu,Auto,Gpu}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(default)]
pub struct RenderOptions{pub tile_size:usize,pub provider:Provider,pub proxy_dir:Option<std::path::PathBuf>}
impl Default for RenderOptions{fn default()->Self{Self{tile_size:256,provider:Provider::Cpu,proxy_dir:None}}}
impl RenderOptions{pub fn validate(&self)->Result<()>{if !(32..=2048).contains(&self.tile_size){return Err("tile_size must be 32..2048".into())}Ok(())}}
pub struct Input<'a>{pub image:Image<'a>,pub layer:&'a Layer,pub local_frame:u64,pub group:&'a [ColorLayer]}
#[derive(Clone,Copy,Debug)]pub struct Region{pub x:usize,pub y:usize,pub w:usize,pub h:usize,pub ox:usize,pub oy:usize,pub tw:usize,pub th:usize}
pub fn regions(w:usize,h:usize,t:usize,halo:usize)->impl Iterator<Item=Region>{(0..h).step_by(t).flat_map(move|y|(0..w).step_by(t).map(move|x|{let rw=t.min(w-x);let rh=t.min(h-y);let ox=x.saturating_sub(halo);let oy=y.saturating_sub(halo);Region{x,y,w:rw,h:rh,ox,oy,tw:(x+rw+halo).min(w)-ox,th:(y+rh+halo).min(h)-oy}}))}
pub fn halo(style:&Style)->usize{style.blur.ceil() as usize+(if style.sharpen>0.{1}else{0})+if style.spatial.enabled(){style.spatial.radius}else{0}}
/// Peak of owned tile buffers (GPU staging conservatively included) plus packed full output.
pub fn bytes(w:usize,h:usize,t:usize,halo:usize,provider:Provider)->u64{let pixels=(t+2*halo).min(w)as u64*(t+2*halo).min(h)as u64;w as u64*h as u64*6+pixels*if provider==Provider::Cpu{32}else{192}}
fn image<'a>(i:&Input<'a>)->Image<'a>{Image{raw:i.image.raw,width:i.image.width,height:i.image.height,transfer:i.image.transfer}}
pub fn render(w:usize,h:usize,t:usize,inputs:&[Input<'_>],style:&Style,lut:Option<&Lut3d>,frame:u64,backend:&mut Backend,display:bool,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()> {
 let stride=if display{3}else{6};out.resize(w.checked_mul(h).and_then(|n|n.checked_mul(stride)).ok_or("output size overflow")?,0);
 let max_w=(t+2*halo(style)).min(w);let max_h=(t+2*halo(style)).min(h);let mut canvas=Canvas::new(max_w,max_h)?;let mut source=if backend.enabled(){Canvas::new(max_w,max_h)?}else{Canvas::new(1,1)?};

 let simple=style.graph.is_none()&&!style.vignette&&style.blur==0.&&style.sharpen==0.&&!style.spatial.enabled()&&style.grade.is_none()&&lut.is_none()&&style.color_layers.iter().all(|l|{let mut neutral=l.look.clone();neutral.exposure_ev=0.;neutral==crate::looks::Look::default()&&l.pro.is_none()&&l.mask.is_none()&&l.qualifier.is_none()});
 let motion=style.motion.prepare(frame);
 for r in regions(w,h,t,halo(style)){let(mut gpu_vignette,mut gpu_grade,mut gpu_lut)=(false,false,false);if cancel(){return Err("frame request cancelled".into())}canvas.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
 if backend.enabled()&&!inputs.is_empty(){let result=(||->Result<()>{backend.resident_begin(&canvas.pixels)?;for i in inputs{if cancel(){return Err("frame request cancelled".into())}let mut layer=i.layer.clone();layer.blend=crate::compositor::Blend::Normal;source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);source.pixels.fill(Default::default());source.layer_group(image(i),&layer,i.local_frame,i.group);backend.resident_push(&source.pixels,i.layer.blend)?;}if style.vignette&&style.blur==0.&&style.sharpen==0.&&!style.spatial.enabled(){backend.resident_vignette([r.tw as u32,r.ox as u32,r.oy as u32,w as u32,h as u32])?;gpu_vignette=true;}if style.grade.is_none()&&style.blur==0.&&style.sharpen==0.&&!style.spatial.enabled(){if let Some(l)=lut{gpu_lut=backend.resident_lut(l)?;}}if simple{for l in &style.color_layers{if l.enabled&&frame>=l.start_frame&&l.end_frame.is_none_or(|e|frame<e)&&l.look.exposure_ev!=0.{let amount=crate::compositor::animated(&l.strength_keys,frame-l.start_frame,l.strength);if amount>0.{backend.resident_exposure(2f32.powf(l.look.exposure_ev),amount)?;}}}gpu_grade=true;}backend.resident_finish(&mut canvas.pixels)})();if let Err(e)=result{if cancel(){return Err(e)}backend.abandon(e)?;gpu_vignette=false;gpu_grade=false;gpu_lut=false;canvas.clear();for i in inputs{canvas.layer_group(image(i),i.layer,i.local_frame,i.group);}}}else{for i in inputs{if cancel(){return Err("frame request cancelled".into())}canvas.layer_group(image(i),i.layer,i.local_frame,i.group);}}

 canvas.effects_remaining(style,if gpu_lut{None}else{lut},frame,gpu_vignette,gpu_grade);canvas.motion_prepared(&motion);for y in 0..r.h{for x in 0..r.w{let p=canvas.pixels[(r.y-r.oy+y)*r.tw+r.x-r.ox+x];let o=((r.y+y)*w+r.x+x)*stride;for c in 0..3{if display{out[o+c]=(encode_srgb(p.rgb[c])*255.).round() as u8}else{out[o+2*c..o+2*c+2].copy_from_slice(&((encode709(p.rgb[c])*65535.).round() as u16).to_le_bytes())}}}}
 }Ok(())
}
#[cfg(test)]mod tests{use super::*;#[test]fn coverage(){let mut v=vec![0;135*99];for r in regions(135,99,32,11){for y in r.y..r.y+r.h{for x in r.x..r.x+r.w{v[y*135+x]+=1}}assert!(r.ox<=r.x&&r.oy<=r.y)}assert!(v.iter().all(|&n|n==1));}#[test]fn parity(){use crate::compositor::{Blend,transfer_table};use douno_color::Transfer;let mut raw=vec![];for i in 0..(97*69){for v in [(i*17%65536)as u16,(i*29%65536)as u16,10000,65535]{raw.extend(v.to_le_bytes());}}let table=transfer_table(Transfer::Bt709);let layer=Layer{rotation_deg:13.,blend:Blend::Screen,..Default::default()};let inp=Input{image:Image{raw:&raw,width:97,height:69,transfer:&table},layer:&layer,local_frame:0,group:&[]};let style=Style{blur:4.,sharpen:0.5,grain:3,vignette:true,spatial:crate::compositor::Spatial{radius:4,detail:0.4,bloom:0.2,..Default::default()},..Default::default()};let mut full=Canvas::new(97,69).unwrap();full.layer(image(&inp),&layer,0);full.effects(&style,None,7);let mut expected=vec![];full.rgb48(&mut expected);let mut got=vec![];render(97,69,32,&[inp],&style,None,7,&mut Backend::cpu(),false,&mut got,&||false).unwrap();for(a,b)in expected.chunks_exact(2).zip(got.chunks_exact(2)){assert!(u16::from_le_bytes([a[0],a[1]]).abs_diff(u16::from_le_bytes([b[0],b[1]]))<=8);}}}

#[cfg(test)] mod motion_parity_tests {
 use super::*;
 #[test] fn motion_tiled_matches_full() {
  let s:Style=serde_json::from_str(include_str!("../../../examples/motion-style.json")).unwrap();s.validate().unwrap();
  let (w,h)=(97,69);let mut canvas=Canvas::new(w,h).unwrap();let mut a=vec![];let mut b=vec![];
  for f in [0,18,35,60,75] {canvas.clear();canvas.effects(&s,None,f);canvas.motion(&s.motion,f);canvas.rgb48(&mut a);render(w,h,32,&[],&s,None,f,&mut Backend::cpu(),false,&mut b,&||false).unwrap();assert_eq!(a,b);}
 }
}

/// Persistent HDR scratch storage: dimensions vary at edge tiles but capacity
/// is retained for the next tile and the next frame.
pub(crate) struct HdrWorkspace{canvas:Canvas,source:Canvas}
impl HdrWorkspace{
 pub(crate) fn new(w:usize,h:usize,t:usize,gpu:bool)->Result<Self>{
  Ok(Self{canvas:Canvas::new(t.min(w),t.min(h))?,source:if gpu{Canvas::new(t.min(w),t.min(h))?}else{Canvas::new(1,1)?}})
 }
}
/// HDR delivery transform after the same geometry/alpha compositor. No SDR grades.
pub(crate) fn render_hdr(w:usize,h:usize,t:usize,inputs:&[Input<'_>],style:&Style,frame:u64,cfg:&crate::hdr_delivery::Settings,display:bool,hlg:&[bool],backend:&mut Backend,workspace:&mut HdrWorkspace,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{render_hdr_bands(w,h,t,inputs,style,frame,cfg,display,false,false,&[],None,hlg,backend,workspace,out,cancel)}
/// Position counts the number of active native inputs below this band.
pub struct HdrBand<'a>{pub position:usize,pub rgba:&'a [u8]}
pub(crate) fn render_hdr_bands(w:usize,h:usize,t:usize,inputs:&[Input<'_>],style:&Style,frame:u64,cfg:&crate::hdr_delivery::Settings,display:bool,linear:bool,packed:bool,bands:&[HdrBand<'_>],transform:Option<&crate::hdr_pipeline::BrowserTransform>,hlg:&[bool],backend:&mut Backend,workspace:&mut HdrWorkspace,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{
 if hlg.len()!=inputs.len()||bands.iter().any(|b|b.position>inputs.len()||b.rgba.len()!=w*h*4)||bands.windows(2).any(|b|b[0].position>b[1].position)||!bands.is_empty()&&transform.is_none(){return Err("Invalid ordered HDR graphics bands".into())}

 let stride=if packed{4}else if linear{12}else if display{3}else{6};out.resize(w.checked_mul(h).and_then(|n|n.checked_mul(stride)).ok_or("HDR output overflow")?,0);
 let HdrWorkspace{canvas,source}=workspace;let motion=style.motion.prepare(frame);
 for r in regions(w,h,t,0){if cancel(){return Err("HDR cancelled".into())}canvas.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
 if backend.enabled()&&(!inputs.is_empty()||!bands.is_empty()){
  let result=(||->Result<()>{
   backend.resident_begin(&canvas.pixels)?;
   let mut bi=0;
   for pos in 0..=inputs.len(){
    if cancel(){return Err("HDR cancelled".into())}
    while bi<bands.len()&&bands[bi].position==pos{
     let band=&bands[bi];let tr=transform.unwrap();source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
     for y in 0..r.th{for x in 0..r.tw{let i=((r.oy+y)*w+r.ox+x)*4;source.pixels[y*r.tw+x]=tr.pixel(&band.rgba[i..i+4]);}}
     backend.resident_push(&source.pixels,crate::compositor::Blend::Normal)?;bi+=1;
    }
    if let Some(i)=inputs.get(pos){
     source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);source.pixels.fill(Default::default());
     if hlg[pos]{source.layer_group_transform(image(i),i.layer,i.local_frame,i.group,crate::hdr_pipeline::hlg_display);}else{source.layer_group(image(i),i.layer,i.local_frame,i.group);}
     backend.resident_push(&source.pixels,crate::compositor::Blend::Normal)?;
    }
   }
   backend.resident_finish(&mut canvas.pixels)
  })();
  if let Err(e)=result{if cancel(){return Err(e)}backend.abandon(e)?;canvas.clear();}
 }
 if !backend.enabled(){
 let mut bi=0;for pos in 0..=inputs.len(){
  while bi<bands.len()&&bands[bi].position==pos{let band=&bands[bi];let tr=transform.unwrap();for y in 0..r.th{for x in 0..r.tw{let i=((r.oy+y)*w+r.ox+x)*4;let p=tr.pixel(&band.rgba[i..i+4]);let k=y*r.tw+x;canvas.pixels[k]=p.over(canvas.pixels[k],crate::compositor::Blend::Normal);}}bi+=1;}
  if let Some(i)=inputs.get(pos){if hlg[pos]{canvas.layer_group_transform(image(i),i.layer,i.local_frame,i.group,crate::hdr_pipeline::hlg_display);}else{canvas.layer_group(image(i),i.layer,i.local_frame,i.group);}}
 }
 }
 let graphics=motion.intersects(r.ox,r.oy,r.tw,r.th,w,h);
 for y in 0..r.h{for x in 0..r.w{let mut p=canvas.pixels[y*r.tw+x];if graphics{let q=motion.pixel(r.x+x,r.y+y,w,h,[0.;4]);let g=crate::compositor::Pixel{rgb:crate::hdr_pipeline::graphic([q[0],q[1],q[2]],cfg.white_nits),a:q[3]};p=g.over(p,crate::compositor::Blend::Normal);}let o=((r.y+y)*w+r.x+x)*stride;
 if packed{out[o..o+4].copy_from_slice(&crate::hdr_pipeline::pq10_word(p.rgb,cfg).to_le_bytes());}else if linear{for c in 0..3{out[o+4*c..o+4*c+4].copy_from_slice(&p.rgb[c].to_le_bytes());}}else if display{out[o..o+3].copy_from_slice(&crate::hdr_pipeline::proof_rgb(p.rgb,cfg));}else{let v=crate::hdr_pipeline::pq_rgb(p.rgb,cfg);for c in 0..3{out[o+2*c..o+2*c+2].copy_from_slice(&v[c].to_le_bytes());}}
 }}
 }Ok(())
}

/// A native GPU consumer takes already transformed premultiplied FP32 tiles.
/// No frame readback or packing occurs in the compositor on this route.
pub trait HdrSurfaceSink{
 fn begin_tile(&mut self,r:Region)->Result<()>;
 fn layer(&mut self,pixels:&[crate::compositor::Pixel])->Result<()>;
 fn end_tile(&mut self)->Result<()>;
}
pub(crate) fn stream_hdr_surface(w:usize,h:usize,t:usize,inputs:&[Input<'_>],style:&Style,frame:u64,cfg:&crate::hdr_delivery::Settings,bands:&[HdrBand<'_>],transform:Option<&crate::hdr_pipeline::BrowserTransform>,hlg:&[bool],workspace:&mut HdrWorkspace,sink:&mut dyn HdrSurfaceSink,cancel:&dyn Fn()->bool)->Result<()>{
 if hlg.len()!=inputs.len()||bands.iter().any(|b|b.position>inputs.len()||b.rgba.len()!=w*h*4)||bands.windows(2).any(|b|b[0].position>b[1].position)||!bands.is_empty()&&transform.is_none(){return Err("HDR source/band identity mismatch".into())}
 let source=&mut workspace.canvas;let motion=style.motion.prepare(frame);
 for r in regions(w,h,t,0){
  if cancel(){return Err("HDR surface cancelled".into())}
  sink.begin_tile(r)?;
  let mut bi=0;
  for pos in 0..=inputs.len(){
   if cancel(){return Err("HDR surface cancelled".into())}
   while bi<bands.len()&&bands[bi].position==pos{
    let band=&bands[bi];let tr=transform.unwrap();source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
    for y in 0..r.h{for x in 0..r.w{let i=((r.y+y)*w+r.x+x)*4;source.pixels[y*r.tw+x]=tr.pixel(&band.rgba[i..i+4]);}}
    if source.pixels.iter().any(|p|p.a>0.){sink.layer(&source.pixels)?;}bi+=1;
   }
   let Some(i)=inputs.get(pos)else{continue};
   source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);source.pixels.fill(Default::default());
   if hlg[pos]{source.layer_group_transform(image(i),i.layer,i.local_frame,i.group,crate::hdr_pipeline::hlg_display)}else{source.layer_group(image(i),i.layer,i.local_frame,i.group)}
   if source.pixels.iter().any(|p|p.a>0.){sink.layer(&source.pixels)?;}
  }
  if motion.intersects(r.ox,r.oy,r.tw,r.th,w,h){
   source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
   for y in 0..r.h{for x in 0..r.w{let q=motion.pixel(r.x+x,r.y+y,w,h,[0.;4]);source.pixels[y*r.tw+x]=crate::compositor::Pixel{rgb:crate::hdr_pipeline::graphic([q[0],q[1],q[2]],cfg.white_nits),a:q[3]};}}
   if source.pixels.iter().any(|p|p.a>0.){sink.layer(&source.pixels)?;}
  }
  sink.end_tile()?;
 }Ok(())
}
#[cfg(test)]mod surface_tests{
 use super::*;use crate::compositor::{Pixel,Blend};
 struct Reference{w:usize,out:Vec<u8>,r:Option<Region>,p:Vec<Pixel>}
 impl HdrSurfaceSink for Reference{
  fn begin_tile(&mut self,r:Region)->Result<()>{self.r=Some(r);self.p.resize(r.w*r.h,Pixel::default());self.p.fill(Pixel{rgb:[0.;3],a:1.});Ok(())}
  fn layer(&mut self,p:&[Pixel])->Result<()>{for(a,b)in p.iter().zip(&mut self.p){*b=a.over(*b,Blend::Normal)}Ok(())}
  fn end_tile(&mut self)->Result<()>{let r=self.r.take().unwrap();for y in 0..r.h{for x in 0..r.w{let i=((r.y+y)*self.w+r.x+x)*4;self.out[i..i+4].copy_from_slice(&crate::hdr_pipeline::pq10_word(self.p[y*r.w+x].rgb,&Default::default()).to_le_bytes());}}Ok(())}
 }
 #[test]fn resident_sink_matches_packed_edges_and_motion(){
  let(w,h,t)=(97,69,32);let cfg=crate::hdr_delivery::Settings::default();
  let style:Style=serde_json::from_str(include_str!("../../../examples/motion-style.json")).unwrap();
  let raw=vec![255u8;w*h*8];let tab=crate::hdr_pipeline::tables(&cfg).0;let layer=Layer{opacity:0.5,..Default::default()};
  let input=Input{image:Image{raw:&raw,width:w,height:h,transfer:&tab},layer:&layer,local_frame:0,group:&[]};
  let mut ws=HdrWorkspace::new(w,h,t,false).unwrap();let mut reference=Reference{w,out:vec![0;w*h*4],r:None,p:vec![]};let mut packed=vec![];
  stream_hdr_surface(w,h,t,&[input],&style,18,&cfg,&[],None,&[false],&mut ws,&mut reference,&||false).unwrap();
  let input=Input{image:Image{raw:&raw,width:w,height:h,transfer:&tab},layer:&layer,local_frame:0,group:&[]};
  render_hdr_bands(w,h,t,&[input],&style,18,&cfg,false,false,true,&[],None,&[false],&mut Backend::cpu(),&mut ws,&mut packed,&||false).unwrap();
  assert_eq!(reference.out,packed);
 }
}
