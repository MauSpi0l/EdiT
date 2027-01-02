//! CPU reference compositor. Straight source RGB is decoded to light, then premultiplied.
use douno_core::Result;
use douno_color::{PreviewGrade,Transfer,advanced::Lut3d};
use serde::{Deserialize,Serialize};
use crate::looks::{self,ColorLayer};
use std::{collections::BTreeMap,path::PathBuf};

#[derive(Clone,Copy,Debug,Default,PartialEq)]
pub struct Pixel {pub rgb:[f32;3],pub a:f32}
impl Pixel {
 pub fn from_straight(rgb:[f32;3],a:f32)->Self{Self{rgb:rgb.map(|v|v*a),a}}
 pub fn mix(self,b:Self,t:f32)->Self{Self{rgb:std::array::from_fn(|i|self.rgb[i]+(b.rgb[i]-self.rgb[i])*t),a:self.a+(b.a-self.a)*t}}
 pub fn straight(self)->[f32;3]{if self.a>1e-8{self.rgb.map(|v|v/self.a)}else{[0.;3]}}
 pub fn opacity(self,a:f32)->Self{Self{rgb:self.rgb.map(|v|v*a),a:self.a*a}}
 pub fn over(self,b:Self,mode:Blend)->Self{
  if self.a<=0.{return b}if matches!(mode,Blend::Normal){return Self{rgb:std::array::from_fn(|i|self.rgb[i]+b.rgb[i]*(1.-self.a)),a:self.a+b.a*(1.-self.a)}}let s=self.straight();let d=b.straight();let values=crate::layer_fx::blend(mode,s,d);let rgb=std::array::from_fn(|i|{let blend=values[i];(1.-b.a)*self.rgb[i]+(1.-self.a)*b.rgb[i]+self.a*b.a*blend});Self{rgb,a:self.a+b.a*(1.-self.a)}
 }
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Blend {#[default] Normal,Multiply,Screen,Overlay,Add,Difference,Darken,Lighten,Hue,Saturation,Color,Luminosity}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Shape{Rectangle,Ellipse}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Mask{pub shape:Shape,pub center:[f32;2],pub size:[f32;2],pub feather:f32,#[serde(default)]pub invert:bool}
impl Mask {
 pub(crate) fn validate(&self)->bool{self.center.iter().all(|v|v.is_finite()&&v.abs()<=2.)&&self.size.iter().all(|v|v.is_finite()&&(0.001..=4.).contains(v))&&self.feather.is_finite()&&(0.0..=1.).contains(&self.feather)}
 pub fn coverage(&self,u:f32,v:f32)->f32{let x=(u-self.center[0])*2./self.size[0];let y=(v-self.center[1])*2./self.size[1];let d=match self.shape{Shape::Rectangle=>x.abs().max(y.abs()),Shape::Ellipse=>(x*x+y*y).sqrt()};let a=if self.feather==0.{if d<=1.{1.}else{0.}}else{let t=((1.-d)/self.feather).clamp(0.,1.);t*t*(3.-2.*t)};if self.invert{1.-a}else{a}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Ease{Linear,Smooth,Hold,Bezier([u32;4]),Bounce,Elastic}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
pub struct Key{pub frame:u64,pub value:f32,pub ease:Ease}
pub(crate) fn keys_valid(keys:&[Key],lo:f32,hi:f32)->bool{keys.len()<=4096&&keys.windows(2).all(|w|w[0].frame<w[1].frame)&&keys.iter().all(|k|!matches!(k.ease,Ease::Bezier(p) if p.iter().any(|&v|v>1000000))&&k.value.is_finite()&&(lo..=hi).contains(&k.value))}
pub fn animated(keys:&[Key],frame:u64,default:f32)->f32{if keys.is_empty(){return default}let i=keys.partition_point(|k|k.frame<=frame);if i==0{return keys[0].value}if i==keys.len(){return keys[i-1].value}let(a,b)=(keys[i-1],keys[i]);let t=(frame-a.frame)as f32/(b.frame-a.frame)as f32;let t=crate::layer_fx::progress(a.ease,t);a.value+(b.value-a.value)*t}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(default)]
pub struct Layer{#[serde(default,skip_serializing_if="Vec::is_empty")]pub stack:Vec<crate::clip_fx::Fx>,#[serde(skip_serializing_if="Vec::is_empty")]pub paths:Vec<crate::layer_fx::PathMask>,#[serde(skip_serializing_if="Option::is_none")]pub stabilization:Option<crate::layer_fx::Stabilizer>,#[serde(skip_serializing_if="crate::layer_fx::zero_offsets")]pub key_offsets:[u64;5],#[serde(skip_serializing_if="crate::layer_fx::Optics::neutral")]pub optics:crate::layer_fx::Optics,#[serde(skip)]pub camera_matrix:Option<[[f32;3];3]>,#[serde(skip_serializing_if="Option::is_none")]pub color_program:Option<crate::color_program::Compiled>,#[serde(skip_serializing_if="Option::is_none")]pub projective:Option<crate::projective_placement::TemporalQuad>,#[serde(default,skip_serializing_if="Option::is_none")]pub keyer:Option<crate::keying::Keyer>,#[serde(default,skip_serializing_if="Option::is_none")]pub feather_mask:Option<crate::mask_fx::FeatherMask>,#[serde(default,skip_serializing_if="Option::is_none")]pub tracked_mask:Option<crate::tracked_mask::TrackedMask>,pub chroma:Option<crate::vfx::Chroma>,pub roto:Option<crate::vfx::Roto>,pub raster_mask:Option<crate::raster_mask::RasterMask>,pub temporal_mask:Option<crate::raster_mask::TemporalMask>,pub contour_mask:Option<crate::raster_mask::ContourMask>,pub graph:Option<crate::graph::Graph>,pub mask_keys:Vec<crate::tracking::MaskKey>,pub color_layers:Vec<ColorLayer>,pub opacity:f32,pub blend:Blend,pub brightness:f32,pub exposure_ev:f32,pub saturation:f32,pub zoom:f32,pub flip:bool,pub position:[f32;2],pub rotation_deg:f32,pub mask:Option<Mask>,pub opacity_keys:Vec<Key>,pub zoom_keys:Vec<Key>,pub x_keys:Vec<Key>,pub y_keys:Vec<Key>,pub rotation_keys:Vec<Key>}
impl Default for Layer{fn default()->Self{Self{stack:vec![],paths:vec![],stabilization:None,key_offsets:[0;5],optics:Default::default(),camera_matrix:None,color_program:None,projective:None,keyer:None,feather_mask:None,tracked_mask:None,chroma:None,roto:None,raster_mask:None,temporal_mask:None,contour_mask:None,graph:None,mask_keys:vec![],color_layers:vec![],opacity:1.,blend:Blend::Normal,brightness:0.,exposure_ev:0.,saturation:1.,zoom:1.,flip:false,position:[0.;2],rotation_deg:0.,mask:None,opacity_keys:vec![],zoom_keys:vec![],x_keys:vec![],y_keys:vec![],rotation_keys:vec![]}}}
impl Layer{fn validate(&self)->bool{crate::clip_fx::valid_stack(&self.stack)&&(!self.stack.iter().any(|f|f.active())||(matches!(self.blend,Blend::Normal)&&!self.optics.gamma))&&self.paths.len()<=4&&self.paths.iter().all(|m|m.valid())&&self.stabilization.as_ref().is_none_or(|s|s.valid()&&self.projective.is_none())&&self.optics.valid()&&self.color_program.as_ref().is_none_or(|p|p.valid())&&self.projective.as_ref().is_none_or(|q|q.valid()&&self.optics.neutral()&&self.zoom==1.&&self.position==[0.;2]&&self.rotation_deg==0.&&!self.flip&&self.zoom_keys.is_empty()&&self.x_keys.is_empty()&&self.y_keys.is_empty()&&self.rotation_keys.is_empty())&&self.keyer.as_ref().is_none_or(|v|v.valid())&&self.feather_mask.as_ref().is_none_or(|v|v.valid())&&self.tracked_mask.as_ref().is_none_or(|v|v.valid()&&self.feather_mask.is_none()&&self.roto.is_none()&&self.raster_mask.is_none()&&self.temporal_mask.is_none()&&self.contour_mask.is_none())&&self.chroma.as_ref().is_none_or(|v|v.valid())&&self.roto.as_ref().is_none_or(|v|v.valid())&&self.raster_mask.as_ref().is_none_or(|v|v.valid())&&self.temporal_mask.as_ref().is_none_or(|m|m.valid()&&self.raster_mask.is_none()&&self.roto.is_none()&&self.contour_mask.is_none())&&self.contour_mask.as_ref().is_none_or(|v|v.prepare().is_some())&&self.graph.as_ref().is_none_or(|g|g.validate().is_ok())&&crate::tracking::valid(&self.mask_keys)&&(self.mask_keys.is_empty()||self.mask.is_some())&&looks::validate_stack(&self.color_layers).is_ok()&&self.opacity.is_finite()&&(0.0..=1.).contains(&self.opacity)&&self.brightness.is_finite()&&(-1.0..=1.).contains(&self.brightness)&&self.exposure_ev.is_finite()&&(-4.0..=4.).contains(&self.exposure_ev)&&self.saturation.is_finite()&&(0.0..=4.).contains(&self.saturation)&&self.zoom.is_finite()&&(0.05..=8.).contains(&self.zoom)&&self.position.iter().all(|v|v.is_finite()&&v.abs()<=4.)&&self.rotation_deg.is_finite()&&self.rotation_deg.abs()<=3600.&&self.mask.as_ref().is_none_or(Mask::validate)&&keys_valid(&self.opacity_keys,0.,1.)&&keys_valid(&self.zoom_keys,0.05,8.)&&keys_valid(&self.x_keys,-4.,4.)&&keys_valid(&self.y_keys,-4.,4.)&&keys_valid(&self.rotation_keys,-3600.,3600.)}}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(default)]
pub struct Spatial{pub radius:usize,pub detail:f32,pub bloom:f32,pub halation:f32,pub threshold:f32}
impl Default for Spatial{fn default()->Self{Self{radius:12,detail:0.,bloom:0.,halation:0.,threshold:0.65}}}
impl Spatial{pub fn enabled(&self)->bool{self.detail!=0.||self.bloom>0.||self.halation>0.}fn valid(&self)->bool{(1..=64).contains(&self.radius)&&(-1.0..=2.).contains(&self.detail)&&(0.0..=1.).contains(&self.bloom)&&(0.0..=1.).contains(&self.halation)&&(0.0..=1.).contains(&self.threshold)}}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]#[serde(default)]
pub struct Style{#[serde(skip_serializing_if="Vec::is_empty")]pub bridges:Vec<crate::dissolve::Bridge>,#[serde(skip_serializing_if="Option::is_none")]pub scene_program:Option<crate::scene_program::SceneProgram>,pub motion:douno_motion_graphics::Scene,#[serde(skip_serializing_if="Vec::is_empty")]pub graphic_mattes:Vec<crate::graphic_matte::GraphicMatte>,#[serde(skip_serializing_if="Vec::is_empty")]pub spatial_titles:Vec<crate::spatial_title::Title>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub escenas3d:Vec<crate::scene3d::Escena>,pub retime:BTreeMap<u64,crate::retime::Ramp>,pub graph:Option<crate::graph::Graph>,pub audio:crate::mastering::Settings,pub optical:crate::hdr::Optical,pub spatial:Spatial,pub render:crate::tiles::RenderOptions,pub groups:BTreeMap<String,Vec<ColorLayer>>,pub clip_groups:BTreeMap<u64,String>,pub color_layers:Vec<ColorLayer>,pub layers:BTreeMap<u64,Layer>,pub blur:f32,pub vignette:bool,pub sharpen:f32,pub grain:u8,pub lut_cube:Option<PathBuf>,pub grade:Option<PreviewGrade>,#[serde(default,skip_serializing_if="Option::is_none")]pub pipeline_color:Option<crate::pipeline_color::PipelineColorRender>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub plugins_wasm:Vec<crate::capas_secuencia::CapaPluginWasm>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub capas_splats:Vec<crate::capas_secuencia::CapaSplats>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub composiciones:Vec<crate::espacial_fase4::ComposicionEspacial>}
impl Style{/// The second full-frame Canvas buffer is only touched by these effects;
 /// without them it is never allocated and must not be charged to the budget.
 pub(crate) fn needs_scratch(&self)->bool{self.blur>0.||self.sharpen>0.||self.spatial.enabled()}
 /// Etapas finales de cuadro completo (pipeline de color temporal/
 /// bilateral, plugin WASM por bandas, splats con cámara del cuadro):
 /// el Engine las ejecuta sobre el lienzo entero, sin costuras de
 /// tile, igual en preview/proof/entrega SDR.
 pub fn needs_full_frame(&self)->bool{self.pipeline_color.is_some()||!self.plugins_wasm.is_empty()||!self.capas_splats.is_empty()||!self.composiciones.is_empty()}
 pub fn validate(&self)->Result<()> {if let Some(p)=&self.pipeline_color{p.validate()?;}if self.plugins_wasm.len()>8{return Err("presupuesto de plugins WASM: 8".into())}for c in &self.plugins_wasm{c.validate()?;}if self.capas_splats.len()>8{return Err("presupuesto de capas de splats: 8".into())}for c in &self.capas_splats{c.validate()?;}if self.composiciones.len()>8{return Err("presupuesto de composiciones espaciales: 8".into())}for c in &self.composiciones{c.validate()?;}if self.escenas3d.len()>8{return Err("presupuesto de escenas 3D: 8".into())}for e in &self.escenas3d{e.validar()?;}if self.spatial_titles.len()>8||self.spatial_titles.iter().any(|t|!t.valid()||!self.motion.layers.iter().any(|l|l.id==t.id&&l.start==t.start&&l.end==t.end))||!crate::graphic_matte::valid(&self.graphic_mattes,&self.motion){return Err("invalid graphic matte binding".into())}if let Some(p)=&self.scene_program{let ready=p.prepare(0)?;if (self.render.provider==crate::tiles::Provider::Gpu&&ready.gpu_passes.is_none())||self.render.proxy_dir.is_some()||self.graph.is_some()||self.grade.is_some()||self.lut_cube.is_some()||!self.color_layers.is_empty()||!self.groups.is_empty()||self.spatial.enabled()||self.blur!=0.||self.sharpen!=0.||self.vignette||self.grain!=0||self.optical.grain!=0.||self.layers.values().any(|l|l.color_program.is_some()||l.graph.is_some()||!l.color_layers.is_empty()||l.chroma.is_some()||l.brightness!=0.||l.saturation!=1.||!matches!(l.blend,Blend::Normal)){return Err("CE2 requires supported provider and no legacy color operations".into())}}self.motion.validate().map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;for r in self.retime.values(){r.validate()?;}looks::validate_stack(&self.color_layers)?;if let Some(g)=&self.graph{g.validate()?;}self.audio.validate()?;self.optical.validate()?;self.render.validate()?;if !self.spatial.valid(){return Err("invalid spatial grade".into())}if self.groups.len()>256||self.clip_groups.values().any(|g|!self.groups.contains_key(g)){return Err("invalid shared color group".into())}for group in self.groups.values(){looks::validate_stack(group)?;}if self.layers.values().any(|l|!l.validate())||!self.blur.is_finite()||!(0.0..=10.).contains(&self.blur)||!self.sharpen.is_finite()||!(0.0..=2.).contains(&self.sharpen)||self.grain>20||self.grade.as_ref().is_some_and(|g|!g.validate()||g.input!=Transfer::Bt709){return Err("invalid linear style (Rec.709 grade required)".into())}Ok(())}}
pub fn encode709(v:f32)->f32{let x=v.clamp(0.,1.);if x<0.018{4.5*x}else{1.099*x.powf(0.45)-0.099}}
pub fn encode_srgb(v:f32)->f32{let x=v.clamp(0.,1.);if x<=0.0031308{12.92*x}else{1.055*x.powf(1./2.4)-0.055}}
 /// Exact same float-to-byte path as rgb8_display; destination is a contiguous ROI row.
 pub(crate) fn encode_display_pixels(pixels:&[Pixel],out:&mut [u8]){
  assert_eq!(out.len(),pixels.len()*3);
  for (p,dst) in pixels.iter().zip(out.chunks_exact_mut(3)){for (v,b) in p.rgb.into_iter().zip(dst.iter_mut()){*b=(encode_srgb(v)*255.).round()as u8;}}
 }

pub fn decode_srgb(v:f32)->f32{Transfer::Srgb.decode(v)}
pub fn bt709_table()->Vec<f32>{transfer_table(Transfer::Bt709)}
pub fn transfer_table(t:Transfer)->Vec<f32>{douno_color::authority::legacy_table(t)}
pub struct Image<'a>{pub raw:&'a [u8],pub width:usize,pub height:usize,pub transfer:&'a [f32]}
impl Image<'_>{fn pixel(&self,x:usize,y:usize)->Pixel{
 if self.width.checked_mul(self.height).and_then(|n|n.checked_mul(16))==Some(self.raw.len()){let i=(y*self.width+x)*16;let f=|j:usize|f32::from_le_bytes(self.raw[i+j*4..i+j*4+4].try_into().unwrap());return Pixel::from_straight([f(0),f(1),f(2)],f(3));}
 if self.width.checked_mul(self.height).and_then(|n|n.checked_mul(4))==Some(self.raw.len()){
  let i=(y*self.width+x)*4;let u=|j|self.raw[i+j]as usize*257;
  return Pixel::from_straight([self.transfer[u(0)],self.transfer[u(1)],self.transfer[u(2)]],self.raw[i+3]as f32/255.)
 }
 let i=(y*self.width+x)*8;let u=|j|u16::from_le_bytes([self.raw[i+j],self.raw[i+j+1]])as usize;Pixel::from_straight([self.transfer[u(0)],self.transfer[u(2)],self.transfer[u(4)]],u(6)as f32/65535.)}fn sample_transform(&self,u:f32,v:f32,transform:impl Fn(Pixel)->Pixel)->Pixel{if !(0.0..1.).contains(&u)||!(0.0..1.).contains(&v){return Pixel::default()}let x=(u*self.width as f32-0.5).clamp(0.,(self.width-1)as f32);let y=(v*self.height as f32-0.5).clamp(0.,(self.height-1)as f32);let a=x.floor()as usize;let b=y.floor()as usize;let c=(a+1).min(self.width-1);let d=(b+1).min(self.height-1);transform(self.pixel(a,b)).mix(transform(self.pixel(c,b)),x-a as f32).mix(transform(self.pixel(a,d)).mix(transform(self.pixel(c,d)),x-a as f32),y-b as f32)}}
/// One float buffer plus a lazily allocated scratch of the same size, used
/// only by blur/sharpen/spatial-grade. Alpha is composited against opaque black.
pub struct Canvas{pub w:usize,pub h:usize,pub(crate) full_w:usize,pub(crate) full_h:usize,pub(crate) ox:usize,pub(crate) oy:usize,pub(crate) pixels:Vec<Pixel>,scratch:Vec<Pixel>}
impl Canvas{
 pub fn new(w:usize,h:usize)->Result<Self>{Self::region(w,h,0,0,w,h)}
 pub(crate) fn region(full_w:usize,full_h:usize,ox:usize,oy:usize,w:usize,h:usize)->Result<Self>{if ox.checked_add(w).is_none_or(|v|v>full_w)||oy.checked_add(h).is_none_or(|v|v>full_h){return Err("region outside canvas".into())}let n=w.checked_mul(h).ok_or("canvas overflow")?;if w==0||h==0{return Err("empty canvas".into())}Ok(Self{w,h,full_w,full_h,ox,oy,pixels:vec![Pixel{rgb:[0.;3],a:1.};n],scratch:Vec::new()})}
 pub(crate) fn reset_region(&mut self,full_w:usize,full_h:usize,ox:usize,oy:usize,w:usize,h:usize){self.full_w=full_w;self.full_h=full_h;self.ox=ox;self.oy=oy;self.w=w;self.h=h;self.pixels.resize(w*h,Pixel::default());if !self.scratch.is_empty(){self.scratch.resize(w*h,Pixel::default());}self.clear();}
 pub(crate) fn ensure_scratch(&mut self){if self.scratch.len()!=self.pixels.len(){self.scratch.resize(self.pixels.len(),Pixel::default());}}
 /// Read-only linear premultiplied pixels for independent compositor qualification.
 pub fn linear_pixels(&self)->&[Pixel]{&self.pixels}
 pub fn clear(&mut self){self.pixels.fill(Pixel{rgb:[0.;3],a:1.})}
 pub fn layer(&mut self,image:Image<'_>,l:&Layer,frame:u64){self.layer_group(image,l,frame,&[])}
 pub(crate) fn layer_group(&mut self,image:Image<'_>,l:&Layer,frame:u64,group:&[ColorLayer]){self.layer_group_transform(image,l,frame,group,|p|p)}
    pub(crate) fn layer_group_transform(
        &mut self,
        image: Image<'_>,
        l: &Layer,
        frame: u64,
        group: &[ColorLayer],
        transform: impl Fn(Pixel) -> Pixel,
    ) {
        let a = animated(
            &l.opacity_keys,
            frame.saturating_add(l.key_offsets[4]),
            l.opacity,
        )
        .clamp(0., 1.);
        if a <= 0. {
            return;
        }
        let transform = |p: Pixel| {
            let p = transform(p);
            if let Some(m) = &l.camera_matrix {
                Pixel {
                    rgb: douno_color::craft_full::spaces::apply3(m, p.rgb),
                    a: p.a,
                }
            } else {
                p
            }
        };
        let projective = if let Some(q) = &l.projective {
            let Some(w) = q.at(frame) else { return };
            Some(w)
        } else {
            None
        };
        let roto = l.roto.as_ref().map(|r| (r, r.at(frame)));
        let raster_source = if let Some(t) = &l.temporal_mask {
            let Some(m) = t.at(frame) else { return };
            Some(m)
        } else {
            l.raster_mask.as_ref()
        };
        let raster = raster_source.and_then(|m| m.decode().map(|a| (m, a)));
        if raster_source.is_some() && raster.is_none() {
            return;
        }
        let contours = l.contour_mask.as_ref().and_then(|m| m.prepare());
        if l.contour_mask.is_some() && contours.is_none() {
            return;
        }
        // Keying nuevo: matte completo (choke/feather en píxeles de fuente)
        // calculado una vez por frame; el alfa se muestrea bilineal y el
        // despill actúa por píxel muestreado, también en el fleco opaco.
        let keyer_matte = l.keyer.as_ref().and_then(|k| {
            let rgb: Vec<[f32; 3]> = (0..image.width * image.height)
                .map(|i| image.pixel(i % image.width, i / image.width).straight())
                .collect();
            k.matte(&rgb, image.width, image.height).ok()
        });
        if l.keyer.is_some() && keyer_matte.is_none() {
            return;
        }
        let graph = l.graph.as_ref().map(|g| g.prepare(frame));
        let program = l.color_program.as_ref().map(|p| p.prepare(frame));
        let mut mask = l.mask.clone();
        if let Some(m) = &mut mask {
            m.center = crate::tracking::center(&l.mask_keys, frame, m.center);
        }
        let gain = 2f32.powf(l.exposure_ev);
        let mut colors = looks::active(group, frame);
        colors.extend(looks::active(&l.color_layers, frame));
        let z =
            animated(&l.zoom_keys, frame.saturating_add(l.key_offsets[2]), l.zoom).clamp(0.05, 8.);
        let [ax, ay] = l.optics.anchor.map(|v| v as f32 / 1e6);
        let matte = l.optics.matte.map(|m| m.prepare());
        let x = animated(
            &l.x_keys,
            frame.saturating_add(l.key_offsets[0]),
            l.position[0],
        );
        let y = animated(
            &l.y_keys,
            frame.saturating_add(l.key_offsets[1]),
            l.position[1],
        );
        let r = animated(
            &l.rotation_keys,
            frame.saturating_add(l.key_offsets[3]),
            l.rotation_deg,
        )
        .to_radians();
        let (s, c) = r.sin_cos();
        let fit = (self.full_w as f32 / image.width as f32)
            .min(self.full_h as f32 / image.height as f32)
            * z;
        let fw = image.width as f32 * fit;
        let fh = image.height as f32 * fit;
        let paths = l.paths.iter().map(|m| m.prepare(frame)).collect::<Vec<_>>();
        let correction = l.stabilization.as_ref().map(|s| {
            (
                s.offsets
                    .get(frame as usize)
                    .copied()
                    .unwrap_or([0; 2])
                    .map(|x| x as f32 / 1e6),
                1e6 / s.zoom_ppm as f32,
            )
        });
        if paths.is_empty()
            && correction.is_none()
            && l.optics.anchor == [500000; 2]
            && !l.optics.gamma && l.optics.matte.is_none() && l.optics.lens.is_none()
            && projective.is_none()
            && image.width == self.full_w
            && image.height == self.full_h
            && z == 1.
            && x == 0.
            && y == 0.
            && r == 0.
            && !l.flip
            && l.mask.is_none()
            && l.chroma.is_none()
            && l.keyer.is_none()
            && l.feather_mask.is_none()
            && l.tracked_mask.is_none()
            && l.roto.is_none()
            && raster_source.is_none()
            && l.contour_mask.is_none()
            && l.brightness == 0.
            && l.exposure_ev == 0.
            && l.saturation == 1.
            && colors.is_empty()
            && graph.is_none()
            && program.is_none()
        {
            for (i, d) in self.pixels.iter_mut().enumerate() {
                *d = transform(image.pixel(self.ox + i % self.w, self.oy + i / self.w))
                    .opacity(a)
                    .over(*d, l.blend);
            }
            return;
        }
        // Rotated source rectangle, clipped to the current tile including its halo.
        let cx = self.full_w as f32 * (0.5 + x);
        let cy = self.full_h as f32 * (0.5 + y);
        let [left, top, right, bottom] = if projective.is_some() {
            [0, 0, self.w, self.h]
        } else {
            let mx = cx + c * fw * (0.5 - ax) - s * fh * (0.5 - ay) - self.ox as f32;
            let my = cy + s * fw * (0.5 - ax) + c * fh * (0.5 - ay) - self.oy as f32;
            let rx = (c.abs() * fw + s.abs() * fh) * 0.5 + 1.;
            let ry = (s.abs() * fw + c.abs() * fh) * 0.5 + 1.;
            [
                (mx - rx) as usize,
                (my - ry) as usize,
                ((mx + rx).ceil() as usize).min(self.w),
                ((my + ry).ceil() as usize).min(self.h),
            ]
        };
        if left >= right || top >= bottom {
            return;
        }
        for row in top..bottom {
            let py = self.oy + row;
            let dy = py as f32 + 0.5 - cy;
            for (col, d) in self.pixels[row * self.w + left..row * self.w + right]
                .iter_mut()
                .enumerate()
            {
                let px = self.ox + left + col;
                let dx = px as f32 + 0.5 - cx;
                let (u, v) = if let Some(p) = &projective {
                    let Some([u, v]) = p.uv([
                        px as f64 / self.full_w as f64 + 0.5 / self.full_w as f64,
                        py as f64 / self.full_h as f64 + 0.5 / self.full_h as f64,
                    ]) else {
                        continue;
                    };
                    (u, v)
                } else {
                    ((c * dx + s * dy) / fw + ax, (-s * dx + c * dy) / fh + ay)
                };
                let u = if l.flip { 1. - u } else { u };
                let (u, v) = if let Some(([x, y], scale)) = correction {
                    if !(0.0..=1.).contains(&u) || !(0.0..=1.).contains(&v) {
                        continue;
                    }
                    ((u - 0.5) * scale + 0.5 + x, (v - 0.5) * scale + 0.5 + y)
                } else {
                    (u, v)
                };
                if l.optics.lens.is_some() && (!(0.0..1.).contains(&u) || !(0.0..1.).contains(&v)) {
                    continue;
                }
                let (su, sv, boost) = l.optics.lens.map_or((u, v, 1.), |lens| lens.map(u, v));
                let mut p = image.sample_transform(su, sv, &transform);
                if p.a == 0. {
                    continue;
                }
                let mut rgb = p.straight();
                if boost != 1. {
                    rgb = rgb.map(|x| x * boost);
                }
                if let Some(key) = &matte {
                    let (c, alpha) = key(rgb);
                    rgb = c;
                    p = Pixel::from_straight(rgb, p.a * alpha);
                }
                if let Some(k) = &l.chroma {
                    let (c, a) = k.apply(rgb);
                    rgb = c;
                    p = Pixel::from_straight(rgb, p.a * a);
                }
                if let (Some(k), Some(matte)) = (&l.keyer, &keyer_matte) {
                    let gx = (su * image.width as f32 - 0.5).clamp(0., (image.width - 1) as f32);
                    let gy = (sv * image.height as f32 - 0.5).clamp(0., (image.height - 1) as f32);
                    let (x0, y0) = (gx.floor() as usize, gy.floor() as usize);
                    let (x1, y1) = ((x0 + 1).min(image.width - 1), (y0 + 1).min(image.height - 1));
                    let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
                    let alpha = (matte[y0 * image.width + x0] * (1. - fx)
                        + matte[y0 * image.width + x1] * fx)
                        * (1. - fy)
                        + (matte[y1 * image.width + x0] * (1. - fx)
                            + matte[y1 * image.width + x1] * fx)
                            * fy;
                    rgb = k.despilled(rgb, k.alpha_of(rgb));
                    p = Pixel::from_straight(rgb, p.a * alpha.clamp(0., 1.));
                }
                if let Some(m) = &l.feather_mask {
                    let cov = m.coverage(frame, [u, v], [fw as usize, fh as usize])
                        * (m.opacity as f32 / 1000.);
                    p = p.opacity(cov.clamp(0., 1.));
                }
                if let Some(m) = &l.tracked_mask {
                    // Abstención declarada: en un frame perdido la capa
                    // no se compone; nunca se aplica en posición vieja.
                    let cov = m
                        .coverage(frame, [u, v], [fw as usize, fh as usize])
                        .map_or(0., |c| c * (m.opacity as f32 / 1000.));
                    p = p.opacity(cov.clamp(0., 1.));
                }
                if let Some((r, points)) = &roto {
                    p = p.opacity(if r.feather == 0. {
                        r.hard_coverage_pixels(points, [u, v], [fw, fh])
                    } else {
                        r.coverage(points, [u, v])
                    });
                }
                if let Some((m, alpha)) = &raster {
                    p = p.opacity(m.sample(alpha, u, v));
                }
                if let Some(loops) = &contours {
                    p = p.opacity(crate::raster_mask::ContourMask::coverage(
                        loops,
                        [u, v],
                        [fw, fh],
                    ));
                }
                let [clip, local] = if paths.is_empty() {
                    [1., 1.]
                } else {
                    crate::layer_fx::coverage(&paths, u, v)
                };
                p = p.opacity(clip);
                let original = rgb;
                if p.a <= 0. {
                    continue;
                }
                if l.saturation != 1. || l.brightness != 0. {
                    let lum = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                    rgb =
                        rgb.map(|v| (lum + (v - lum) * l.saturation + l.brightness).clamp(0., 1.));
                }
                if l.exposure_ev != 0. {
                    rgb = rgb.map(|v| v * gain);
                }
                rgb = looks::apply_stack(rgb, &colors, u, v);
                if let Some(g) = &graph {
                    rgb = g.apply(rgb, u, v);
                }
                if let Some(p) = &program {
                    rgb = p.apply_lut_strength(rgb, u, v, l.optics.lut_strength as f32 / 1000.);
                }
                if local != 1. {
                    rgb = std::array::from_fn(|j| original[j] + local * (rgb[j] - original[j]));
                }
                p = Pixel::from_straight(rgb, p.a)
                    .opacity(a * mask.as_ref().map_or(1., |m| m.coverage(u, v)));
                *d = if l.optics.gamma {
                    let enc = |v: Pixel| Pixel::from_straight(v.straight().map(encode_srgb), v.a);
                    let q = enc(p).over(enc(*d), l.blend);
                    Pixel::from_straight(q.straight().map(decode_srgb), q.a)
                } else {
                    p.over(*d, l.blend)
                };
            }
        }
    }
 // Separable box blur, deterministic reference; radius in output pixels.
 fn blur_into(&mut self,r:usize){if r==0{return}self.ensure_scratch();for y in 0..self.h{let mut sum=[0f64;3];let mut lo=0usize;let mut hi=r.min(self.w-1);for xx in lo..=hi{for c in 0..3{sum[c]+=self.pixels[y*self.w+xx].rgb[c] as f64}}for x in 0..self.w{let next_lo=x.saturating_sub(r);let next_hi=(x+r).min(self.w-1);while lo<next_lo{for c in 0..3{sum[c]-=self.pixels[y*self.w+lo].rgb[c] as f64}lo+=1;}while hi<next_hi{hi+=1;for c in 0..3{sum[c]+=self.pixels[y*self.w+hi].rgb[c] as f64}}self.scratch[y*self.w+x]=Pixel{rgb:sum.map(|v|(v/(hi-lo+1)as f64) as f32),a:1.};}}}
 pub fn effects(&mut self,style:&Style,lut:Option<&Lut3d>,frame:u64){self.effects_remaining(style,lut,frame,false,false)}
 pub(crate) fn effects_remaining(&mut self,style:&Style,lut:Option<&Lut3d>,frame:u64,skip_vignette:bool,skip_colors:bool){if style.blur>0.{let r=style.blur.ceil()as usize;self.blur_into(r);for x in 0..self.w{let mut sum=[0f64;3];let mut lo=0usize;let mut hi=r.min(self.h-1);for yy in lo..=hi{for c in 0..3{sum[c]+=self.scratch[yy*self.w+x].rgb[c] as f64}}for y in 0..self.h{let next_lo=y.saturating_sub(r);let next_hi=(y+r).min(self.h-1);while lo<next_lo{for c in 0..3{sum[c]-=self.scratch[lo*self.w+x].rgb[c] as f64}lo+=1;}while hi<next_hi{hi+=1;for c in 0..3{sum[c]+=self.scratch[hi*self.w+x].rgb[c] as f64}}self.pixels[y*self.w+x].rgb=sum.map(|v|((v/(hi-lo+1)as f64) as f32).clamp(0.,1.));}}}if style.sharpen>0.{self.ensure_scratch();self.scratch.copy_from_slice(&self.pixels);for y in 0..self.h{for x in 0..self.w{let i=y*self.w+x;let n=[y*self.w+x.saturating_sub(1),y*self.w+(x+1).min(self.w-1),y.saturating_sub(1)*self.w+x,(y+1).min(self.h-1)*self.w+x];for c in 0..3{let avg=n.iter().map(|&j|self.scratch[j].rgb[c]).sum::<f32>()*0.25;self.pixels[i].rgb[c]=(self.scratch[i].rgb[c]+style.sharpen*(self.scratch[i].rgb[c]-avg)).clamp(0.,1.);}}}}
 if style.spatial.enabled(){let sp=&style.spatial;let r=sp.radius;self.blur_into(r);for x in 0..self.w{let mut sum=[0f64;3];let mut lo=0usize;let mut hi=r.min(self.h-1);for yy in lo..=hi{for c in 0..3{sum[c]+=self.scratch[yy*self.w+x].rgb[c] as f64}}for y in 0..self.h{let next_lo=y.saturating_sub(r);let next_hi=(y+r).min(self.h-1);while lo<next_lo{for c in 0..3{sum[c]-=self.scratch[lo*self.w+x].rgb[c] as f64}lo+=1;}while hi<next_hi{hi+=1;for c in 0..3{sum[c]+=self.scratch[hi*self.w+x].rgb[c] as f64}}let avg=sum.map(|v|(v/(hi-lo+1)as f64) as f32);let p=&mut self.pixels[y*self.w+x];let base=looks::luma(p.rgb);let surround=looks::luma(avg);let detail=(base-surround)*sp.detail;let bloom=(surround-sp.threshold).max(0.)*sp.bloom;let halo=(surround-sp.threshold).max(0.)*(1.-base.clamp(0.,1.))*sp.halation;let warm=[1.,0.27,0.06];p.rgb=looks::gamut(std::array::from_fn(|c|p.rgb[c]+detail+bloom+warm[c]*halo));}}}
 let graph=style.graph.as_ref().map(|g|g.prepare(frame));let colors=if skip_colors{vec![]}else{looks::active(&style.color_layers,frame)};if graph.is_none()&&style.optical.grain==0.&&colors.is_empty()&&(!style.vignette||skip_vignette)&&style.grade.is_none()&&lut.is_none()&&style.grain==0{return}let w=self.w;let fw=self.full_w;let fh=self.full_h;let ox=self.ox;let oy=self.oy;
 for (i,p) in self.pixels.iter_mut().enumerate(){let mut x=p.rgb;if style.vignette&&!skip_vignette{let dx=2.*((ox+i%w)as f32+0.5)/fw as f32-1.;let dy=2.*((oy+i/w)as f32+0.5)/fh as f32-1.;x=x.map(|v|v*(1.-0.25*(dx*dx+dy*dy)).max(0.));}if let Some(g)=&style.grade{x=g.grade.apply(douno_color::aplicar_matriz(&g.matriz,x));for c in 0..3{x[c]=g.curve_at((x[c]+g.lift[c]).max(0.).powf(1./g.gamma[c])*g.gain[c]);}}if let Some(l)=lut{x=l.sample(x.map(encode709)).map(|v|Transfer::Bt709.decode(v.clamp(0.,1.)));}x=looks::apply_stack(x,&colors,((ox+i%w)as f32+0.5)/fw as f32,((oy+i/w)as f32+0.5)/fh as f32);if let Some(g)=&graph{x=g.apply(x,((ox+i%w)as f32+0.5)/fw as f32,((oy+i/w)as f32+0.5)/fh as f32);}if style.optical.grain>0.{x=style.optical.apply(x,((ox+i%w)as f32+0.5)/fw as f32,((oy+i/w)as f32+0.5)/fh as f32,frame);}if style.grain>0{let mut n=((oy+i/w)*fw+ox+i%w) as u64; n=n.wrapping_add(frame.wrapping_mul(0x9e3779b97f4a7c15));n^=n>>30;n=n.wrapping_mul(0xbf58476d1ce4e5b9);n^=n>>27;let v=((n&65535)as f32/65535.-0.5)*style.grain as f32/255.;x=x.map(|a|a+v);}p.rgb=x.map(|v|v.clamp(0.,1.));}}
 pub fn motion_style(&mut self,style:&Style,frame:u64,cancel:&dyn Fn()->bool)->Result<()>{let p=crate::graphic_matte::Prepared::with_spatial(&style.motion,&style.graphic_mattes,&style.spatial_titles,&style.escenas3d,frame,self.full_w,self.full_h)?;self.motion_matted(&p,cancel)}
 pub(crate) fn motion_matted(&mut self,p:&crate::graphic_matte::Prepared<'_>,cancel:&dyn Fn()->bool)->Result<()>{
  // Graphics are evaluated per pixel and the spatial rasterizer is exact per
  // ROI, so a large canvas is overlaid in 64x64 tiles: the spatial transient
  // (accumulator + raster + depth, 40 B/px) stays tile-sized instead of
  // full-frame (380 MiB at 4K), with bit-identical output.
  const TILE:usize=64;
  for ty in (0..self.h).step_by(TILE){for tx in (0..self.w).step_by(TILE){
   if cancel(){return Err("graphic overlay cancelled".into())}
   let tw=TILE.min(self.w-tx);let th=TILE.min(self.h-ty);
   let spatial=p.spatial_region(self.ox+tx,self.oy+ty,tw,th,self.full_w,self.full_h,cancel)?;
   let escena=p.escena_region(self.ox+tx,self.oy+ty,tw,th,cancel)?;
   if spatial.is_empty()&&escena.is_empty()&&!p.intersects(self.ox+tx,self.oy+ty,tw,th,self.full_w,self.full_h){continue}
   for y in 0..th{for x in 0..tw{
    let i=(ty+y)*self.w+tx+x;let d=&mut self.pixels[i];
    if let Some(e)=escena.get(y*tw+x){*d=e.over(*d,Blend::Normal);}
    let q=p.pixel(self.ox+tx+x,self.oy+ty+y,self.full_w,self.full_h,[d.rgb[0],d.rgb[1],d.rgb[2],d.a]);
    *d=Pixel{rgb:[q[0],q[1],q[2]],a:q[3]};
    if let Some(s)=spatial.get(y*tw+x){*d=s.over(*d,Blend::Normal);}
   }}
  }}
  Ok(())
 }
 pub fn motion(&mut self,scene:&douno_motion_graphics::Scene,frame:u64){let prepared=scene.prepare(frame);self.motion_prepared(&prepared);}
 pub(crate) fn motion_prepared(&mut self,prepared:&douno_motion_graphics::Prepared<'_>){if !prepared.intersects(self.ox,self.oy,self.w,self.h,self.full_w,self.full_h){return}for (i,p) in self.pixels.iter_mut().enumerate(){let q=prepared.pixel(self.ox+i%self.w,self.oy+i/self.w,self.full_w,self.full_h,[p.rgb[0],p.rgb[1],p.rgb[2],p.a]);*p=Pixel{rgb:[q[0],q[1],q[2]],a:q[3]};}}
 pub fn rgb48(&self,out:&mut Vec<u8>){out.clear();out.reserve(self.pixels.len()*6);for p in &self.pixels{for v in p.rgb{out.extend_from_slice(&((encode709(v)*65535.).round()as u16).to_le_bytes());}}}
 pub fn rgb8_display(&self,out:&mut Vec<u8>){out.clear();out.reserve(self.pixels.len()*3);for p in &self.pixels{for v in p.rgb{out.push((encode_srgb(v)*255.).round()as u8)}}}
}
#[cfg(test)]mod tests{use super::*;#[test]fn over_linear(){let red=Pixel::from_straight([1.,0.,0.],1.);let blue=Pixel::from_straight([0.,0.,1.],0.5);let p=blue.over(red,Blend::Normal);assert_eq!(p.rgb,[0.5,0.,0.5]);assert_eq!(p.a,1.);assert!((encode709(p.rgb[0])-0.7055).abs()<0.001);}#[test]fn transparent_edge(){let a=Pixel::from_straight([1.,0.,0.],0.);let b=Pixel::from_straight([0.,0.,1.],1.);assert_eq!(a.mix(b,0.5).straight(),[0.,0.,1.]);}#[test]fn animation(){let k=[Key{frame:0,value:0.,ease:Ease::Smooth},Key{frame:10,value:1.,ease:Ease::Linear}];assert_eq!(animated(&k,5,1.),0.5);assert_eq!(animated(&k,20,0.),1.);}#[test]fn uniform_blur(){let mut c=Canvas::new(4,3).unwrap();for p in &mut c.pixels{p.rgb=[0.2,0.4,0.6]}c.effects(&Style{blur:10.,..Default::default()},None,0);assert!(c.pixels.iter().all(|p|(p.rgb[0]-0.2).abs()<1e-6&&(p.rgb[2]-0.6).abs()<1e-6));}#[test]fn keyer_and_feather_mask_consume_layer(){
  // Mitad verde (pantalla), mitad roja (primer plano), 4x2 RGBA8.
  let table=bt709_table();
  let mut raw=vec![];
  for _ in 0..2{for px in [[0u8,255,0,255],[0,255,0,255],[255,0,0,255],[255,0,0,255]]{raw.extend(px);}}
  let img=||Image{raw:&raw,width:4,height:2,transfer:&table};
  let mut base=Canvas::new(4,2).unwrap();base.layer(img(),&Layer::default(),0);
  let mut keyed=Canvas::new(4,2).unwrap();
  keyed.layer(img(),&Layer{keyer:Some(crate::keying::Keyer::default()),..Default::default()},0);
  assert!(keyed.pixels[0].rgb[1]<0.05,"pantalla verde fuera: {:?}",keyed.pixels[0].rgb);
  assert!(keyed.pixels[3].a>0.95&&keyed.pixels[3].rgb[0]>0.9,"primer plano intacto");
  assert!(base.pixels[0].rgb[1]>0.9,"sin keyer no se toca nada");
  let mask=crate::mask_fx::FeatherMask{shape:crate::vfx::Roto{keys:vec![crate::vfx::RotoKey{frame:0,points:vec![[0.5,0.],[1.,0.],[1.,1.],[0.5,1.]]}],feather:0.,invert:false},feather_milli_px:0,expand_milli_px:0,opacity:1000};
  let mut masked=Canvas::new(4,2).unwrap();
  masked.layer(img(),&Layer{feather_mask:Some(mask),..Default::default()},0);
  assert!(masked.pixels[0].rgb[1]<0.05&&masked.pixels[3].rgb[0]>0.9,"feather recorta mitad izquierda");
 }
 #[test]fn ellipse(){let m=Mask{shape:Shape::Ellipse,center:[0.5;2],size:[1.;2],feather:0.2,invert:false};assert_eq!(m.coverage(0.5,0.5),1.);assert_eq!(m.coverage(0.,0.),0.);}}

#[cfg(test)]mod e234r_display_tests{use super::*;
 #[test]fn e234r_exact_display_rows(){
  let mut c=Canvas::new(257,3).unwrap();for(i,p)in c.pixels.iter_mut().enumerate(){let x=i as f32/768.;*p=Pixel{rgb:[x,1.-x,(x-0.5)*3.],a:1.};}
  c.pixels[0].rgb=[0.0031308,f32::NAN,f32::INFINITY];
  let mut full=vec![];c.rgb8_display(&mut full);let mut region=vec![0;full.len()];for (src,dst) in c.pixels.chunks(257).zip(region.chunks_mut(257*3)){encode_display_pixels(src,dst);}assert_eq!(region,full);
 }
}

#[cfg(test)]mod e234_budget_tests{
 use super::*;
 use douno_motion_graphics::{Layer,Scalar,Shape,Paint};
 #[test]fn e234_scratch_is_lazy_until_effects_need_it(){
  let mut c=Canvas::new(64,48).unwrap();
  assert!(c.scratch.is_empty(),"no scratch allocation without blur/sharpen/spatial-grade");
  c.effects(&Style::default(),None,0);
  assert!(c.scratch.is_empty());
  for p in &mut c.pixels{p.rgb=[0.2,0.4,0.6];}
  c.effects(&Style{blur:4.,..Default::default()},None,0);
  assert_eq!(c.scratch.len(),64*48);
  assert!(c.pixels.iter().all(|p|(p.rgb[0]-0.2).abs()<1e-6&&(p.rgb[2]-0.6).abs()<1e-6));
  assert!(!Style::default().needs_scratch());
  assert!(Style{sharpen:0.5,..Default::default()}.needs_scratch());
 }
 fn spatial_style()->Style{
  let layer=Layer{id:"ring".into(),start:0,end:30,
   shape:Shape::WindingPath{contours:vec![vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]],vec![[-0.2,-0.2],[-0.2,0.2],[0.2,0.2],[0.2,-0.2]]]},
   paint:Paint::Solid{rgb:[1.;3]},x:Scalar::Constant(0.),y:Scalar::Constant(0.),
   width:Scalar::Constant(0.8),height:Scalar::Constant(0.8),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()};
  let mut s=Style::default();
  s.spatial_titles.push(crate::spatial_title::Title::from_layers(&[layer.clone()],&crate::spatial_title::Config::default(),[240,210,170],1000).unwrap());
  let mut flat=layer;flat.opacity=Scalar::Constant(0.);s.motion.layers=vec![flat];
  s
 }
 #[test]fn e234_spatial_overlay_tiles_match_single_tile_regions(){
  // 200x150 crosses several 64px overlay tiles; stitching 50px regions
  // (single-tile path each) must reproduce it bit for bit.
  let (w,h)=(200usize,150usize);let style=spatial_style();
  let base=|c:&mut Canvas|{for(i,p)in c.pixels.iter_mut().enumerate(){let x=(c.ox+i%c.w)as f32/w as f32;let y=(c.oy+i/c.w)as f32/h as f32;*p=Pixel{rgb:[x*0.5,y*0.5,0.25],a:1.};}};
  let mut full=Canvas::new(w,h).unwrap();base(&mut full);
  full.motion_style(&style,15,&||false).unwrap();
  assert!(full.pixels.iter().any(|p|p.rgb[2]>0.3),"spatial title must draw");
  let prepared=crate::graphic_matte::Prepared::with_spatial(&style.motion,&style.graphic_mattes,&style.spatial_titles,&style.escenas3d,15,w,h).unwrap();
  let mut stitched=vec![Pixel::default();w*h];
  for oy in (0..h).step_by(50){for ox in (0..w).step_by(50){
   let mut region=Canvas::region(w,h,ox,oy,50,50).unwrap();base(&mut region);
   region.motion_matted(&prepared,&||false).unwrap();
   for y in 0..50{stitched[(oy+y)*w+ox..(oy+y)*w+ox+50].copy_from_slice(&region.pixels[y*50..(y+1)*50]);}
  }}
  assert_eq!(full.pixels,stitched);
 }
}
