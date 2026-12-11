//! Original SDR look operators. All RGB values are linear Rec.709; masks are soft.
use crate::compositor::{Mask,Key,animated,keys_valid};
use serde::{Deserialize,Serialize};
use douno_core::Result;

pub fn luma(x:[f32;3])->f32{0.2126*x[0]+0.7152*x[1]+0.0722*x[2]}
fn smooth(a:f32,b:f32,x:f32)->f32{let t=((x-a)/(b-a)).clamp(0.,1.);t*t*(3.-2.*t)}
fn mix(a:[f32;3],b:[f32;3],t:f32)->[f32;3]{std::array::from_fn(|i|a[i]+(b[i]-a[i])*t)}
/// Compress along the line from neutral of equal luminance. Not an OKLCh mapping.
pub fn gamut(x:[f32;3])->[f32;3]{let y=luma(x);let neutral=y.clamp(0.,1.);let d=x.map(|v|v-y);let mut scale=1f32;for c in d{if c>0.{scale=scale.min((1.-neutral)/c)}else if c<0.{scale=scale.min(-neutral/c)}}d.map(|v|(neutral+v*scale).clamp(0.,1.))}
fn hue(x:[f32;3])->(f32,f32){let hi=x[0].max(x[1]).max(x[2]);let lo=x[0].min(x[1]).min(x[2]);let d=hi-lo;if d<1e-6{return(0.,0.)}let h=if hi==x[0]{(x[1]-x[2])/d}else if hi==x[1]{2.+(x[2]-x[0])/d}else{4.+(x[0]-x[1])/d};((h*60.).rem_euclid(360.),d)}
fn circular(a:f32,b:f32)->f32{((a-b+180.).rem_euclid(360.)-180.).abs()}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]#[serde(default)]
pub struct Look{pub exposure_ev:f32,pub contrast:f32,pub saturation:f32,pub vibrance:f32,pub shadow_tint:[f32;3],pub mid_tint:[f32;3],pub highlight_tint:[f32;3],pub black_lift:f32,pub shoulder:f32,pub warm_protection:f32}
impl Default for Look{fn default()->Self{Self{exposure_ev:0.,contrast:1.,saturation:1.,vibrance:0.,shadow_tint:[0.;3],mid_tint:[0.;3],highlight_tint:[0.;3],black_lift:0.,shoulder:0.,warm_protection:0.}}}
fn valid(v:f32,lo:f32,hi:f32)->bool{v.is_finite()&&(lo..=hi).contains(&v)}
impl Look{pub fn validate(&self)->bool{valid(self.exposure_ev,-4.,4.)&&valid(self.contrast,0.4,2.5)&&valid(self.saturation,0.,3.)&&valid(self.vibrance,-1.,1.)&&valid(self.black_lift,0.,0.2)&&valid(self.shoulder,0.,1.)&&valid(self.warm_protection,0.,1.)&&self.shadow_tint.iter().chain(&self.mid_tint).chain(&self.highlight_tint).all(|&v|valid(v,-0.35,0.35))}
 pub fn prepare(&self)->Prepared{Prepared{look:self.clone(),gain:2f32.powf(self.exposure_ev),ratio:0.18f32.powf(self.contrast)*0.82/(0.82f32.powf(self.contrast)*0.18)}}}
pub struct Prepared{look:Look,gain:f32,ratio:f32}
impl Prepared{pub fn apply(&self,x:[f32;3])->[f32;3]{let l=&self.look;let original=luma(x).max(0.);let mut z=x.map(|v|v*self.gain);let y=luma(z).max(0.); // luminance S-curve, anchored black/white, pivot 0.18
 let v=y.min(1.);let k=l.contrast;let a=v.powf(k);let b=(1.-v).powf(k);let ratio=self.ratio;let shaped=if a+b>0.{a/(a+ratio*b)}else{0.};let mut target=shaped+(y-1.).max(0.);if l.shoulder>0.&&target>0.65{let d=target-0.65;let compressed=0.65+d/(1.+d/0.35);target+=l.shoulder*(compressed-target);}target=l.black_lift+(1.-l.black_lift)*target;
 if y>1e-7{z=z.map(|v|v*target/y)}else{z=[target;3]}
 let (h,c)=hue(x);let warm=(1.-smooth(18.,50.,circular(h,35.)))*smooth(0.015,0.12,c)*l.warm_protection;let sat=(l.saturation+l.vibrance*(1.-c.clamp(0.,1.))).max(0.);let sat=1.+(sat-1.)*(1.-warm);let sh=1.-smooth(0.04,0.45,original);let hi=smooth(0.35,0.90,original);let mid=(1.-sh-hi).max(0.);let tint: [f32;3]=std::array::from_fn(|i|(l.shadow_tint[i]*sh+l.mid_tint[i]*mid+l.highlight_tint[i]*hi)*(1.-warm));let ty=luma(tint);let yz=luma(z);z=std::array::from_fn(|i|yz+(z[i]-yz)*sat+(tint[i]-ty));gamut(z)
}}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(default)]
pub struct Qualifier{pub hue_deg:Option<f32>,pub hue_width:f32,pub min_chroma:f32,pub luma_min:f32,pub luma_max:f32,pub feather:f32,pub invert:bool}
impl Default for Qualifier{fn default()->Self{Self{hue_deg:None,hue_width:45.,min_chroma:0.02,luma_min:0.,luma_max:1.,feather:0.04,invert:false}}}
impl Qualifier{fn validate(&self)->bool{self.hue_deg.is_none_or(|v|valid(v,0.,360.))&&valid(self.hue_width,1.,180.)&&valid(self.min_chroma,0.,1.)&&valid(self.luma_min,0.,1.)&&valid(self.luma_max,self.luma_min,1.)&&valid(self.feather,0.001,0.5)}
 fn coverage(&self,x:[f32;3])->f32{let y=luma(x);let mut a=(if self.luma_min==0.{1.}else{smooth(self.luma_min-self.feather,self.luma_min,y)})*(if self.luma_max==1.{1.}else{1.-smooth(self.luma_max,self.luma_max+self.feather,y)});if let Some(h)=self.hue_deg{let(ang,c)=hue(x);a*=(1.-smooth(self.hue_width*0.75,self.hue_width,circular(h,ang)))*smooth(self.min_chroma,self.min_chroma+0.04,c);}if self.invert{1.-a}else{a}}
}
/// Protection against the full layer, in linear Rec.709 hue/chroma.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtectedColor{pub hue:f32,pub width:f32,pub min_chroma:f32}
impl ProtectedColor{
 fn valid(&self)->bool{valid(self.hue,0.,360.)&&valid(self.width,1.,90.)&&valid(self.min_chroma,0.001,0.5)}
 fn coverage(&self,x:[f32;3])->f32{let(h,c)=hue(x);(1.-smooth(self.width*0.65,self.width,circular(h,self.hue)))*smooth(self.min_chroma*0.5,self.min_chroma,c)}
}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(default)]
pub struct ColorLayer{#[serde(skip_serializing_if="Option::is_none")]pub spatial:Option<crate::spatial_color::Selection>,#[serde(skip_serializing_if="Vec::is_empty")]pub protected_colors:Vec<ProtectedColor>,pub name:String,pub enabled:bool,pub start_frame:u64,pub end_frame:Option<u64>,pub strength:f32,pub strength_keys:Vec<Key>,pub mask_keys:Vec<crate::tracking::MaskKey>,pub mask:Option<Mask>,pub qualifier:Option<Qualifier>,pub look:Look,pub pro:Option<crate::pro_color::ProGrade>}
impl Default for ColorLayer{fn default()->Self{Self{spatial:None,protected_colors:vec![],name:"Adjustment".into(),enabled:true,start_frame:0,end_frame:None,strength:1.,strength_keys:vec![],mask_keys:vec![],mask:None,qualifier:None,look:Look::default(),pro:None}}}
impl ColorLayer{pub fn validate(&self)->bool{self.spatial.as_ref().is_none_or(|s|s.valid())&&self.protected_colors.len()<=8&&self.protected_colors.iter().all(ProtectedColor::valid)&&crate::tracking::valid(&self.mask_keys)&&(self.mask_keys.is_empty()||self.mask.is_some())&&self.name.len()<=128&&self.end_frame.is_none_or(|e|e>self.start_frame)&&valid(self.strength,0.,1.)&&keys_valid(&self.strength_keys,0.,1.)&&self.mask.as_ref().is_none_or(Mask::validate)&&self.qualifier.as_ref().is_none_or(Qualifier::validate)&&self.look.validate()&&self.pro.as_ref().is_none_or(|p|p.valid())}
 pub fn active(&self,frame:u64)->Option<Active<'_>>{if !self.enabled||(self.look==Look::default()&&self.pro.as_ref().is_none_or(|p|*p==crate::pro_color::ProGrade::default()))||frame<self.start_frame||self.end_frame.is_some_and(|e|frame>=e){return None}let strength=animated(&self.strength_keys,frame-self.start_frame,self.strength);if strength<=0.{return None}let mut mask=self.mask.clone();if let Some(m)=&mut mask{m.center=crate::tracking::center(&self.mask_keys,frame,m.center);}let spatial=if let Some(s)=&self.spatial{let m=s.at(frame-self.start_frame)?;Some((m,m.decode()?,s.invert))}else{None};Some(Active{layer:self,strength,prepared:self.look.prepare(),mask,spatial})}}
pub struct Active<'a>{layer:&'a ColorLayer,strength:f32,prepared:Prepared,mask:Option<Mask>,spatial:Option<(&'a crate::raster_mask::RasterMask,Vec<u16>,bool)>}
impl Active<'_>{pub fn apply(&self,x:[f32;3],u:f32,v:f32)->[f32;3]{let protection=self.layer.protected_colors.iter().map(|p|p.coverage(x)).fold(0f32,f32::max);let spatial=self.spatial.as_ref().map_or(1.,|(m,d,invert)|{let v=m.sample(d,u,v);if *invert{1.-v}else{v}});let a=spatial*(1.-protection)*self.strength*self.mask.as_ref().map_or(1.,|m|m.coverage(u,v))*self.layer.qualifier.as_ref().map_or(1.,|q|q.coverage(x));if a<=0.{x}else{let z=if self.layer.look==Look::default(){x}else{self.prepared.apply(x)};mix(x,self.layer.pro.as_ref().map_or(z,|p|p.apply(z)),a)}}}
pub fn validate_stack(stack:&[ColorLayer])->Result<()> {if stack.len()>128||stack.iter().any(|l|!l.validate()){return Err("invalid color layer stack (max 128)".into())}Ok(())}
pub fn active(stack:&[ColorLayer],frame:u64)->Vec<Active<'_>>{stack.iter().filter_map(|l|l.active(frame)).collect()}
pub fn apply_stack(mut x:[f32;3],layers:&[Active<'_>],u:f32,v:f32)->[f32;3]{for l in layers{x=l.apply(x,u,v)}x}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Preset{pub id:String,pub label:String,pub description:String,pub layers:Vec<ColorLayer>}
pub fn catalog()->Result<Vec<Preset>>{let p:Vec<Preset>=serde_json::from_str(include_str!("../../../looks/catalog.json"))?;for x in &p{validate_stack(&x.layers)?;}Ok(p)}
#[cfg(test)]mod tests{use super::*;#[test]fn neutral(){let x=[0.18,0.4,0.65];let y=Look::default().prepare().apply(x);for i in 0..3{assert!((x[i]-y[i]).abs()<1e-5)}}#[test]fn compression(){let x=[1.3,0.2,-0.1];let y=gamut(x);assert!(y.iter().all(|&v|valid(v,0.,1.)));assert!((luma(x)-luma(y)).abs()<1e-5);}#[test]fn boundaries(){let l=ColorLayer{start_frame:10,end_frame:Some(20),look:Look{exposure_ev:0.5,..Default::default()},..Default::default()};assert!(l.active(9).is_none());assert!(l.active(10).is_some());assert!(l.active(20).is_none());}#[test]fn catalog_valid(){let p=catalog().unwrap();assert_eq!(p.len(),36);for v in p{for l in v.layers{let o=l.look.prepare().apply([0.3,0.2,0.1]);assert!(o.iter().all(|&v|valid(v,0.,1.)));}}}}

#[cfg(test)]mod layers_tests{use super::*;#[test]fn mask_and_qualifier(){let layer=ColorLayer{look:Look{exposure_ev:-1.,..Default::default()},qualifier:Some(Qualifier{hue_deg:Some(0.),..Default::default()}),..Default::default()};let a=layer.active(0).unwrap();let red=[0.8,0.1,0.1];let blue=[0.1,0.1,0.8];assert!(luma(a.apply(red,0.5,0.5))<luma(red));assert_eq!(a.apply(blue,0.5,0.5),blue);}#[test]fn disabled_neutral(){assert!(ColorLayer::default().active(0).is_none());}}
/// Reusable corrections, not full looks. The same layer schema is used throughout.
pub fn layer_catalog()->Result<Vec<Preset>>{let p:Vec<Preset>=serde_json::from_str(include_str!("../../../looks/layers.json"))?;for x in &p{validate_stack(&x.layers)?;}Ok(p)}
#[cfg(test)]mod professional_catalog_tests{use super::*;#[test]fn all_catalogs(){let mut all=catalog().unwrap();all.extend(layer_catalog().unwrap());assert_eq!(all.len(),52);for p in all{let layers=active(&p.layers,0);for x in [[0.,0.,0.],[1.,1.,1.],[0.9,0.2,0.01],[0.02,0.4,0.9]]{let y=apply_stack(x,&layers,0.5,0.5);assert!(y.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v)),"{}",p.id);}}}}
/// Beat accents are explicit, editable exposure/vibrance keyframes, not a hidden grading policy.
pub fn rhythm_layer(p:&douno_core::Project,amount:f32)->Result<ColorLayer>{if !valid(amount,0.,1.){return Err("music color amount must be 0..1".into())}p.profile.validate()?;let end=crate::end(p)?;let mut frames=std::collections::BTreeMap::new();frames.insert(0,0f32);let release=(p.profile.fps.num as u64/8).max(1);for b in &p.music_map.beats{if !b.confidence.is_finite()||b.confidence<0.55{continue}let f=p.profile.frame_at(b.sample);if f>=end{continue}frames.entry(f.saturating_sub(2)).or_insert(0.);let a=amount*if b.downbeat_candidate{1.}else{0.45};frames.entry(f).and_modify(|x|*x=x.max(a)).or_insert(a);frames.entry((f+release).min(end)).or_insert(0.);if frames.len()>4096{return Err("music color automation exceeds 4096 keyframes; use shorter sequence".into())}}Ok(ColorLayer{name:"Musical color accents".into(),look:Look{exposure_ev:0.18,vibrance:0.15,shoulder:0.18,..Default::default()},strength_keys:frames.into_iter().map(|(frame,value)|Key{frame,value,ease:crate::compositor::Ease::Smooth}).collect(),..Default::default()})}
