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
/// Por defecto Auto: la persona no elige motor; el planificador
/// Roofline medido decide y sin adaptador real corre la CPU universal
/// con abstención nombrada en el informe.
impl Default for RenderOptions{fn default()->Self{Self{tile_size:256,provider:Provider::Auto,proxy_dir:None}}}
impl RenderOptions{pub fn validate(&self)->Result<()>{if !(32..=2048).contains(&self.tile_size){return Err("tile_size must be 32..2048".into())}Ok(())}}
pub struct Input<'a>{pub image:Image<'a>,pub layer:&'a Layer,pub local_frame:u64,pub group:&'a [ColorLayer]}
#[derive(Clone,Copy,Debug)]pub struct Region{pub x:usize,pub y:usize,pub w:usize,pub h:usize,pub ox:usize,pub oy:usize,pub tw:usize,pub th:usize}
pub fn regions(w:usize,h:usize,t:usize,halo:usize)->impl Iterator<Item=Region>{(0..h).step_by(t).flat_map(move|y|(0..w).step_by(t).map(move|x|{let rw=t.min(w-x);let rh=t.min(h-y);let ox=x.saturating_sub(halo);let oy=y.saturating_sub(halo);Region{x,y,w:rw,h:rh,ox,oy,tw:(x+rw+halo).min(w)-ox,th:(y+rh+halo).min(h)-oy}}))}
pub fn halo(style:&Style)->usize{style.scene_program.as_ref().map_or(0,|p|p.halo())+style.blur.ceil() as usize+(if style.sharpen>0.{1}else{0})+if style.spatial.enabled(){style.spatial.radius}else{0}}
/// Peak of owned tile buffers (GPU staging conservatively included) plus packed
/// full output. The CPU tile canvas is 16 B/px; its scratch twin (another
/// 16 B/px) exists only when blur/sharpen/spatial-grade actually run.
pub fn bytes(w:usize,h:usize,t:usize,halo:usize,provider:Provider,scratch:bool)->u64{let pixels=(t+2*halo).min(w)as u64*(t+2*halo).min(h)as u64;w as u64*h as u64*6+pixels*if provider==Provider::Cpu{16+if scratch{16}else{0}}else{192}}
/// Extra transient for scene/spatial programs. `t` bounds the canvas the
/// scene program runs on (tile, or full frame for the non-tiled engine, whose
/// detail pass really allocates per canvas pixel). `spatial_t` bounds the
/// graphic overlay tile: spatial titles are always rasterized per ROI tile
/// (64px resident/full-frame, render tile when tiled), never full-frame, so
/// they charge 48 B/px of tile (accumulator + raster + f64 depth + margin)
/// plus 2 MiB per title mesh.
pub(crate) fn scene_extra(w:usize,h:usize,t:usize,spatial_t:usize,style:&Style)->u64{let halo=halo(style);let a=(t+2*halo).min(w)as u64;let b=(t+2*halo).min(h)as u64;let color=if style.scene_program.as_ref().is_some_and(|p|p.halo()>0){(a+1)*(b+1)*100}else{0};let sa=(spatial_t+2*halo).min(w)as u64;let sb=(spatial_t+2*halo).min(h)as u64;let spatial=if style.spatial_titles.is_empty(){0}else{sa*sb*48+style.spatial_titles.len()as u64*2*1024*1024};let escenas:u64=style.escenas3d.iter().map(|e|{let ss=e.muestras as u64;sa*sb*ss*ss*24+(e.res_sombra as u64).pow(2)*4+8*1024*1024}).sum();color+spatial+escenas}
fn image<'a>(i:&Input<'a>)->Image<'a>{Image{raw:i.image.raw,width:i.image.width,height:i.image.height,transfer:i.image.transfer}}
pub fn render(w:usize,h:usize,t:usize,inputs:&[Input<'_>],style:&Style,lut:Option<&Lut3d>,frame:u64,backend:&mut Backend,display:bool,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()> {
 let stride=if display{3}else{6};out.resize(w.checked_mul(h).and_then(|n|n.checked_mul(stride)).ok_or("output size overflow")?,0);
 let max_w=(t+2*halo(style)).min(w);let max_h=(t+2*halo(style)).min(h);let mut canvas=Canvas::new(max_w,max_h)?;let mut source=if backend.enabled(){Canvas::new(max_w,max_h)?}else{Canvas::new(1,1)?};

 let simple=style.graph.is_none()&&!style.vignette&&style.blur==0.&&style.sharpen==0.&&!style.spatial.enabled()&&style.grade.is_none()&&lut.is_none()&&style.color_layers.iter().all(|l|{let mut neutral=l.look.clone();neutral.exposure_ev=0.;neutral==crate::looks::Look::default()&&l.pro.is_none()&&l.mask.is_none()&&l.qualifier.is_none()});
 let motion=crate::graphic_matte::Prepared::with_spatial(&style.motion,&style.graphic_mattes,&style.spatial_titles,&style.escenas3d,frame,w,h)?;
 let scene=style.scene_program.as_ref().map(|p|p.prepare(frame)).transpose()?;
 for r in regions(w,h,t,halo(style)){let(mut gpu_vignette,mut gpu_grade,mut gpu_lut)=(false,false,false);if cancel(){return Err("frame request cancelled".into())}canvas.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
 if backend.enabled()&&!inputs.is_empty(){let result=(||->Result<()>{backend.resident_begin(&canvas.pixels)?;for i in inputs{if cancel(){return Err("frame request cancelled".into())}let mut layer=i.layer.clone();layer.blend=crate::compositor::Blend::Normal;source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);source.pixels.fill(Default::default());source.layer_group(image(i),&layer,i.local_frame,i.group);backend.resident_push_gamma(&source.pixels,i.layer.blend,i.layer.optics.gamma)?;}if style.vignette&&style.blur==0.&&style.sharpen==0.&&!style.spatial.enabled(){backend.resident_vignette([r.tw as u32,r.ox as u32,r.oy as u32,w as u32,h as u32])?;gpu_vignette=true;}if style.grade.is_none()&&style.blur==0.&&style.sharpen==0.&&!style.spatial.enabled(){if let Some(l)=lut{gpu_lut=backend.resident_lut(l)?;}}if simple{for l in &style.color_layers{if l.enabled&&frame>=l.start_frame&&l.end_frame.is_none_or(|e|frame<e)&&l.look.exposure_ev!=0.{let amount=crate::compositor::animated(&l.strength_keys,frame-l.start_frame,l.strength);if amount>0.{backend.resident_exposure(2f32.powf(l.look.exposure_ev),amount)?;}}}gpu_grade=true;}backend.resident_finish(&mut canvas.pixels)})();if let Err(e)=result{if cancel(){return Err(e)}backend.abandon(e)?;gpu_vignette=false;gpu_grade=false;gpu_lut=false;canvas.clear();for i in inputs{canvas.layer_group(image(i),i.layer,i.local_frame,i.group);}}}else{for i in inputs{if cancel(){return Err("frame request cancelled".into())}canvas.layer_group(image(i),i.layer,i.local_frame,i.group);}}

 canvas.effects_remaining(style,if gpu_lut{None}else{lut},frame,gpu_vignette,gpu_grade);if let Some(p)=&scene{apply_scene_backend(&mut canvas,p,style,backend,1.)?;}canvas.motion_matted(&motion,cancel)?;for y in 0..r.h{for x in 0..r.w{let p=canvas.pixels[(r.y-r.oy+y)*r.tw+r.x-r.ox+x];let o=((r.y+y)*w+r.x+x)*stride;for c in 0..3{if display{out[o+c]=(encode_srgb(p.rgb[c])*255.).round() as u8}else{out[o+2*c..o+2*c+2].copy_from_slice(&((encode709(p.rgb[c])*65535.).round() as u16).to_le_bytes())}}}}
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
 let HdrWorkspace{canvas,source}=workspace;let motion=crate::graphic_matte::Prepared::with_spatial(&style.motion,&style.graphic_mattes,&style.spatial_titles,&style.escenas3d,frame,w,h)?;let scene=style.scene_program.as_ref().map(|p|p.prepare_gamut(frame,douno_color::craft_full::Gamut::Bt2020)).transpose()?;
 for r in regions(w,h,t,halo(style)){if cancel(){return Err("HDR cancelled".into())}canvas.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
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
 if let Some(p)=&scene{apply_scene_backend(canvas,p,style,backend,(cfg.white_nits/10000.)as f32)?;}
 let spatial=motion.spatial_region(r.x,r.y,r.w,r.h,w,h,cancel)?;let escena=motion.escena_region(r.x,r.y,r.w,r.h,cancel)?;let graphics=motion.intersects(r.ox,r.oy,r.tw,r.th,w,h)||!spatial.is_empty()||!escena.is_empty();
 for y in 0..r.h{for x in 0..r.w{let mut p=canvas.pixels[(r.y-r.oy+y)*r.tw+r.x-r.ox+x];if graphics{let e=escena.get(y*r.w+x).copied().unwrap_or_default();let q=motion.pixel(r.x+x,r.y+y,w,h,[e.rgb[0],e.rgb[1],e.rgb[2],e.a]);let base=crate::compositor::Pixel{rgb:[q[0],q[1],q[2]],a:q[3]};let overlay=spatial.get(y*r.w+x).map_or(base,|s|s.over(base,crate::compositor::Blend::Normal));let q=[overlay.rgb[0],overlay.rgb[1],overlay.rgb[2],overlay.a];let g=crate::compositor::Pixel{rgb:crate::hdr_pipeline::graphic([q[0],q[1],q[2]],cfg.white_nits),a:q[3]};p=g.over(p,crate::compositor::Blend::Normal);}let o=((r.y+y)*w+r.x+x)*stride;
 if packed{out[o..o+4].copy_from_slice(&crate::hdr_pipeline::pq10_word(p.rgb,cfg).to_le_bytes());}else if linear{for c in 0..3{out[o+4*c..o+4*c+4].copy_from_slice(&p.rgb[c].to_le_bytes());}}else if display{out[o..o+3].copy_from_slice(&crate::hdr_pipeline::proof_rgb(p.rgb,cfg));}else{let v=crate::hdr_pipeline::pq_rgb(p.rgb,cfg);for c in 0..3{out[o+2*c..o+2*c+2].copy_from_slice(&v[c].to_le_bytes());}}
 }}
 }Ok(())
}

/// A native GPU consumer takes already transformed premultiplied FP32 tiles.
/// No frame readback or packing occurs in the compositor on this route.
/// Candidate uses the already verified timeline source/index, not an inferred CFR clock.
pub struct NativeCandidate<'a>{pub clip_id:u64,pub path:&'a std::path::Path,pub sha:&'a str,pub index:&'a douno_media_io::vfr::Index,pub bits:u8,pub signal:u32,pub full:bool,pub chroma:u8}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct NativeLayer{pub clip_id:u64,pub ordinal:usize,pub params:[f32;14]}
impl NativeLayer{
 pub(crate) fn from_layer(clip_id:u64,ordinal:usize,l:&Layer,frame:u64)->Option<Self>{
  use crate::compositor::{animated,Shape,Blend};
  if !l.paths.is_empty()||l.stabilization.is_some()||!l.optics.neutral()||l.camera_matrix.is_some()||l.color_program.is_some()||l.projective.is_some()||l.chroma.is_some()||l.roto.is_some()||l.raster_mask.is_some()||l.temporal_mask.is_some()||l.contour_mask.is_some()||l.graph.is_some()||!l.color_layers.is_empty()||l.brightness!=0.||l.saturation!=1.||!matches!(l.blend,Blend::Normal){return None}
  let mut mask=[0.,0.,0.,1.,1.,0.,0.];
  if let Some(m)=&l.mask{let center=crate::tracking::center(&l.mask_keys,frame,m.center);mask=[match m.shape{Shape::Rectangle=>1.,Shape::Ellipse=>2.},center[0],center[1],m.size[0],m.size[1],m.feather,if m.invert{1.}else{0.}];}
  let params=[animated(&l.zoom_keys,frame.saturating_add(l.key_offsets[2]),l.zoom).clamp(0.05,8.),animated(&l.x_keys,frame.saturating_add(l.key_offsets[0]),l.position[0]),animated(&l.y_keys,frame.saturating_add(l.key_offsets[1]),l.position[1]),animated(&l.rotation_keys,frame.saturating_add(l.key_offsets[3]),l.rotation_deg).to_radians(),animated(&l.opacity_keys,frame.saturating_add(l.key_offsets[4]),l.opacity).clamp(0.,1.),2f32.powf(l.exposure_ev),if l.flip{1.}else{0.},mask[0],mask[1],mask[2],mask[3],mask[4],mask[5],mask[6]];
  (params.iter().all(|v|v.is_finite())&&(0.05..=8.).contains(&params[0])&&params[1].abs()<=4.&&params[2].abs()<=4.&&params[3].abs()<=64.&&(0.0..=1.).contains(&params[4])&&(0.0625..=16.).contains(&params[5])&&params[8].abs()<=2.&&params[9].abs()<=2.&&(0.001..=4.).contains(&params[10])&&(0.001..=4.).contains(&params[11])&&(0.0..=1.).contains(&params[12])).then_some(Self{clip_id,ordinal,params})
 }
}
pub trait HdrSurfaceSink{
 fn begin_native_frame(&mut self,_active:&[u64])->Result<()>{Ok(())}
 /// Default sink keeps exact existing CPU layer semantics.
 fn prepare_native(&mut self,_source:&NativeCandidate<'_>,_layer:&NativeLayer)->Result<bool>{Ok(false)}
 fn native_layer(&mut self,_layer:&NativeLayer)->Result<()>{Err("native layer not supported by sink".into())}
 fn begin_tile(&mut self,r:Region)->Result<()>;
 fn layer(&mut self,pixels:&[crate::compositor::Pixel])->Result<()>;
 fn supports_scene_passes(&self)->bool{false}
 fn scene_pass(&mut self,_pass:&crate::scene_program::GpuPass,_scale:f32)->Result<()>{Err("Resident sink does not support scene programs".into())}
 fn end_tile(&mut self)->Result<()>;
}
pub(crate) fn stream_hdr_surface(w:usize,h:usize,t:usize,inputs:&[Input<'_>],style:&Style,frame:u64,cfg:&crate::hdr_delivery::Settings,bands:&[HdrBand<'_>],transform:Option<&crate::hdr_pipeline::BrowserTransform>,hlg:&[bool],workspace:&mut HdrWorkspace,sink:&mut dyn HdrSurfaceSink,native:&[Option<NativeLayer>],cancel:&dyn Fn()->bool)->Result<()>{
 if native.len()!=inputs.len()||hlg.len()!=inputs.len()||bands.iter().any(|b|b.position>inputs.len()||b.rgba.len()!=w*h*4)||bands.windows(2).any(|b|b[0].position>b[1].position)||!bands.is_empty()&&transform.is_none(){return Err("HDR source/band identity mismatch".into())}
 let scene=style.scene_program.as_ref().map(|p|p.prepare_gamut(frame,douno_color::craft_full::Gamut::Bt2020)).transpose()?;
 let passes=if let Some(p)=&scene{let v=p.resident_passes().ok_or("Scene operations need CPU reference; resident HDR cannot omit them")?;if !v.is_empty()&&!sink.supports_scene_passes(){return Err("Resident HDR sink does not support CE2 passes".into())}v}else{&[]};
 let source=&mut workspace.canvas;let motion=crate::graphic_matte::Prepared::with_spatial(&style.motion,&style.graphic_mattes,&style.spatial_titles,&style.escenas3d,frame,w,h)?;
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
   if let Some(n)=&native[pos]{sink.native_layer(n)?;continue}
   source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);source.pixels.fill(Default::default());
   if hlg[pos]{source.layer_group_transform(image(i),i.layer,i.local_frame,i.group,crate::hdr_pipeline::hlg_display)}else{source.layer_group(image(i),i.layer,i.local_frame,i.group)}
   if source.pixels.iter().any(|p|p.a>0.){sink.layer(&source.pixels)?;}
  }
  for pass in passes{sink.scene_pass(pass,(cfg.white_nits/10000.)as f32)?;}
  let spatial=motion.spatial_region(r.x,r.y,r.w,r.h,w,h,cancel)?;let escena=motion.escena_region(r.x,r.y,r.w,r.h,cancel)?;if motion.intersects(r.ox,r.oy,r.tw,r.th,w,h)||!spatial.is_empty()||!escena.is_empty(){
   source.reset_region(w,h,r.ox,r.oy,r.tw,r.th);
   for y in 0..r.h{for x in 0..r.w{let e=escena.get(y*r.w+x).copied().unwrap_or_default();let q=motion.pixel(r.x+x,r.y+y,w,h,[e.rgb[0],e.rgb[1],e.rgb[2],e.a]);let base=crate::compositor::Pixel{rgb:[q[0],q[1],q[2]],a:q[3]};let overlay=spatial.get(y*r.w+x).map_or(base,|s|s.over(base,crate::compositor::Blend::Normal));let q=[overlay.rgb[0],overlay.rgb[1],overlay.rgb[2],overlay.a];source.pixels[y*r.tw+x]=crate::compositor::Pixel{rgb:crate::hdr_pipeline::graphic([q[0],q[1],q[2]],cfg.white_nits),a:q[3]};}}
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
  stream_hdr_surface(w,h,t,&[input],&style,18,&cfg,&[],None,&[false],&mut ws,&mut reference,&[None],&||false).unwrap();
  let input=Input{image:Image{raw:&raw,width:w,height:h,transfer:&tab},layer:&layer,local_frame:0,group:&[]};
  render_hdr_bands(w,h,t,&[input],&style,18,&cfg,false,false,true,&[],None,&[false],&mut Backend::cpu(),&mut ws,&mut packed,&||false).unwrap();
  assert_eq!(reference.out,packed);
 }
}

#[cfg(test)]mod native_layer_tests{
 use super::*;
 struct Ordered(Vec<u64>);
 impl HdrSurfaceSink for Ordered{
  fn begin_tile(&mut self,_:Region)->Result<()>{Ok(())}
  fn layer(&mut self,_:&[crate::compositor::Pixel])->Result<()>{self.0.push(0);Ok(())}
  fn native_layer(&mut self,l:&NativeLayer)->Result<()>{self.0.push(l.clip_id);Ok(())}
  fn end_tile(&mut self)->Result<()>{Ok(())}
 }
 #[test]fn hybrid_sink_preserves_interleaved_order(){
  let(w,h)=(8,6);let cfg=crate::hdr_delivery::Settings::default();let style=Style::default();let raw=vec![255u8;w*h*8];let tab=crate::hdr_pipeline::tables(&cfg).0;let layer=Layer::default();
  let inputs:Vec<_>=(0..3).map(|i|Input{image:Image{raw:if i==1{&raw}else{&[]},width:w,height:h,transfer:&tab},layer:&layer,local_frame:0,group:&[]}).collect();
  let native=[NativeLayer::from_layer(11,0,&layer,0),None,NativeLayer::from_layer(12,0,&layer,0)];
  let mut ws=HdrWorkspace::new(w,h,32,false).unwrap();let mut out=Ordered(vec![]);
  stream_hdr_surface(w,h,32,&inputs,&style,0,&cfg,&[],None,&[false;3],&mut ws,&mut out,&native,&||false).unwrap();assert_eq!(out.0,[11,0,12]);
 }
 #[test]fn native_geometry_and_effect_admission(){
  let l=Layer{opacity:0.5,zoom:2.,position:[0.25,-0.25],rotation_deg:90.,flip:true,exposure_ev:1.,mask:Some(crate::compositor::Mask{shape:crate::compositor::Shape::Ellipse,center:[0.5,0.5],size:[1.,1.],feather:0.2,invert:true}),..Default::default()};
  let n=NativeLayer::from_layer(7,11,&l,0).unwrap();assert_eq!(n.clip_id,7);assert_eq!(n.ordinal,11);assert_eq!(n.params[0],2.);assert_eq!(n.params[4],0.5);assert_eq!(n.params[5],2.);assert_eq!(n.params[7],2.);assert_eq!(n.params[13],1.);
  let l=Layer{blend:crate::compositor::Blend::Multiply,..l};assert!(NativeLayer::from_layer(7,11,&l,0).is_none());
 }
}


pub(crate) fn apply_interactive_scene(canvas:&mut Canvas,p:&crate::scene_program::Prepared,backend:&mut Backend)->Result<()>{apply_scene_backend(canvas,p,&Style::default(),backend,1.)}
fn apply_scene_backend(canvas:&mut Canvas,p:&crate::scene_program::Prepared,_style:&Style,backend:&mut Backend,scale:f32)->Result<()>{
 use crate::scene_program::GpuPass;
 if backend.enabled(){
  if let Some(passes)=&p.gpu_passes{
   if passes.is_empty(){return Ok(())}
   let mut max=0f64;let mut supported=true;
   for px in &canvas.pixels{if px.a!=1.||px.rgb.iter().any(|v|!v.is_finite()){supported=false;break}for v in px.rgb{max=max.max((v as f64).abs()/scale as f64);}}
   for pass in passes{match pass{
    GpuPass::Affine{data}=>{let mut bound=0f64;for row in &data[..3]{bound=bound.max(row[..3].iter().map(|v|(*v as f64).abs()).sum::<f64>()*max+(row[3]as f64).abs());}max=max.max(bound);},
    GpuPass::Exposure(g,_)=>max*=(*g as f64).max(1.),
    GpuPass::Curve{data,axis,..}=>{
     let mut bound=0f64;for pair in data[1..].chunks_exact(2){let b=pair[0];let c=pair[1];let h=(b[1]-b[0])as f64;let edge=(c[1]as f64).abs().max((c[1]as f64+2.*c[2]as f64+3.*c[3]as f64).abs())/h;
      bound=bound.max(c.iter().map(|v|(*v as f64).abs()).sum::<f64>()).max((b[2]as f64).abs().max((b[3]as f64).abs())+edge*(max+(b[0]as f64).abs().max((b[1]as f64).abs())));
     }max=if *axis==4{max*2.+bound}else{max.max(bound)};
    }
   }if max>1024.{supported=false;break}}
   if supported{
    let result=(||->Result<()>{backend.resident_begin(&canvas.pixels)?;for pass in passes{match pass{GpuPass::Affine{data}=>backend.resident_affine(data,scale,[canvas.w as u32,canvas.ox as u32,canvas.oy as u32,canvas.full_w as u32,canvas.full_h as u32])?,GpuPass::Exposure(g,s)=>backend.resident_open_exposure(*g,*s)?,GpuPass::Curve{data,axis,strength,extra}=>backend.resident_open_curve(data,*axis,*strength,scale,*extra)?}}backend.resident_finish(&mut canvas.pixels)})();
    match result{Ok(())=>return Ok(()),Err(e)=>backend.abandon(e)?}
   }else if backend.strict(){return Err("CE2 curve/exposure tile exceeds strict GPU admission".into())}
  }else if backend.strict(){return Err("CE2 program requires CPU reference".into())}
 }
 canvas.apply_scene_scaled(p,scale)
}
