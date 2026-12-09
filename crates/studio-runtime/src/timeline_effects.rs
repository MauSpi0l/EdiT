//! Canonical journal clip effects. Integer authoring avoids nonfinite JSON and
//! preserves Eq for journal replay. Render uses the existing CPU compositor.
use super::*;
use douno_linear_render::{compositor::{Layer,Key,Ease},filmcraft_geom::{Affine,Vec2,Rect}};
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Motion {pub zoom_ppm:u32,pub x_ppm:i32,pub y_ppm:i32,pub rotation_mdeg:i32,pub opacity_ppm:u32,pub exposure_milli_ev:i32,#[serde(default)]pub opacity_keys:Vec<Opacity>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Opacity{pub frame:u64,pub value_ppm:u32,#[serde(default)]pub smooth:bool,#[serde(default,skip_serializing_if="Option::is_none")]pub bezier_ppm:Option<[u32;4]>}
impl Default for Motion{fn default()->Self{Self{zoom_ppm:1000000,x_ppm:0,y_ppm:0,rotation_mdeg:0,opacity_ppm:1000000,exposure_milli_ev:0,opacity_keys:vec![]}}}
impl Motion{
 pub fn validate(&self,frames:u64)->Result<()>{
 if !(50000..=8000000).contains(&self.zoom_ppm)||self.x_ppm.unsigned_abs()>4000000||self.y_ppm.unsigned_abs()>4000000||self.rotation_mdeg.unsigned_abs()>3600000||self.opacity_ppm>1000000||self.exposure_milli_ev.unsigned_abs()>4000||self.opacity_keys.len()>256||self.opacity_keys.iter().any(|k|k.frame>=frames||k.value_ppm>1000000||k.bezier_ppm.is_some_and(|p|p.iter().any(|&x|x>1000000)||p[0]>p[2]))||self.opacity_keys.windows(2).any(|w|w[0].frame>=w[1].frame){return Err(err("Invalid motion or exposure key"))}
 let extra:u64=self.opacity_keys.windows(2).filter(|w|w[0].bezier_ppm.is_some()).map(|w|w[1].frame-w[0].frame-1).sum();if extra+self.opacity_keys.len()as u64>4096{return Err(err("Bezier sample budget"))}
 let m=self.affine();let b=m.bounds(&Rect::new(0.,0.,1.,1.));if m.inverse().is_none()||![b.x,b.y,b.w,b.h].iter().all(|v|v.is_finite()){return Err(err("Invalid FilmCraft affine geometry"))}Ok(())
 }
 /// Normalized authoring-space bounds, not aspect-correct output pixel bounds.
 pub fn affine(&self)->Affine{let z=self.zoom_ppm as f64/1e6;Affine::motion(Vec2::new(0.5+self.x_ppm as f64/1e6,0.5+self.y_ppm as f64/1e6),Vec2::new(z,z),self.rotation_mdeg as f64/1000.,Vec2::new(0.5,0.5))}
 pub fn apply(&self,l:&mut Layer,frames:u64)->Result<()>{self.validate(frames)?;l.zoom*=self.zoom_ppm as f32/1e6;l.position[0]+=self.x_ppm as f32/1e6;l.position[1]+=self.y_ppm as f32/1e6;l.rotation_deg=self.rotation_mdeg as f32/1000.;l.opacity=self.opacity_ppm as f32/1e6;l.exposure_ev=self.exposure_milli_ev as f32/1000.;l.opacity_keys.clear();
 for (i,k) in self.opacity_keys.iter().enumerate(){l.opacity_keys.push(Key{frame:k.frame,value:k.value_ppm as f32/1e6,ease:if k.smooth&&k.bezier_ppm.is_none(){Ease::Smooth}else{Ease::Linear}});if let (Some(p),Some(b))=(k.bezier_ppm,self.opacity_keys.get(i+1)){let p=p.map(|v|v as f64/1e6);for frame in k.frame+1..b.frame{let t=(frame-k.frame)as f64/(b.frame-k.frame)as f64;let u=douno_linear_render::filmcraft_keyframe::cubic_bezier_y_for_x(p[0],p[1],p[2],p[3],t).clamp(0.,1.);let value=(k.value_ppm as f64+(b.value_ppm as f64-k.value_ppm as f64)*u)/1e6;l.opacity_keys.push(Key{frame,value:value as f32,ease:Ease::Linear});}}}Ok(())}
}

#[cfg(test)]mod tests{use super::*;#[test]fn filmcraft_curve_applies_to_existing_compositor(){let mut m=Motion::default();m.opacity_keys=vec![Opacity{frame:0,value_ppm:0,smooth:false,bezier_ppm:Some([420000,0,1000000,1000000])},Opacity{frame:10,value_ppm:1000000,smooth:false,bezier_ppm:None}];let mut l=Layer::default();m.apply(&mut l,11).unwrap();assert_eq!(l.opacity_keys.len(),11);assert!(douno_linear_render::compositor::animated(&l.opacity_keys,5,0.)<0.5);assert_eq!(douno_linear_render::compositor::animated(&l.opacity_keys,10,0.),1.);}}
