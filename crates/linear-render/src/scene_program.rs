//! Versioned explicit post-composite Rec709 relative-light route, before delivery.
use douno_core::Result;
use douno_color::{authority::scene::{ScenePixel,primary::{PrimaryStack,PreparedPrimaries,TonalDetail},curves::{Curve,Grid},primary::Primary},craft_full::Gamut};
use serde::{Serialize,Deserialize};
pub use douno_color::authority::scene::curves::{CurveSpec,GridSpec};
use crate::compositor::{Canvas,Key,Mask,animated,keys_valid};
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Axis{Rgb,Red,Green,Blue,Luminance}
fn scalar(a:Axis,x:[f32;3],l:[f32;3])->f32{match a{Axis::Red=>x[0],Axis::Green=>x[1],Axis::Blue=>x[2],_=>l[0]*x[0]+l[1]*x[1]+l[2]*x[2]}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Coordinates{Linear,SignedLog}
impl Coordinates{
 fn encode(self,v:f64)->f64{match self{Self::Linear=>v,Self::SignedLog=>v.signum()*(v.abs()/0.18).ln_1p()/std::f64::consts::LN_2}}
 fn decode(self,v:f64)->f64{match self{Self::Linear=>v,Self::SignedLog=>v.signum()*0.18*(v.abs()*std::f64::consts::LN_2).exp_m1()}}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protection{pub center:f64,pub radius:f64}
impl Protection{fn valid(&self)->bool{self.center.is_finite()&&self.radius.is_finite()&&self.radius>0.}fn weight(&self,x:f64)->f64{let t=((x-self.center).abs()/self.radius).clamp(0.,1.);t*t*(3.-2.*t)}}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeometryKey{pub frame:u64,pub points:Vec<[f64;2]>,#[serde(default)]pub tangents:Vec<f64>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveControl{pub axis:Axis,pub coordinates:Coordinates,pub curve:CurveSpec,pub strength:f32,#[serde(default)]pub keys:Vec<Key>,#[serde(default)]pub region:Option<Mask>,#[serde(default)]pub protection:Vec<Protection>,#[serde(default)]pub geometry_keys:Vec<GeometryKey>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceControl{pub x_axis:Axis,pub y_axis:Axis,pub target:Axis,pub grid:GridSpec,pub strength:f32}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneProgram{#[serde(default,skip_serializing_if="Vec::is_empty")]pub constraint_layers:Vec<ConstraintLayer>,#[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]pub raw_sources:std::collections::BTreeMap<String,crate::camera_raster::RawSpec>,#[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]pub camera_sources:std::collections::BTreeMap<String,douno_color::craft_full::ColorSpace>,#[serde(default)]pub detail:Option<DetailControl>,#[serde(default)]pub primaries:PrimaryStack,#[serde(default)]pub curves:Vec<CurveControl>,#[serde(default)]pub surfaces:Vec<SurfaceControl>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstraintLayer{pub primaries:PrimaryStack,pub goal:Option<crate::color_constraints::Goal>}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailControl{pub filter:TonalDetail,pub radius:usize}
struct PreparedCurve{axis:Axis,coordinates:Coordinates,curve:Curve,strength:f32,region:Option<Mask>,protection:Vec<Protection>}
#[derive(Clone,Debug)]
pub enum GpuPass{Affine{data:[[f32;4];9]},Exposure(f32,f32),Curve{data:Vec<[f32;4]>,axis:u32,strength:f32,extra:u32}}
pub struct Prepared{constraint_layers:Vec<(PreparedPrimaries,Option<crate::color_constraints::Goal>)>,pub(crate) gpu_passes:Option<Vec<GpuPass>>,gamut:Gamut,luma:[f32;3],primaries:PreparedPrimaries,curves:Vec<PreparedCurve>,surfaces:Vec<(Axis,Axis,Axis,Grid,f32)>,detail:Option<DetailControl>}
impl SceneProgram{
 pub fn halo(&self)->usize{self.detail.filter(|d|d.filter.amount!=0.).map_or(0,|d|d.radius)}
 pub fn prepare(&self,frame:u64)->Result<Prepared>{self.prepare_gamut(frame,Gamut::Bt709)}
 pub fn prepare_gamut(&self,frame:u64,gamut:Gamut)->Result<Prepared>{
  if self.raw_sources.len()>64||self.raw_sources.iter().any(|(id,s)|id.len()!=64||!id.bytes().all(|b|b.is_ascii_hexdigit())||self.camera_sources.contains_key(id)||s.matrix().is_err()){return Err("Invalid camera RAW interpretation".into())}if self.camera_sources.len()>64||self.camera_sources.iter().any(|(id,s)|id.len()!=64||!id.bytes().all(|b|b.is_ascii_hexdigit())||!s.is_log()){return Err("Invalid camera source interpretation".into())}
  if let Some(d)=self.detail{if !(1..=128).contains(&d.radius){return Err("Invalid scene detail radius".into())}d.filter.apply(ScenePixel::new([0.18;3],1.,gamut)?,0.18)?;}
  if self.curves.len()>32||self.surfaces.len()>16{return Err("Scene curve budget".into())}
  let mut curves=Vec::new();for c in &self.curves{
   if c.protection.len()>32||c.protection.iter().any(|p|!p.valid())||!(0.0..=1.).contains(&c.strength)||!keys_valid(&c.keys,0.,1.)||c.region.as_ref().is_some_and(|m|!m.validate()){return Err("Invalid scene curve control".into())}
   curves.push(PreparedCurve{axis:c.axis,coordinates:c.coordinates,curve:c.geometry_at(frame)?.prepare()?,strength:animated(&c.keys,frame,c.strength),region:c.region.clone(),protection:c.protection.clone()});
  }
  let mut surfaces=Vec::new();for s in &self.surfaces{if matches!(s.x_axis,Axis::Rgb)||matches!(s.y_axis,Axis::Rgb)||!(0.0..=1.).contains(&s.strength){return Err("Invalid transfer surface control".into())}surfaces.push((s.x_axis,s.y_axis,s.target,s.grid.prepare()?,s.strength));}let luma=gamut.luma().map(|v|v as f32);let gpu_passes=self.gpu_plan(&curves,luma,gamut,frame);if self.constraint_layers.len()>8{return Err("Constraint layer budget".into())}let mut constraint_layers=vec![];for l in &self.constraint_layers{if let Some(g)=&l.goal{g.validate()?;}if let Some(g)=&l.goal{if let Some(g)=g.at(frame){constraint_layers.push((l.primaries.prepare(gamut)?,Some(g)));}}else{constraint_layers.push((l.primaries.prepare(gamut)?,None));}}Ok(Prepared{constraint_layers,gpu_passes,gamut,luma,primaries:self.primaries.prepare(gamut)?,curves,surfaces,detail:self.detail.filter(|d|d.filter.amount!=0.)})
 }
}
impl PreparedCurve{
 fn scalar(&self,x:f32,w:f32)->Result<f32>{
  if w==0.{return Ok(x)}
  let q=self.coordinates.encode(x as f64);let protection=self.protection.iter().map(|p|p.weight(q)).fold(1f64,f64::min);
  if protection==0.{return Ok(x)}
  let mapped=self.curve.sample(q)?;if mapped==q{return Ok(x)}
  let y=self.coordinates.decode(q+(mapped-q)*protection) as f32;
  if !y.is_finite(){return Err("Curve result overflow".into())}
  let result=if w==1.{y}else{x*(1.-w)+y*w};if result.is_finite(){Ok(result)}else{Err("Curve mix overflow".into())}
 }
}
impl CurveControl{
 pub fn geometry_at(&self,frame:u64)->Result<CurveSpec>{
  self.curve.prepare()?;let keys=&self.geometry_keys;if keys.len()>256||keys.windows(2).any(|p|p[0].frame>=p[1].frame){return Err("Invalid curve geometry key order".into())}
  let make=|k:&GeometryKey|->Result<CurveSpec>{if k.points.len()!=self.curve.points.len()||k.tangents.len()!=self.curve.tangents.len(){return Err("Curve key topology mismatch".into())}let mut c=self.curve.clone();c.points=k.points.clone();c.tangents=k.tangents.clone();c.prepare()?;Ok(c)};
  for k in keys{make(k)?;}
  if keys.is_empty(){return Ok(self.curve.clone())}let i=keys.partition_point(|k|k.frame<=frame);if i==0{return make(&keys[0])}if i==keys.len(){return make(&keys[i-1])}
  let(a,b)=(&keys[i-1],&keys[i]);let t=(frame-a.frame) as f64/(b.frame-a.frame) as f64;let mut c=self.curve.clone();c.points=a.points.iter().zip(&b.points).map(|(a,b)|std::array::from_fn(|i|a[i]*(1.-t)+b[i]*t)).collect();c.tangents=a.tangents.iter().zip(&b.tangents).map(|(a,b)|a*(1.-t)+b*t).collect();c.prepare()?;Ok(c)
 }
 /// Sample the exact scalar transfer including animated strength, protection
 /// and spatial coverage at the requested point. No other stack node included.
 pub fn effective_samples(&self,frame:u64,u:f32,v:f32,lo:f64,hi:f64,n:usize)->Result<Vec<[f64;2]>>{
  if !(2..=4096).contains(&n)||!lo.is_finite()||!hi.is_finite()||lo>=hi||!(0.0..=1.).contains(&u)||!(0.0..=1.).contains(&v){return Err("Invalid curve sample domain".into())}
  let stack=SceneProgram{curves:vec![self.clone()],..Default::default()}.prepare(frame)?;let c=&stack.curves[0];let w=c.strength*c.region.as_ref().map_or(1.,|m|m.coverage(u,v));
  (0..n).map(|i|{let t=i as f64/(n-1)as f64;let x=lo*(1.-t)+hi*t;let input=c.coordinates.decode(x) as f32;if !input.is_finite(){return Err("Sample input overflow".into())}let y=c.scalar(input,w)?;Ok([x,c.coordinates.encode(y as f64)])}).collect()
 }
}
impl Prepared{
 pub fn resident_passes(&self)->Option<&[GpuPass]>{self.gpu_passes.as_deref()}
 pub fn apply(&self,p:ScenePixel,u:f32,v:f32)->Result<ScenePixel>{
  let p=self.primaries.apply(p)?;let mut x=p.rgb();
  for c in &self.curves{
   let w=c.strength*c.region.as_ref().map_or(1.,|m|m.coverage(u,v));if w==0.{continue}
   let f=|x:f32|c.scalar(x,w);
   let mut y=x;match c.axis{
    Axis::Rgb=>{for z in &mut y{*z=f(*z)?;}},
    Axis::Red=>y[0]=f(x[0])?,Axis::Green=>y[1]=f(x[1])?,Axis::Blue=>y[2]=f(x[2])?,
    Axis::Luminance=>{let l=scalar(Axis::Luminance,x,self.luma);let d=f(l)?-l;y=x.map(|z|z+d);}
   }
   x=y;
  }
  for (a,b,target,grid,w) in &self.surfaces{if *w==0.{continue}let d=(grid.sample(scalar(*a,x,self.luma) as f64,scalar(*b,x,self.luma) as f64)?* *w as f64) as f32;match target{Axis::Red=>x[0]+=d,Axis::Green=>x[1]+=d,Axis::Blue=>x[2]+=d,_=>x=x.map(|z|z+d)}}
  for (primaries,goal) in &self.constraint_layers{let w=goal.as_ref().map_or(1.,|g|g.influence(x,[u,v],self.luma));if w==0.{continue}let y=primaries.apply(ScenePixel::new(x,p.alpha(),p.gamut())?)?.rgb();if y!=x{x=if w==1.{y}else{std::array::from_fn(|i|x[i]*(1.-w)+y[i]*w)}}}
  Ok(ScenePixel::new(x,p.alpha(),p.gamut())?)
 }
}
impl Canvas{
 /// Same evaluator for full frame and tiles; alpha remains premultiplied.
 pub fn apply_scene_program(&mut self,p:&Prepared)->Result<()>{self.apply_scene_scaled(p,1.)}
 pub fn apply_scene_scaled(&mut self,p:&Prepared,scale:f32)->Result<()>{if !scale.is_finite()||scale<=0.{return Err("Invalid scene reference scale".into())}
  for (i,px) in self.pixels.iter_mut().enumerate(){if px.a==0.{continue}let input=ScenePixel::new(px.rgb.map(|v|v/px.a/scale),px.a,p.gamut)?;
   let u=(self.ox+i%self.w)as f32/self.full_w as f32+0.5/self.full_w as f32;
   let v=(self.oy+i/self.w)as f32/self.full_h as f32+0.5/self.full_h as f32;
   let out=p.apply(input,u,v)?;if out!=input{*px=crate::compositor::Pixel::from_straight(out.rgb().map(|v|v*scale),out.alpha());}
  }
  if let Some(d)=p.detail{let mut input=Vec::new();input.try_reserve_exact(self.pixels.len()).map_err(|_|"Scene detail allocation")?;for px in &self.pixels{input.push(ScenePixel::new(if px.a==0.{[0.;3]}else{px.rgb.map(|v|v/px.a/scale)},px.a,p.gamut)?);}let out=d.filter.frame(&input,self.w,self.h,d.radius)?;for ((px,a),b) in self.pixels.iter_mut().zip(input).zip(out){if a!=b{*px=crate::compositor::Pixel::from_straight(b.rgb().map(|v|v*scale),b.alpha());}}}
  Ok(())
 }
}
#[cfg(test)]mod tests{
 use super::*;
 use douno_color::authority::scene::{Extrapolation,curves::Interpolation,primary::{Control,Influence,Primary}};
 #[test]fn compositor_open_domain(){let mut c=Canvas::new(2,1).unwrap();c.pixels[0]=crate::compositor::Pixel::from_straight([-0.25,0.18,4.],0.5);
 let s=SceneProgram{primaries:PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Exposure{ev:1.}]}]},curves:vec![CurveControl{axis:Axis::Rgb,coordinates:Coordinates::Linear,curve:CurveSpec{points:vec![[0.,0.],[1.,2.]],interpolation:Interpolation::Linear,extrapolation:Extrapolation::Linear,tangents:vec![],periodic:false,monotone:true,no_overshoot:true},strength:1.,keys:vec![],region:None,protection:vec![],geometry_keys:vec![]}],surfaces:vec![],detail:None,camera_sources:Default::default(),raw_sources:Default::default(),constraint_layers:vec![]};
 c.apply_scene_program(&s.prepare(0).unwrap()).unwrap();assert_eq!(c.pixels[0].a,0.5);assert_eq!(c.pixels[0].rgb[0],-0.5);assert_eq!(c.pixels[0].rgb[2],8.);}
}

#[cfg(test)]mod extended_tests{
 use super::*;
 use douno_color::authority::scene::{Extrapolation,curves::Interpolation};
 fn control()->CurveControl{CurveControl{axis:Axis::Red,coordinates:Coordinates::Linear,curve:CurveSpec{points:vec![[0.,0.],[1.,2.]],interpolation:Interpolation::Linear,extrapolation:Extrapolation::Linear,tangents:vec![],periodic:false,monotone:true,no_overshoot:true},strength:0.5,keys:vec![],region:None,protection:vec![Protection{center:0.5,radius:0.1}],geometry_keys:vec![]}}
 #[test]fn preview_matches_actual_scalar_and_anchor(){let c=control();let s=SceneProgram{curves:vec![c.clone()],..Default::default()}.prepare(0).unwrap();let samples=c.effective_samples(0,0.5,0.5,0.,1.,101).unwrap();for [x,y] in samples{let v=s.apply(ScenePixel::new([x as f32,0.2,0.3],1.,Gamut::Bt709).unwrap(),0.5,0.5).unwrap();assert_eq!(v.rgb()[0],y as f32);}assert_eq!(s.apply(ScenePixel::new([0.5,0.2,0.3],1.,Gamut::Bt709).unwrap(),0.5,0.5).unwrap().rgb(),[0.5,0.2,0.3]);}
 #[test]fn detail_tile_halo_parity(){let d=DetailControl{filter:TonalDetail{amount:0.4,influence:douno_color::authority::scene::primary::Influence::All,scale:0.18},radius:2};let p=SceneProgram{detail:Some(d),..Default::default()};let prepared=p.prepare(0).unwrap();let mut full=Canvas::new(12,4).unwrap();for i in 0..48{full.pixels[i]=crate::compositor::Pixel::from_straight([0.1+(i%7)as f32*0.1;3],1.)}let mut tile=Canvas::new(8,4).unwrap();tile.reset_region(12,4,2,0,8,4);for y in 0..4{for x in 0..8{tile.pixels[y*8+x]=full.pixels[y*12+x+2]}}full.apply_scene_program(&prepared).unwrap();tile.apply_scene_program(&prepared).unwrap();for y in 0..4{for x in 2..6{for c in 0..3{assert!((tile.pixels[y*8+x].rgb[c]-full.pixels[y*12+x+2].rgb[c]).abs()<2e-6)}}}}
}

/// A narrowly admitted GPU program. Every other operator requires the CPU
/// reference, never silent substitution by an SDR-clipping kernel.
impl SceneProgram{
 fn gpu_plan(&self,curves:&[PreparedCurve],luma:[f32;3],gamut:Gamut,frame:u64)->Option<Vec<GpuPass>>{
  if self.detail.is_some()||!self.surfaces.is_empty(){return None}
  let mut passes=Vec::new();for c in &self.primaries.controls{if let Some(pass)=affine_pass(c,None,luma,gamut)?{passes.push(pass);}}

  for c in curves{if c.strength==0.{continue}if !matches!(c.coordinates,Coordinates::Linear)||c.region.is_some()||!c.protection.is_empty(){return None}
   let (mut data,extra)=c.curve.gpu_pack()?;data.insert(0,[luma[0],luma[1],luma[2],0.]);let axis=match c.axis{Axis::Rgb=>0,Axis::Red=>1,Axis::Green=>2,Axis::Blue=>3,Axis::Luminance=>4};passes.push(GpuPass::Curve{data,axis,strength:c.strength,extra});
  }for l in &self.constraint_layers{let [c]=l.primaries.controls.as_slice()else{return None};if c.strength!=1.{return None}let goal=match &l.goal{Some(g)=>{let Some(g)=g.at(frame)else{continue};Some(g)},None=>None};if let Some(pass)=affine_pass(c,goal.as_ref(),luma,gamut)?{passes.push(pass);}}Some(passes)
 }
}
/// Explicit float RGB camera-log adapter: decode before compositing, preserve
/// extended light. The caller supplies verified camera metadata and placement.
impl Canvas{
 pub fn compose_camera_rgb(&mut self,signal:douno_color::authority::Signal,encoded:&[[f32;4]],gamut:Gamut,relative_to_storage:f32)->Result<()>{
  if encoded.len()!=self.pixels.len()||!relative_to_storage.is_finite()||relative_to_storage<=0.{return Err("Invalid camera frame geometry/scale".into())}
  let input=signal.prepare_scene(gamut)?;let mut decoded=Vec::new();decoded.try_reserve_exact(encoded.len()).map_err(|_|"Camera frame allocation")?;
  for [r,g,b,a] in encoded.iter().copied(){let p=input.rgb([r,g,b],a)?;let x=p.rgb().map(|v|v*relative_to_storage);if !x.iter().all(|v|v.is_finite()){return Err("Camera storage overflow".into())}decoded.push(crate::compositor::Pixel::from_straight(x,a));}
  for (dst,src) in self.pixels.iter_mut().zip(decoded){*dst=src.over(*dst,crate::compositor::Blend::Normal);}Ok(())
 }
}
/// Bounded composed neutral-axis monotonicity audit, including primary stack,
/// masks, anchors and surfaces. A sampled pass is NOT a global proof.
impl SceneProgram{
 pub fn audit_neutral(&self,frame:u64,gamut:Gamut,lo:f32,hi:f32,n:usize,u:f32,v:f32)->Result<serde_json::Value>{
  if !(2..=65536).contains(&n)||!lo.is_finite()||!hi.is_finite()||lo>=hi||!(0.0..=1.).contains(&u)||!(0.0..=1.).contains(&v)||self.halo()>0{return Err("Invalid scalar audit or spatial dependency".into())}
  let p=self.prepare_gamut(frame,gamut)?;let mut last:Option<f32>=None;let mut violations=0;let mut min_step=f32::INFINITY;
  for i in 0..n{let t=i as f64/(n-1)as f64;let x=(lo as f64*(1.-t)+hi as f64*t)as f32;let y=scalar(Axis::Luminance,p.apply(ScenePixel::new([x;3],1.,gamut)?,u,v)?.rgb(),p.luma);
   if let Some(a)=last{let d=y-a;min_step=min_step.min(d);if d< -1e-6*y.abs().max(1.){violations+=1}}last=Some(y);
  }
  Ok(serde_json::json!({"samples":n,"violations":violations,"min_step":min_step,"passed":violations==0,"scope":"sampled neutral luminance at one frame and spatial point; not a global proof"}))
 }
}
#[cfg(test)]mod closure_tests{
 use super::*;
 use douno_color::authority::scene::{Extrapolation,curves::Interpolation};
 #[test]fn geometry_animation(){let c=CurveControl{axis:Axis::Rgb,coordinates:Coordinates::Linear,curve:CurveSpec{points:vec![[0.,0.],[1.,1.]],interpolation:Interpolation::Hermite,extrapolation:Extrapolation::Linear,tangents:vec![1.,1.],periodic:false,monotone:true,no_overshoot:true},strength:1.,keys:vec![],region:None,protection:vec![],geometry_keys:vec![GeometryKey{frame:0,points:vec![[0.,0.],[1.,1.]],tangents:vec![1.,1.]},GeometryKey{frame:10,points:vec![[0.,0.],[2.,2.]],tangents:vec![0.5,0.5]}]};let m=c.geometry_at(5).unwrap();assert_eq!(m.points[1],[1.5,1.5]);assert_eq!(m.tangents,[0.75,0.75]);}
 #[test]fn hdr_scale_and_camera_adapter(){use douno_color::authority::*;use douno_color::craft_full::ColorSpace;
 let mut c=Canvas::new(1,1).unwrap();let signal=Signal{matrix:Matrix::Rgb,range:Range::Full,layout:Layout::Rgb,bits:10,alpha:Alpha::Opaque,intent:Intent::Managed(ColorSpace::SLog3SGamut3),chroma:None,peak_nits:None,route:Route::NativeHighDepth};c.compose_camera_rgb(signal,&[[420./1023.,420./1023.,420./1023.,1.]],Gamut::Bt2020,0.0203).unwrap();let p=SceneProgram::default().prepare_gamut(0,Gamut::Bt2020).unwrap();let before=c.pixels[0];c.apply_scene_scaled(&p,0.0203).unwrap();assert_eq!(c.pixels[0],before);assert!((before.rgb[0]-0.18*0.0203).abs()<2e-6);}
 #[test]fn audit_detects_reverse(){let c=CurveControl{axis:Axis::Rgb,coordinates:Coordinates::Linear,curve:CurveSpec{points:vec![[0.,1.],[1.,0.]],interpolation:Interpolation::Linear,extrapolation:Extrapolation::Linear,tangents:vec![],periodic:false,monotone:true,no_overshoot:true},strength:1.,keys:vec![],region:None,protection:vec![],geometry_keys:vec![]};let s=SceneProgram{curves:vec![c],..Default::default()};assert_eq!(s.audit_neutral(0,Gamut::Bt709,0.,1.,1024,0.5,0.5).unwrap()["passed"],false);}
}

/// Sufficient monotonicity certificate in real arithmetic for the neutral
/// axis: positive exposure controls and nondecreasing shape-constrained
/// linked/luma transfers with no protection or spatial filtering. Unknown
/// is deliberately distinct from a failed numerical audit.
impl SceneProgram{
 pub fn monotone_certificate(&self,frame:u64)->Result<bool>{
  self.prepare(frame)?;
  use douno_color::authority::scene::primary::Influence;
  if self.detail.is_some()||!self.surfaces.is_empty(){return Ok(false)}
  for c in &self.primaries.controls{if c.influence!=Influence::All||c.operations.iter().any(|o|!matches!(o,Primary::Exposure{..})){return Ok(false)}}
  for c in &self.curves{let s=c.geometry_at(frame)?;if !matches!(c.axis,Axis::Rgb|Axis::Luminance)||!c.protection.is_empty()||s.periodic||!s.monotone||s.points.windows(2).any(|p|p[0][1]>p[1][1]){return Ok(false)}}
  Ok(true)
 }
}
pub fn surface_samples(grid:&GridSpec,n:usize)->Result<Vec<f64>>{
 if !(2..=128).contains(&n){return Err("Surface sample budget".into())}let g=grid.prepare()?;let mut out=Vec::with_capacity(n*n);
 for j in 0..n{for i in 0..n{let u=i as f64/(n-1)as f64;let v=j as f64/(n-1)as f64;out.push(g.sample(grid.x[0]*(1.-u)+grid.x[grid.x.len()-1]*u,grid.y[0]*(1.-v)+grid.y[grid.y.len()-1]*v)?);}}Ok(out)
}

impl SceneProgram{pub fn audit_neutral_709(&self,frame:u64,lo:f32,hi:f32,count:usize)->Result<serde_json::Value>{self.audit_neutral(frame,Gamut::Bt709,lo,hi,count,0.5,0.5)}}

pub fn working_hdr_gamut()->Gamut{Gamut::Bt2020}
pub fn working_sdr_gamut()->Gamut{Gamut::Bt709}

impl Canvas{pub fn copy_linear_from(&mut self,other:&Canvas)->Result<()>{if self.w!=other.w||self.h!=other.h{return Err("Preview geometry mismatch".into())}self.pixels.copy_from_slice(&other.pixels);Ok(())}}

/// Affine GPU subset: compile the same public operators, with a single
/// influence/mix evaluated against the unmodified sample. No approximation
/// of nonlinear controls, no folding across a nonlinear boundary.
fn affine_pass(c:&douno_color::authority::scene::primary::Control,goal:Option<&crate::color_constraints::Goal>,l:[f32;3],gamut:Gamut)->Option<Option<GpuPass>>{
 use douno_color::authority::scene::{primary::{Influence,Axis as A,adaptation_matrix},GradeCoordinates};
 if c.strength==0.{return Some(None)}let [op]=c.operations.as_slice()else{return None};
 let mut m=[[1f32,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]];
 match op{
  Primary::Exposure{ev}=>{if !(-16.0..=16.).contains(ev){return None}if *ev==0.{return Some(None)}if goal.is_none()&&c.influence==Influence::All{return Some(Some(GpuPass::Exposure(2f32.powf(*ev),c.strength)))}for i in 0..3{m[i][i]=2f32.powf(*ev);}},
  Primary::Wheel{ev,tint}=>{if !(-16.0..=16.).contains(ev){return None}if *ev==0.&&*tint==[0.;3]{return Some(None)}let n=(0..3).map(|i|tint[i]*l[i]).sum::<f32>();for i in 0..3{m[i][i]=2f32.powf(*ev);m[i][3]=tint[i]-n;}},
  Primary::WhiteBalance{source,target,method}=>{let mat=adaptation_matrix(gamut,*source,*target,*method).ok()?;for i in 0..3{for j in 0..3{m[i][j]=mat[i][j]as f32;}}},
  Primary::Contrast{pivot,slope,toe,shoulder,axis} if *toe==0.&&*shoulder==0.=>{if *slope==1.{return Some(None)}for i in 0..3{m[i][3]=*pivot*(1.-*slope);match axis{A::Channels=>m[i][i]=*slope,A::Luminance=>for j in 0..3{m[i][j]+=(*slope-1.)*l[j]}}}},
  Primary::Lggo{lift,gamma,gain,offset,coordinates:GradeCoordinates::Linear} if *lift==[0.;3]&&*gamma==[1.;3]=>{for i in 0..3{m[i][i]=gain[i];m[i][3]=offset[i];}},
  _=>return None
 }
 if m.iter().flatten().any(|v|!v.is_finite()||v.abs()>1024.){return None}
 if m==[[1.,0.,0.,0.],[0.,1.,0.,0.],[0.,0.,1.,0.]]{return Some(None)}
 let inf=match c.influence{Influence::All=>[0.,0.,0.,1.],Influence::Window{low,high,feather}=>[1.,low,high,feather],Influence::Shadows{end,feather}=>[2.,end,0.,feather],Influence::Highlights{start,feather}=>[3.,start,0.,feather]};
 if inf.iter().any(|v|!v.is_finite()||v.abs()>1024.)||inf[3]<1e-4{return None}
 let rect=|r:Option<crate::color_constraints::Region>|r.map_or([0.,0.,-1.,-1.],|r|[r.x,r.y,r.w,r.h]);
 let region=rect(goal.and_then(|g|g.region));let protect=rect(goal.and_then(|g|g.protected_region));let color=goal.and_then(|g|g.protected_color.map(|c|[c[0],c[1],c[2],g.color_radius])).unwrap_or([0.,0.,0.,-1.]);
 Some(Some(GpuPass::Affine{data:[m[0],m[1],m[2],[l[0],l[1],l[2],c.strength],inf,region,protect,color,[if goal.is_some_and(|g|g.protect_highlights){1.}else{0.},1.,0.,0.]]}))
}
