//! Versioned explicit post-composite Rec709 relative-light route, before delivery.
use douno_core::Result;
use douno_color::{authority::scene::{ScenePixel,primary::{PrimaryStack,PreparedPrimaries,TonalDetail},curves::{Curve,Grid,GridSpec}},craft_full::Gamut};
use serde::{Serialize,Deserialize};
pub use douno_color::authority::scene::curves::CurveSpec;
use crate::compositor::{Canvas,Key,Mask,animated,keys_valid};
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Axis{Rgb,Red,Green,Blue,Luminance}
fn scalar(a:Axis,x:[f32;3])->f32{match a{Axis::Red=>x[0],Axis::Green=>x[1],Axis::Blue=>x[2],_=>0.212639*x[0]+0.7151687*x[1]+0.0721923*x[2]}}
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
pub struct CurveControl{pub axis:Axis,pub coordinates:Coordinates,pub curve:CurveSpec,pub strength:f32,#[serde(default)]pub keys:Vec<Key>,#[serde(default)]pub region:Option<Mask>,#[serde(default)]pub protection:Vec<Protection>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceControl{pub x_axis:Axis,pub y_axis:Axis,pub target:Axis,pub grid:GridSpec,pub strength:f32}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneProgram{#[serde(default)]pub detail:Option<DetailControl>,#[serde(default)]pub primaries:PrimaryStack,#[serde(default)]pub curves:Vec<CurveControl>,#[serde(default)]pub surfaces:Vec<SurfaceControl>}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailControl{pub filter:TonalDetail,pub radius:usize}
struct PreparedCurve{axis:Axis,coordinates:Coordinates,curve:Curve,strength:f32,region:Option<Mask>,protection:Vec<Protection>}
pub struct Prepared{primaries:PreparedPrimaries,curves:Vec<PreparedCurve>,surfaces:Vec<(Axis,Axis,Axis,Grid,f32)>,detail:Option<DetailControl>}
impl SceneProgram{
 pub fn halo(&self)->usize{self.detail.filter(|d|d.filter.amount!=0.).map_or(0,|d|d.radius)}
 pub fn prepare(&self,frame:u64)->Result<Prepared>{
  if let Some(d)=self.detail{if !(1..=128).contains(&d.radius){return Err("Invalid scene detail radius".into())}d.filter.apply(ScenePixel::new([0.18;3],1.,Gamut::Bt709)?,0.18)?;}
  if self.curves.len()>32||self.surfaces.len()>16{return Err("Scene curve budget".into())}
  let mut curves=Vec::new();for c in &self.curves{
   if c.protection.len()>32||c.protection.iter().any(|p|!p.valid())||!(0.0..=1.).contains(&c.strength)||!keys_valid(&c.keys,0.,1.)||c.region.as_ref().is_some_and(|m|!m.validate()){return Err("Invalid scene curve control".into())}
   curves.push(PreparedCurve{axis:c.axis,coordinates:c.coordinates,curve:c.curve.prepare()?,strength:animated(&c.keys,frame,c.strength),region:c.region.clone(),protection:c.protection.clone()});
  }
  let mut surfaces=Vec::new();for s in &self.surfaces{if matches!(s.x_axis,Axis::Rgb)||matches!(s.y_axis,Axis::Rgb)||!(0.0..=1.).contains(&s.strength){return Err("Invalid transfer surface control".into())}surfaces.push((s.x_axis,s.y_axis,s.target,s.grid.prepare()?,s.strength));}Ok(Prepared{primaries:self.primaries.prepare(Gamut::Bt709)?,curves,surfaces,detail:self.detail.filter(|d|d.filter.amount!=0.)})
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
 /// Sample the exact scalar transfer including animated strength, protection
 /// and spatial coverage at the requested point. No other stack node included.
 pub fn effective_samples(&self,frame:u64,u:f32,v:f32,lo:f64,hi:f64,n:usize)->Result<Vec<[f64;2]>>{
  if !(2..=4096).contains(&n)||!lo.is_finite()||!hi.is_finite()||lo>=hi||!(0.0..=1.).contains(&u)||!(0.0..=1.).contains(&v){return Err("Invalid curve sample domain".into())}
  let stack=SceneProgram{curves:vec![self.clone()],..Default::default()}.prepare(frame)?;let c=&stack.curves[0];let w=c.strength*c.region.as_ref().map_or(1.,|m|m.coverage(u,v));
  (0..n).map(|i|{let t=i as f64/(n-1)as f64;let x=lo*(1.-t)+hi*t;let input=c.coordinates.decode(x) as f32;if !input.is_finite(){return Err("Sample input overflow".into())}let y=c.scalar(input,w)?;Ok([x,c.coordinates.encode(y as f64)])}).collect()
 }
}
impl Prepared{
 pub fn apply(&self,p:ScenePixel,u:f32,v:f32)->Result<ScenePixel>{
  let p=self.primaries.apply(p)?;let mut x=p.rgb();
  for c in &self.curves{
   let w=c.strength*c.region.as_ref().map_or(1.,|m|m.coverage(u,v));if w==0.{continue}
   let f=|x:f32|c.scalar(x,w);
   let mut y=x;match c.axis{
    Axis::Rgb=>{for z in &mut y{*z=f(*z)?;}},
    Axis::Red=>y[0]=f(x[0])?,Axis::Green=>y[1]=f(x[1])?,Axis::Blue=>y[2]=f(x[2])?,
    Axis::Luminance=>{let l=0.212639*x[0]+0.7151687*x[1]+0.0721923*x[2];let d=f(l)?-l;y=x.map(|z|z+d);}
   }
   x=y;
  }
  for (a,b,target,grid,w) in &self.surfaces{if *w==0.{continue}let d=(grid.sample(scalar(*a,x) as f64,scalar(*b,x) as f64)?* *w as f64) as f32;match target{Axis::Red=>x[0]+=d,Axis::Green=>x[1]+=d,Axis::Blue=>x[2]+=d,_=>x=x.map(|z|z+d)}}
  Ok(ScenePixel::new(x,p.alpha(),p.gamut())?)
 }
}
impl Canvas{
 /// Same evaluator for full frame and tiles; alpha remains premultiplied.
 pub fn apply_scene_program(&mut self,p:&Prepared)->Result<()>{
  for (i,px) in self.pixels.iter_mut().enumerate(){if px.a==0.{continue}let input=ScenePixel::new(px.rgb.map(|v|v/px.a),px.a,Gamut::Bt709)?;
   let u=(self.ox+i%self.w)as f32/self.full_w as f32+0.5/self.full_w as f32;
   let v=(self.oy+i/self.w)as f32/self.full_h as f32+0.5/self.full_h as f32;
   let out=p.apply(input,u,v)?;if out!=input{*px=crate::compositor::Pixel::from_straight(out.rgb(),out.alpha());}
  }
  if let Some(d)=p.detail{let mut input=Vec::new();input.try_reserve_exact(self.pixels.len()).map_err(|_|"Scene detail allocation")?;for px in &self.pixels{input.push(ScenePixel::new(if px.a==0.{[0.;3]}else{px.rgb.map(|v|v/px.a)},px.a,Gamut::Bt709)?);}let out=d.filter.frame(&input,self.w,self.h,d.radius)?;for ((px,a),b) in self.pixels.iter_mut().zip(input).zip(out){if a!=b{*px=crate::compositor::Pixel::from_straight(b.rgb(),b.alpha());}}}
  Ok(())
 }
}
#[cfg(test)]mod tests{
 use super::*;
 use douno_color::authority::scene::{Extrapolation,curves::Interpolation,primary::{Control,Influence,Primary}};
 #[test]fn compositor_open_domain(){let mut c=Canvas::new(2,1).unwrap();c.pixels[0]=crate::compositor::Pixel::from_straight([-0.25,0.18,4.],0.5);
 let s=SceneProgram{primaries:PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Exposure{ev:1.}]}]},curves:vec![CurveControl{axis:Axis::Rgb,coordinates:Coordinates::Linear,curve:CurveSpec{points:vec![[0.,0.],[1.,2.]],interpolation:Interpolation::Linear,extrapolation:Extrapolation::Linear,tangents:vec![],periodic:false,monotone:true,no_overshoot:true},strength:1.,keys:vec![],region:None,protection:vec![]}],surfaces:vec![],detail:None};
 c.apply_scene_program(&s.prepare(0).unwrap()).unwrap();assert_eq!(c.pixels[0].a,0.5);assert_eq!(c.pixels[0].rgb[0],-0.5);assert_eq!(c.pixels[0].rgb[2],8.);}
}

#[cfg(test)]mod extended_tests{
 use super::*;
 use douno_color::authority::scene::{Extrapolation,curves::Interpolation};
 fn control()->CurveControl{CurveControl{axis:Axis::Red,coordinates:Coordinates::Linear,curve:CurveSpec{points:vec![[0.,0.],[1.,2.]],interpolation:Interpolation::Linear,extrapolation:Extrapolation::Linear,tangents:vec![],periodic:false,monotone:true,no_overshoot:true},strength:0.5,keys:vec![],region:None,protection:vec![Protection{center:0.5,radius:0.1}]}}
 #[test]fn preview_matches_actual_scalar_and_anchor(){let c=control();let s=SceneProgram{curves:vec![c.clone()],..Default::default()}.prepare(0).unwrap();let samples=c.effective_samples(0,0.5,0.5,0.,1.,101).unwrap();for [x,y] in samples{let v=s.apply(ScenePixel::new([x as f32,0.2,0.3],1.,Gamut::Bt709).unwrap(),0.5,0.5).unwrap();assert_eq!(v.rgb()[0],y as f32);}assert_eq!(s.apply(ScenePixel::new([0.5,0.2,0.3],1.,Gamut::Bt709).unwrap(),0.5,0.5).unwrap().rgb(),[0.5,0.2,0.3]);}
 #[test]fn detail_tile_halo_parity(){let d=DetailControl{filter:TonalDetail{amount:0.4,influence:douno_color::authority::scene::primary::Influence::All,scale:0.18},radius:2};let p=SceneProgram{detail:Some(d),..Default::default()};let prepared=p.prepare(0).unwrap();let mut full=Canvas::new(12,4).unwrap();for i in 0..48{full.pixels[i]=crate::compositor::Pixel::from_straight([0.1+(i%7)as f32*0.1;3],1.)}let mut tile=Canvas::new(8,4).unwrap();tile.reset_region(12,4,2,0,8,4);for y in 0..4{for x in 0..8{tile.pixels[y*8+x]=full.pixels[y*12+x+2]}}full.apply_scene_program(&prepared).unwrap();tile.apply_scene_program(&prepared).unwrap();for y in 0..4{for x in 2..6{for c in 0..3{assert!((tile.pixels[y*8+x].rgb[c]-full.pixels[y*12+x+2].rgb[c]).abs()<2e-6)}}}}
}
