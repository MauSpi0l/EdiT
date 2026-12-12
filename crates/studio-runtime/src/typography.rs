//! Local outlines are converted once, then rendered by the shared linear compositor.
use super::*;
use douno_motion_graphics::{Key,Layer,Paint,Scalar,Shape,Scene};
use ttf_parser::{Face,OutlineBuilder,GlyphId};
mod shaping;
pub mod kinetic;
pub use shaping::{inspect,inspect_styled};
#[derive(Default)]struct Outline{paths:Vec<Vec<[f32;2]>>,current:Vec<[f32;2]>,last:[f32;2],count:usize,overflow:bool,tolerance:f32}
impl Outline{fn push(&mut self,p:[f32;2]){self.last=p;if self.count>=4096{self.overflow=true;return}self.count+=1;self.current.push(p)}fn finish(&mut self){if self.current.len()>=3{if self.paths.len()>=64{self.overflow=true;self.current.clear();}else{self.paths.push(std::mem::take(&mut self.current));}}else{self.current.clear();}}}
impl Outline{
 fn mid(a:[f32;2],b:[f32;2])->[f32;2]{[(a[0]+b[0])*0.5,(a[1]+b[1])*0.5]}
 fn distance2(p:[f32;2],a:[f32;2],b:[f32;2])->f32{let d=[b[0]-a[0],b[1]-a[1]];let n=d[0]*d[0]+d[1]*d[1];let t=if n>0.{(((p[0]-a[0])*d[0]+(p[1]-a[1])*d[1])/n).clamp(0.,1.)}else{0.};(p[0]-a[0]-t*d[0]).powi(2)+(p[1]-a[1]-t*d[1]).powi(2)}
 fn quad(&mut self,a:[f32;2],b:[f32;2],c:[f32;2],depth:u8){if self.overflow{return}if Self::distance2(b,a,c)<=self.tolerance*self.tolerance{self.push(c);return}if depth>=16{self.overflow=true;return}let ab=Self::mid(a,b);let bc=Self::mid(b,c);let m=Self::mid(ab,bc);self.quad(a,ab,m,depth+1);self.quad(m,bc,c,depth+1);}
 fn cubic(&mut self,a:[f32;2],b:[f32;2],c:[f32;2],d:[f32;2],depth:u8){if self.overflow{return}if Self::distance2(b,a,d).max(Self::distance2(c,a,d))<=self.tolerance*self.tolerance{self.push(d);return}if depth>=16{self.overflow=true;return}let ab=Self::mid(a,b);let bc=Self::mid(b,c);let cd=Self::mid(c,d);let q=Self::mid(ab,bc);let r=Self::mid(bc,cd);let m=Self::mid(q,r);self.cubic(a,ab,q,m,depth+1);self.cubic(m,r,cd,d,depth+1);}
}
impl OutlineBuilder for Outline{
 fn move_to(&mut self,x:f32,y:f32){self.finish();self.push([x,y]);}
 fn line_to(&mut self,x:f32,y:f32){self.push([x,y]);}
 fn quad_to(&mut self,x1:f32,y1:f32,x:f32,y:f32){self.quad(self.last,[x1,y1],[x,y],0);}
 fn curve_to(&mut self,x1:f32,y1:f32,x2:f32,y2:f32,x:f32,y:f32){self.cubic(self.last,[x1,y1],[x2,y2],[x,y],0);}
 fn close(&mut self){self.finish();}
}
fn compact(keys:Vec<Key>)->Scalar{if keys.iter().all(|k|k.value==keys[0].value){return Scalar::Constant(keys[0].value)}let mut out=Vec::with_capacity(keys.len());for i in 0..keys.len(){if i==0||i+1==keys.len()||keys[i-1].value!=keys[i].value||keys[i+1].value!=keys[i].value{out.push(keys[i]);}}Scalar::Animated(out)}
fn anim(keys:&[(u64,f32)])->Scalar{Scalar::Animated(keys.iter().map(|&(frame,value)|Key{frame,value,bezier:[0.25,0.1,0.25,1.]}).collect())}
pub fn append(p:&Project,s:&Shot,w:u32,h:u32,scene:&mut Scene)->Result<()> {append_styled(p,s,w,h,scene,None)}
pub fn append_styled(p:&Project,s:&Shot,w:u32,h:u32,scene:&mut Scene,style:Option<&kinetic::Style>)->Result<()> {
 if s.title.is_empty(){return Ok(())}let file=font(p)?;if fs::metadata(&file)?.len()>32*MIB{return Err(err("Font exceeds 32 MiB"))}let bytes=fs::read(file)?;let mut face=Face::parse(&bytes,0).map_err(|_|err("Unsupported font"))?;let default=kinetic::Style::default();let cfg=style.unwrap_or(&default);kinetic::configure(&mut face,cfg)?;
 let mut features=vec![];if !cfg.kern{features.push("kern=0".parse::<rustybuzz::Feature>().map_err(|_|err("Invalid kern feature"))?)}if !cfg.liga{features.push("liga=0".parse::<rustybuzz::Feature>().map_err(|_|err("Invalid liga feature"))?)}let shaped=shaping::layout_styled(&bytes,&s.title,&features,cfg)?;let clusters:Vec<_>=shaped.glyphs.iter().map(|g|g.cluster).collect();let track=kinetic::cluster_tracking(&clusters,cfg.tracking,shaped.units_per_em);let tolerance=(f32::from(shaped.units_per_em)/4096.).max(0.125);let mut cache=std::collections::BTreeMap::<u16,(Option<ttf_parser::Rect>,Vec<Vec<[f32;2]>>)>::new();
 let mut glyphs=vec![];let(mut x0,mut y0,mut x1,mut y1)=(f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY);
 for g in shaped.glyphs{let entry=match cache.entry(g.id){std::collections::btree_map::Entry::Occupied(e)=>e.into_mut(),std::collections::btree_map::Entry::Vacant(e)=>{let mut o=Outline{tolerance,..Default::default()};let bounds=face.outline_glyph(GlyphId(g.id),&mut o);o.finish();if o.overflow{return Err(err("Glyph outline exceeds native path limits"))}e.insert((bounds,o.paths))}};
 let offset=[g.x as f32+track[&g.cluster],g.y as f32];if let Some(b)=entry.0{if b.x_max>b.x_min&&b.y_max>b.y_min&&!entry.1.is_empty(){let b=[b.x_min as f32+offset[0],b.y_min as f32+offset[1],b.x_max as f32+offset[0],b.y_max as f32+offset[1]];x0=x0.min(b[0]);y0=y0.min(b[1]);x1=x1.max(b[2]);y1=y1.max(b[3]);glyphs.push((g.cluster,offset,b,entry.1.clone()));}}else if face.glyph_index(' ')!=Some(GlyphId(g.id))&&g.advance!=0&&!s.title[g.cluster..].chars().next().is_some_and(char::is_whitespace){return Err(err("Non-vector glyph; choose an outline font"))}
 }
 if glyphs.is_empty(){return Err(err("Title has no visible glyphs"))}let aspect=w as f32/h as f32;let scale=(cfg.size as f32/1000./(y1-y0)).min(aspect*0.76/(x1-x0));let tw=(x1-x0)*scale;let th=(y1-y0)*scale;let left=if style.is_some(){-tw/2.+cfg.position[0]as f32/1000.}else if s.template=="center"{-tw/2.}else{-aspect*0.42};let top=if style.is_some(){-th/2.+cfg.position[1]as f32/1000.}else if s.template=="center"{-th/2.}else{0.28};let end=s.frames.min(read_frames(&s.title).max(135));let fade=11u64;let motion_end=15u64;
 if end<=2*fade{return Err(err("Title interval too short"))}let opacity=|a|anim(&[(0,0.),(fade,a),(end-fade,a),(end,0.)]);let x=|v|if s.template=="slide"{anim(&[(0,v-0.10*aspect),(motion_end,v)])}else{Scalar::Constant(v)};let y=|v|if s.template=="rise"{anim(&[(0,v+0.09),(motion_end,v)])}else{Scalar::Constant(v)};
 let prefix=format!("studio-title-{}",s.id);let mut layers=vec![];let plate=if style.is_some(){cfg.plate as f32/1000.}else{0.58};let overall=cfg.opacity as f32/1000.;if plate>0.{layers.push(Layer{id:format!("{prefix}-plate"),start:0,end,shape:Shape::RoundedRect{radius:0.06},paint:Paint::Solid{rgb:[0.,0.,0.]},x:if style.is_some(){Scalar::Constant(left+tw/2.)}else{x(left+tw/2.)},y:if style.is_some(){Scalar::Constant(top+th/2.)}else{y(top+th/2.)},width:Scalar::Constant(tw+0.035),height:Scalar::Constant(th+0.035),rotation:Scalar::Constant(0.),opacity:opacity(plate*overall)});}
 let boxes:Vec<_>=glyphs.iter().map(|(cluster,_,b,_)|kinetic::GlyphBox{cluster:*cluster,bounds:[left+(b[0]-x0)*scale,top+(y1-b[3])*scale,left+(b[2]-x0)*scale,top+(y1-b[1])*scale]}).collect();let plan=kinetic::Plan::new(&s.title,&boxes,cfg);
 let paint=if style.is_some(){cfg.rgb.map(|v|douno_linear_render::compositor::decode_srgb(f32::from(v)/255.))}else{[0.94;3]};
 for (i,(_,offset,b,paths)) in glyphs.into_iter().enumerate(){let gw=b[2]-b[0];let gh=b[3]-b[1];let cx=(b[0]+b[2])/2.;let cy=(b[1]+b[3])/2.;let contours=paths.into_iter().map(|path|path.into_iter().map(|v|[((v[0]+offset[0]-cx)/gw).clamp(-0.5,0.5),((cy-v[1]-offset[1])/gh).clamp(-0.5,0.5)]).collect()).collect();let center=[left+(cx-x0)*scale,top+(y1-cy)*scale];
 let (xv,yv,ww,hh,rr,aa)=if style.is_some(){let base=opacity(overall);let mut vals:[Vec<Key>;6]=std::array::from_fn(|_|vec![]);for frame in 0..=end{let t=plan.evaluate(cfg,i,center,frame);for(j,v)in [t.center[0],t.center[1],(gw*scale*t.scale).max(0.001),(gh*scale*t.scale).max(0.001),t.angle,base.at(frame as f64)*t.opacity].into_iter().enumerate(){vals[j].push(Key{frame,value:v,bezier:[0.,0.,1.,1.]});}}let [a,b,c,d,e,f]=vals.map(compact);(a,b,c,d,e,f)}else{(x(center[0]),y(center[1]),Scalar::Constant((gw*scale).max(0.001)),Scalar::Constant((gh*scale).max(0.001)),Scalar::Constant(0.),opacity(1.))};
 layers.push(Layer{id:format!("{prefix}-{i}"),start:0,end,shape:Shape::WindingPath{contours},paint:Paint::Solid{rgb:paint},x:xv,y:yv,width:ww,height:hh,rotation:rr,opacity:aa});}
 let mut next=scene.clone();next.layers.extend(layers);next.validate().map_err(err)?;*scene=next;Ok(())
}
