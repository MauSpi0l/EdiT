//! Explicit transfer, primaries and luminance domain, no silent gamut clipping.
//! Matrix product/inversion adapted from FilmCraft crates/color/src/spaces.rs,
//! pinned 9e131cf131a3878d73ef3a853f2ff788e5f2a9c3; see third_party/filmcraft.
use serde::{Serialize,Deserialize};
use crate::advanced::Primaries;
type Mat3=[[f64;3];3];
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Encoding{Srgb,Bt709,Linear,Pq,HlgScene}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSpec{pub encoding:Encoding,pub input_primaries:Primaries,pub working_primaries:Primaries}
#[derive(Clone,Copy,Debug,Serialize)]
#[serde(rename_all="snake_case")]
pub enum Domain{RelativeLinear,AbsoluteLinear10000Nits,HlgSceneRelative}
fn mul(a:&Mat3,b:&Mat3)->Mat3{std::array::from_fn(|i|std::array::from_fn(|j|(0..3).map(|k|a[i][k]*b[k][j]).sum()))}
fn inverse(m:&Mat3)->Option<Mat3>{
 let [[a,b,c],[d,e,f],[g,h,i]]=*m;let det=a*(e*i-f*h)-b*(d*i-f*g)+c*(d*h-e*g);if !det.is_finite()||det.abs()<1e-12{return None}
 Some([[e*i-f*h,c*h-b*i,b*f-c*e],[f*g-d*i,a*i-c*g,c*d-a*f],[d*h-e*g,b*g-a*h,a*e-b*d]].map(|r|r.map(|v|v/det)))
}
fn matrix(p:Primaries)->Mat3{let r=crate::advanced::to_xyz(p,[1.,0.,0.]);let g=crate::advanced::to_xyz(p,[0.,1.,0.]);let b=crate::advanced::to_xyz(p,[0.,0.,1.]);std::array::from_fn(|i|[r[i]as f64,g[i]as f64,b[i]as f64])}
impl SignalSpec{
 pub fn domain(self)->Domain{match self.encoding{Encoding::Pq=>Domain::AbsoluteLinear10000Nits,Encoding::HlgScene=>Domain::HlgSceneRelative,_=>Domain::RelativeLinear}}
 pub fn prepare(self)->Option<Transform>{let m=mul(&inverse(&matrix(self.working_primaries))?,&matrix(self.input_primaries));Some(Transform{encoding:self.encoding,matrix:m,domain:self.domain()})}
}
pub struct Transform{encoding:Encoding,matrix:Mat3,pub domain:Domain}
impl Transform{
 pub fn apply(&self,rgb:[f64;3])->Option<[f64;3]>{
 if rgb.iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return None}
 let x=rgb.map(|v|match self.encoding{Encoding::Linear=>v,Encoding::Srgb=>crate::Transfer::Srgb.decode(v as f32)as f64,Encoding::Bt709=>crate::Transfer::Bt709.decode(v as f32)as f64,Encoding::Pq=>crate::advanced::pq_nits(v as f32)as f64/10000.,Encoding::HlgScene=>crate::advanced::hlg_scene(v as f32)as f64});
 let y=self.matrix.map(|r|r[0]*x[0]+r[1]*x[1]+r[2]*x[2]);y.iter().all(|v|v.is_finite()).then_some(y)
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn neutral_and_wide_gamut_no_clip(){
 let spec=SignalSpec{encoding:Encoding::Linear,input_primaries:Primaries::Rec2020,working_primaries:Primaries::Rec709};let t=spec.prepare().unwrap();let w=t.apply([1.;3]).unwrap();assert!(w.iter().all(|v|(*v-1.).abs()<1e-5));let red=t.apply([1.,0.,0.]).unwrap();assert!(red[0]>1.&&red[1]<0.);
 let pq=SignalSpec{encoding:Encoding::Pq,..spec}.prepare().unwrap();let w=pq.apply([1.;3]).unwrap();assert!(w.iter().all(|v|(*v-1.).abs()<1e-4));
 let hlg=SignalSpec{encoding:Encoding::HlgScene,..spec}.prepare().unwrap();assert!((hlg.apply([0.5;3]).unwrap()[0]-1./12.).abs()<1e-5);
 assert!(t.apply([f64::NAN;3]).is_none());
}}
