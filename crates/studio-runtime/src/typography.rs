//! Local outlines are converted once, then rendered by the shared linear compositor.
use super::*;
use douno_motion_graphics::{Key,Layer,Paint,Scalar,Shape,Scene};
use ttf_parser::{Face,OutlineBuilder};
#[derive(Default)]struct Outline{paths:Vec<Vec<[f32;2]>>,current:Vec<[f32;2]>,last:[f32;2],count:usize,overflow:bool}
impl Outline{fn push(&mut self,p:[f32;2]){self.last=p;if self.count>=4096{self.overflow=true;return}self.count+=1;self.current.push(p)}fn finish(&mut self){if self.current.len()>=3{if self.paths.len()>=64{self.overflow=true;self.current.clear();}else{self.paths.push(std::mem::take(&mut self.current));}}else{self.current.clear();}}}
impl OutlineBuilder for Outline{
 fn move_to(&mut self,x:f32,y:f32){self.finish();self.push([x,y]);}
 fn line_to(&mut self,x:f32,y:f32){self.push([x,y]);}
 fn quad_to(&mut self,x1:f32,y1:f32,x:f32,y:f32){let a=self.last;for i in 1..=12{let t=i as f32/12.;let u=1.-t;self.push([u*u*a[0]+2.*u*t*x1+t*t*x,u*u*a[1]+2.*u*t*y1+t*t*y]);}}
 fn curve_to(&mut self,x1:f32,y1:f32,x2:f32,y2:f32,x:f32,y:f32){let a=self.last;for i in 1..=16{let t=i as f32/16.;let u=1.-t;self.push([u*u*u*a[0]+3.*u*u*t*x1+3.*u*t*t*x2+t*t*t*x,u*u*u*a[1]+3.*u*u*t*y1+3.*u*t*t*y2+t*t*t*y]);}}
 fn close(&mut self){self.finish();}
}
fn anim(keys:&[(u64,f32)])->Scalar{Scalar::Animated(keys.iter().map(|&(frame,value)|Key{frame,value,bezier:[0.25,0.1,0.25,1.]}).collect())}
pub fn append(p:&Project,s:&Shot,w:u32,h:u32,scene:&mut Scene)->Result<()> {
 if s.title.is_empty(){return Ok(())}let file=font(p)?;if fs::metadata(&file)?.len()>32*MIB{return Err(err("Font exceeds 32 MiB"))}let bytes=fs::read(file)?;let face=Face::parse(&bytes,0).map_err(|_|err("Unsupported font"))?;
 let mut cursor=0f32;let mut glyphs=vec![];let(mut x0,mut y0,mut x1,mut y1)=(f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY);
 for c in s.title.chars(){let g=face.glyph_index(c).ok_or_else(||err(format!("Font lacks glyph {c}")))?;let mut o=Outline::default();let bounds=face.outline_glyph(g,&mut o);o.finish();if o.overflow{return Err(err("Glyph outline exceeds native path limits"))}if let Some(b)=bounds{if b.x_max>b.x_min&&b.y_max>b.y_min&&!o.paths.is_empty(){let b=[b.x_min as f32+cursor,b.y_min as f32,b.x_max as f32+cursor,b.y_max as f32];x0=x0.min(b[0]);y0=y0.min(b[1]);x1=x1.max(b[2]);y1=y1.max(b[3]);glyphs.push((cursor,b,o.paths));}}else if !c.is_whitespace(){return Err(err("Non-vector or malformed glyph"))}cursor+=face.glyph_hor_advance(g).ok_or_else(||err("Missing glyph advance"))? as f32;}
 if glyphs.is_empty(){return Err(err("Title has no visible glyphs"))}let aspect=w as f32/h as f32;let scale=(0.064/(y1-y0)).min(aspect*0.76/(x1-x0));let tw=(x1-x0)*scale;let th=(y1-y0)*scale;let left=if s.template=="center"{-tw/2.}else{-aspect*0.42};let top=if s.template=="center"{-th/2.}else{0.28};let end=s.frames.min(read_frames(&s.title).max(135));let fade=11u64;let motion_end=15u64;
 if end<=2*fade{return Err(err("Title interval too short"))}let opacity=|a|anim(&[(0,0.),(fade,a),(end-fade,a),(end,0.)]);let x=|v|if s.template=="slide"{anim(&[(0,v-0.10*aspect),(motion_end,v)])}else{Scalar::Constant(v)};let y=|v|if s.template=="rise"{anim(&[(0,v+0.09),(motion_end,v)])}else{Scalar::Constant(v)};
 let prefix=format!("studio-title-{}",s.id);let mut layers=vec![Layer{id:format!("{prefix}-plate"),start:0,end,shape:Shape::RoundedRect{radius:0.06},paint:Paint::Solid{rgb:[0.,0.,0.]},x:x(left+tw/2.),y:y(top+th/2.),width:Scalar::Constant(tw+0.035),height:Scalar::Constant(th+0.035),rotation:Scalar::Constant(0.),opacity:opacity(0.58)}];
 for (i,(cursor,b,paths)) in glyphs.into_iter().enumerate(){let gw=b[2]-b[0];let gh=b[3]-b[1];let cx=(b[0]+b[2])/2.;let cy=(b[1]+b[3])/2.;let contours=paths.into_iter().map(|path|path.into_iter().map(|v|[((v[0]+cursor-cx)/gw).clamp(-0.5,0.5),((cy-v[1])/gh).clamp(-0.5,0.5)]).collect()).collect();layers.push(Layer{id:format!("{prefix}-{i}"),start:0,end,shape:Shape::Path{contours},paint:Paint::Solid{rgb:[0.94,0.94,0.94]},x:x(left+(cx-x0)*scale),y:y(top+(y1-cy)*scale),width:Scalar::Constant((gw*scale).max(0.001)),height:Scalar::Constant((gh*scale).max(0.001)),rotation:Scalar::Constant(0.),opacity:opacity(1.)});}
 scene.layers.extend(layers);scene.validate().map_err(err)?;Ok(())
}
