//! Editable SDR secondary controls in OKLab and linear Rec.709.
use serde::{Deserialize,Serialize};
use crate::looks::{gamut,luma};
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize,Default)]#[serde(transparent)]
pub struct Curve(pub Vec<[f32;2]>);
impl Curve {
 pub fn valid(&self,lo:f32,hi:f32)->bool{self.0.len()<=128&&self.0.iter().all(|p|p[0].is_finite()&&(0.0..=1.).contains(&p[0])&&p[1].is_finite()&&(lo..=hi).contains(&p[1]))&&self.0.windows(2).all(|w|w[0][0]<w[1][0])}
 pub fn at(&self,x:f32,default:f32)->f32{let p=&self.0;if p.is_empty(){return default}let i=p.partition_point(|v|v[0]<=x);if i==0{return p[0][1]}if i==p.len(){return p[i-1][1]}let(a,b)=(p[i-1],p[i]);a[1]+(b[1]-a[1])*(x-a[0])/(b[0]-a[0])}
 pub fn periodic(&self,x:f32,default:f32)->f32{if self.0.is_empty(){return default}let p=&self.0;let x=x.rem_euclid(1.);let i=p.partition_point(|v|v[0]<=x);if i>0&&i<p.len(){return self.at(x,default)}let a=p[p.len()-1];let b=p[0];let d=1.+b[0]-a[0];if d<1e-7{return b[1]}let xx=if x<a[0]{x+1.}else{x};a[1]+(b[1]-a[1])*(xx-a[0])/d}
}
pub fn lab(x:[f32;3])->[f32;3]{let [r,g,b]=x;let l=(0.41222147*r+0.53633255*g+0.051445995*b).cbrt();let m=(0.2119035*r+0.6806995*g+0.10739696*b).cbrt();let s=(0.08830246*r+0.28171885*g+0.6299787*b).cbrt();[0.21045426*l+0.7936178*m-0.004072047*s,1.9779985*l-2.4285922*m+0.4505937*s,0.025904037*l+0.78277177*m-0.80867577*s]}
pub fn rgb(x:[f32;3])->[f32;3]{let [l,a,b]=x;let u=(l+0.39633778*a+0.21580376*b).powi(3);let v=(l-0.105561346*a-0.06385417*b).powi(3);let w=(l-0.08948418*a-1.2914855*b).powi(3);[4.0767417*u-3.3077116*v+0.23096994*w,-1.268438*u+2.6097574*v-0.3413194*w,-0.0041960863*u-0.7034186*v+1.7076147*w]}
/// Reduce OKLab chroma at fixed L and hue; bounded binary search for SDR gamut.
pub fn perceptual_gamut(mut x:[f32;3])->[f32;3]{x[0]=x[0].clamp(0.,1.);let inside=|r:[f32;3]|r.iter().all(|v|(-0.000001..=1.000001).contains(v));let y=rgb(x);if inside(y){return y.map(|v|v.clamp(0.,1.))}let mut lo=0.;let mut hi=1.;for _ in 0..16{let m=(lo+hi)*0.5;if inside(rgb([x[0],x[1]*m,x[2]*m])){lo=m}else{hi=m}}rgb([x[0],x[1]*lo,x[2]*lo]).map(|v|v.clamp(0.,1.))}
/// Original SDR primaries in normalized linear Rec.709. Independent controls:
/// lift anchors the white endpoint, gamma preserves 0/1, gain scales, offset
/// translates. This is an explicit LGGO definition, not Resolve's private math.
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Primaries{pub lift:[f32;3],pub gamma:[f32;3],pub gain:[f32;3],pub offset:[f32;3]}
impl Default for Primaries{fn default()->Self{Self{lift:[0.;3],gamma:[1.;3],gain:[1.;3],offset:[0.;3]}}}
impl Primaries{
 pub fn neutral(&self)->bool{*self==Self::default()}
 pub fn valid(&self)->bool{self.lift.iter().all(|v|(-0.25..=0.25).contains(v))&&self.gamma.iter().all(|v|(0.25..=4.).contains(v))&&self.gain.iter().all(|v|(0.25..=4.).contains(v))&&self.offset.iter().all(|v|(-0.25..=0.25).contains(v))}
 pub fn apply(&self,x:[f32;3])->[f32;3]{
  if self.neutral(){return x}
  std::array::from_fn(|i|{let t=x[i]+self.lift[i]*(1.-x[i].clamp(0.,1.));let p=if (0.0..=1.).contains(&t){t.powf(1./self.gamma[i])}else{t};p*self.gain[i]+self.offset[i]})
 }
}
/// Local OKLab chromatic warp. Compact C2-support kernel; all anchors are
/// evaluated at the original point (order-independent). Overlap is normalized
/// to avoid amplification. Integer controls preserve journal determinism.
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarpPoint{pub center_ppm:[i32;2],pub delta_ppm:[i32;2],pub radius_ppm:u32}
impl WarpPoint{pub fn valid(&self)->bool{self.center_ppm.iter().all(|v|(-400000..=400000).contains(v))&&self.delta_ppm.iter().all(|v|(-200000..=200000).contains(v))&&(10000..=400000).contains(&self.radius_ppm)}}
pub fn warp_lab(mut x:[f32;3],points:&[WarpPoint])->[f32;3]{
 let mut sum=0.;let mut d=[0.;2];
 for p in points{let a=x[1]-p.center_ppm[0]as f32/1e6;let b=x[2]-p.center_ppm[1]as f32/1e6;let r=a.hypot(b)/(p.radius_ppm as f32/1e6);if r>=1.{continue}let w=(1.-r).powi(4)*(4.*r+1.);sum+=w;for k in 0..2{d[k]+=w*p.delta_ppm[k]as f32/1e6}}
 for k in 0..2{x[k+1]+=d[k]/sum.max(1.);}x
}

#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(default)]
pub struct ProGrade{#[serde(skip_serializing_if="Vec::is_empty")]pub warper:Vec<WarpPoint>,#[serde(skip_serializing_if="Primaries::neutral")]pub primaries:Primaries,pub master:Curve,pub channels:[Curve;3],pub matrix:[[f32;3];3],pub hue_vs_hue:Curve,pub hue_vs_chroma:Curve,pub hue_vs_light:Curve,pub light_vs_chroma:Curve,pub chroma_vs_chroma:Curve,pub chroma_vs_light:Curve,pub zone_ev:[f32;7],pub preserve_warm:f32,pub perceptual_gamut:bool}
impl Default for ProGrade{fn default()->Self{Self{warper:vec![],primaries:Primaries::default(),master:Curve::default(),channels:Default::default(),matrix:[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],hue_vs_hue:Curve::default(),hue_vs_chroma:Curve::default(),hue_vs_light:Curve::default(),light_vs_chroma:Curve::default(),chroma_vs_chroma:Curve::default(),chroma_vs_light:Curve::default(),zone_ev:[0.;7],preserve_warm:0.,perceptual_gamut:true}}}
impl ProGrade{
 pub fn valid(&self)->bool{self.warper.len()<=16&&self.warper.iter().all(WarpPoint::valid)&&self.primaries.valid()&&self.master.valid(0.,1.)&&self.channels.iter().all(|c|c.valid(0.,1.))&&self.matrix.iter().flatten().all(|v|v.is_finite()&&(-3.0..=3.).contains(v))&&self.hue_vs_hue.valid(-180.,180.)&&self.hue_vs_chroma.valid(0.,3.)&&self.hue_vs_light.valid(-0.5,0.5)&&self.light_vs_chroma.valid(0.,3.)&&self.chroma_vs_chroma.valid(0.,3.)&&self.chroma_vs_light.valid(-0.5,0.5)&&self.zone_ev.iter().all(|v|v.is_finite()&&(-3.0..=3.).contains(v))&&(0.0..=1.).contains(&self.preserve_warm)}
 pub fn apply(&self,x:[f32;3])->[f32;3]{if *self==Self::default(){return x}let x=self.primaries.apply(x);let y=luma(x).max(0.);let ev=y.max(0.000001).log2()-0.18f32.log2();let index=(ev+4.).clamp(0.,6.);let i=index.floor() as usize;let ev=self.zone_ev[i]+(self.zone_ev[(i+1).min(6)]-self.zone_ev[i])*(index-i as f32);let z=x.map(|v|v*2f32.powf(ev));let y=luma(z);let mapped=self.master.at(y,y);let z=if y>1e-7{z.map(|v|v*mapped/y)}else{[mapped;3]};let z:[f32;3]=std::array::from_fn(|i|self.matrix[i].iter().zip(z).map(|(a,b)|a*b).sum());let z=std::array::from_fn(|i|self.channels[i].at(z[i],z[i]));let [l,a,b]=lab(z);let c=a.hypot(b);let h=b.atan2(a);let u=(h/std::f32::consts::TAU).rem_euclid(1.);let warm=((u-0.12+0.5).rem_euclid(1.)-0.5).abs();let protect=1.-self.preserve_warm*(1.-warm/0.10).clamp(0.,1.)*(c/0.06).clamp(0.,1.);let nh=h+self.hue_vs_hue.periodic(u,0.).to_radians()*protect;let nc=c*(1.+(self.hue_vs_chroma.periodic(u,1.)*self.light_vs_chroma.at(l,1.)*self.chroma_vs_chroma.at((c/0.4).clamp(0.,1.),1.)-1.)*protect);let nl=l+(self.hue_vs_light.periodic(u,0.)+self.chroma_vs_light.at((c/0.4).clamp(0.,1.),0.))*protect;let v=warp_lab([nl,nc*nh.cos(),nc*nh.sin()],&self.warper);if self.perceptual_gamut{perceptual_gamut(v)}else{gamut(rgb(v))}}
}
#[cfg(test)]mod tests{use super::*;#[test]fn round_trip(){for x in [[0.1,0.3,0.9],[1.,0.,0.],[0.4;3]]{let y=rgb(lab(x));for i in 0..3{assert!((x[i]-y[i]).abs()<0.00001)}}}#[test]fn periodic(){let c=Curve(vec![[0.1,0.],[0.9,1.]]);assert!((c.periodic(0.,0.)-0.5).abs()<1e-5);}#[test]fn neutral(){let x=[0.12,0.8,0.6];assert_eq!(ProGrade::default().apply(x),x);}#[test]fn gamut_range(){let x=perceptual_gamut([0.6,0.8,-0.4]);assert!(x.iter().all(|x|(0.0..=1.).contains(x)));}}

#[cfg(test)]mod primaries_tests{use super::*;
 #[test]fn independent_anchors_and_direction(){let x=[0.0,0.25,1.0];assert_eq!(Primaries::default().apply(x),x);let l=Primaries{lift:[0.1;3],..Default::default()};let y=l.apply(x);assert!((y[0]-0.1).abs()<1e-6&&y[2]==1.);let g=Primaries{gamma:[2.;3],..Default::default()};assert_eq!(g.apply(x),[0.,0.5,1.]);let gain=Primaries{gain:[2.;3],..Default::default()};assert_eq!(gain.apply(x),[0.,0.5,2.]);let o=Primaries{offset:[0.1;3],..Default::default()};assert!((o.apply(x)[1]-0.35).abs()<1e-6);assert!(!Primaries{gamma:[0.;3],..Default::default()}.valid());}
 #[test]fn monotone_and_finite(){let p=Primaries{lift:[-0.2,0.15,0.],gamma:[0.25,4.,1.],gain:[4.,0.25,1.],offset:[0.1,-0.1,0.],};let mut prev=p.apply([0.;3]);for n in 1..=1024{let x=p.apply([n as f32/1024.;3]);assert!(x.iter().zip(prev).all(|(a,b)|a.is_finite()&&*a>=b-1e-6));prev=x;}}
}

#[cfg(test)]mod warp_tests{use super::*;#[test]fn local_support_and_overlap(){let p=WarpPoint{center_ppm:[100000,0],delta_ppm:[0,50000],radius_ppm:100000};assert!(p.valid());let x=[0.5,0.1,0.];let y=warp_lab(x,&[p.clone()]);assert!((y[2]-0.05).abs()<1e-7);assert_eq!(warp_lab(x,&[p.clone(),p.clone()]),y);assert_eq!(warp_lab([0.5,-0.2,0.],&[p]),[0.5,-0.2,0.]);}}
