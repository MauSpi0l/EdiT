//! Temporal source-space matte for native vector graphic groups.
use crate::raster_mask::{TemporalMask,RasterMask};
use serde::{Deserialize,Serialize};
use std::collections::{BTreeMap,BTreeSet};
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct GraphicMatte{pub layers:Vec<String>,pub start:u64,pub mask:TemporalMask,pub source_size:[u32;2],pub cover:bool,pub inside:bool}
pub fn valid(mattes:&[GraphicMatte],scene:&douno_motion_graphics::Scene)->bool{
 if mattes.len()>32||mattes.iter().map(|m|m.mask.frames.iter().map(|f|f.runs_hex.len()).sum::<usize>()).sum::<usize>()>768_000{return false}
 let mut used=BTreeSet::new();
 mattes.iter().all(|m|{if m.layers.is_empty()||!m.mask.valid()||m.source_size.iter().any(|&v|v==0||v>16384){return false}let Some(end)=m.start.checked_add(m.mask.frames.len()as u64)else{return false};let ids:BTreeSet<_>=m.layers.iter().map(String::as_str).collect();if ids.len()!=m.layers.len()||ids.iter().any(|&id|!used.insert(id)){return false}let indices:Vec<_>=scene.layers.iter().enumerate().filter_map(|(i,l)|ids.contains(l.id.as_str()).then_some((i,l))).collect();indices.len()==ids.len()&&indices.windows(2).all(|v|v[0].0+1==v[1].0)&&indices.iter().all(|(_,l)|l.start<end&&l.end>m.start)})
}
struct Active<'a>{m:&'a GraphicMatte,raster:&'a RasterMask,alpha:Vec<u16>}
pub struct Prepared<'a>{scene:douno_motion_graphics::Prepared<'a>,groups:Vec<Active<'a>>,ids:BTreeMap<&'a str,usize>,spatial:Vec<(&'a str,crate::nodal::mesh3d::Mesh,crate::nodal::mesh3d::Projection,f32)>,escenas:Vec<crate::scene3d::Preparada>,frame:u64}
impl<'a> Prepared<'a>{
 pub fn new(scene:&'a douno_motion_graphics::Scene,mattes:&'a [GraphicMatte],frame:u64)->Self{
  let mut groups=vec![];let mut ids=BTreeMap::new();for m in mattes{if let Some(raster)=frame.checked_sub(m.start).and_then(|f|m.mask.at(f)){if let Some(alpha)=raster.decode(){let index=groups.len();for id in &m.layers{ids.insert(id.as_str(),index);}groups.push(Active{m,raster,alpha});}}}
  Self{scene:scene.prepare(frame),groups,ids,spatial:vec![],escenas:vec![],frame}
 }
 pub fn with_spatial(scene:&'a douno_motion_graphics::Scene,mattes:&'a [GraphicMatte],titles:&'a [crate::spatial_title::Title],escenas:&'a [crate::scene3d::Escena],frame:u64,w:usize,h:usize)->crate::Result<Self>{let mut p=Self::new(scene,mattes,frame);for t in titles{if let Some((m,a))=t.mesh(frame,w,h)?{if a>0.{let projected=m.project_frame(frame,w,h)?;p.spatial.push((&t.id,m,projected,a));}}}for e in escenas{let preparada=e.preparar(frame,w,h)?;if preparada.activa(){p.escenas.push(preparada);}}Ok(p)}
 /// Región de escenas 3D compuestas en orden sobre transparente;
 /// vacío si ninguna intersecta (sin coste para el resto del frame).
 pub fn escena_region(&self,x:usize,y:usize,w:usize,h:usize,cancel:&dyn Fn()->bool)->crate::Result<Vec<crate::compositor::Pixel>>{use crate::compositor::{Pixel,Blend};if !self.escenas.iter().any(|e|e.intersecta(x,y,w,h)){return Ok(vec![])}let mut out=vec![Pixel::default();w*h];for e in &self.escenas{if !e.intersecta(x,y,w,h){continue}let(pixels,_)=e.render_region(crate::scene3d::Region{x,y,w,h},cancel)?;for(s,d)in pixels.into_iter().zip(&mut out){if s.a>0.{*d=s.over(*d,Blend::Normal);}}}Ok(out)}
 pub fn spatial_region(&self,x:usize,y:usize,w:usize,h:usize,fw:usize,fh:usize,cancel:&dyn Fn()->bool)->crate::Result<Vec<crate::compositor::Pixel>>{use crate::compositor::{Pixel,Blend};if !self.spatial.iter().any(|(_,_,p,_)|p.intersects(x,y,w,h)){return Ok(vec![])}let mut out=vec![Pixel::default();w*h];for(id,m,p,alpha)in &self.spatial{if !p.intersects(x,y,w,h){continue}let (pixels,_)=m.render_projected(p,crate::nodal::incremental::Rect{x,y,w,h},cancel)?;for(i,(s,d))in pixels.into_iter().zip(&mut out).enumerate(){if s.a==0.{continue}let a=self.ids.get(id).map_or(1.,|&j|Self::weight(&self.groups[j],x+i%w,y+i/w,fw,fh));*d=s.opacity(*alpha*a).over(*d,Blend::Normal);}}Ok(out)}
 fn weight(a:&Active<'_>,x:usize,y:usize,w:usize,h:usize)->f32{let sw=a.m.source_size[0]as f32;let sh=a.m.source_size[1]as f32;let wf=w as f32;let hf=h as f32;let fit=if a.m.cover{(wf/sw).max(hf/sh)}else{(wf/sw).min(hf/sh)};let u=(x as f32+0.5-wf*0.5)/(sw*fit)+0.5;let v=(y as f32+0.5-hf*0.5)/(sh*fit)+0.5;let alpha=a.raster.sample(&a.alpha,u,v);if a.m.inside{alpha}else{1.-alpha}}
 pub fn intersects(&self,x:usize,y:usize,w:usize,h:usize,fw:usize,fh:usize)->bool{self.scene.intersects(x,y,w,h,fw,fh)}
 pub fn pixel(&self,x:usize,y:usize,w:usize,h:usize,bg:[f32;4])->[f32;4]{
  if self.groups.is_empty(){return self.scene.pixel(x,y,w,h,bg)}
  let mut values=[0f32;32];for(i,a)in self.groups.iter().enumerate(){let sw=a.m.source_size[0]as f32;let sh=a.m.source_size[1]as f32;let wf=w as f32;let hf=h as f32;let fit=if a.m.cover{(wf/sw).max(hf/sh)}else{(wf/sw).min(hf/sh)};let u=(x as f32+0.5-wf*0.5)/(sw*fit)+0.5;let v=(y as f32+0.5-hf*0.5)/(sh*fit)+0.5;let alpha=a.raster.sample(&a.alpha,u,v);values[i]=if a.m.inside{alpha}else{1.-alpha};}
  self.scene.pixel_matted(x,y,w,h,bg,|id|self.ids.get(id).map(|&i|(i,values[i])))
 }
}
#[cfg(test)]mod tests{use super::*;use douno_motion_graphics::{Scene,Layer,Shape,Paint,Scalar};
 #[test]fn group_fit_and_fractional(){let mut s=Scene::default();s.layers.push(Layer{id:"title".into(),start:0,end:1,shape:Shape::RoundedRect{radius:0.},paint:Paint::Solid{rgb:[1.,0.,0.]},x:Scalar::Constant(0.),y:Scalar::Constant(0.),width:Scalar::Constant(4.),height:Scalar::Constant(4.),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()});let mask=crate::raster_mask::from_alpha16(3,3,&[32768;9]).unwrap();let m=GraphicMatte{layers:vec!["title".into()],start:0,mask:TemporalMask{frames:vec![mask]},source_size:[1,1],cover:false,inside:false};assert!(valid(&[m.clone()],&s));let ms=[m];let p=Prepared::new(&s,&ms,0);let bg=[0.,0.,1.,1.];let a=p.pixel(4,1,9,3,bg);assert!((a[0]-(1.-32768./65535.)).abs()<1e-6);assert_eq!(p.pixel(0,1,9,3,bg),[1.,0.,0.,1.]);}
}

/// Owned single-frame matte for picking; same fit and raster sampling as the compositor.
pub struct PickMatte{raster:RasterMask,alpha:Vec<u16>,source_size:[u32;2],cover:bool,inside:bool}
impl PickMatte{
 pub fn new(m:&GraphicMatte,frame:u64)->Option<Self>{let raster=m.mask.at(frame.checked_sub(m.start)?)?.clone();let alpha=raster.decode()?;Some(Self{raster,alpha,source_size:m.source_size,cover:m.cover,inside:m.inside})}
 pub fn weight(&self,x:usize,y:usize,w:usize,h:usize)->f32{let sw=self.source_size[0]as f32;let sh=self.source_size[1]as f32;let wf=w as f32;let hf=h as f32;let fit=if self.cover{(wf/sw).max(hf/sh)}else{(wf/sw).min(hf/sh)};let u=(x as f32+0.5-wf*0.5)/(sw*fit)+0.5;let v=(y as f32+0.5-hf*0.5)/(sh*fit)+0.5;let a=self.raster.sample(&self.alpha,u,v);if self.inside{a}else{1.-a}}
}
