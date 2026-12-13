//! Declarative journal color programs. SDR graph operators are never run in
//! absolute HDR units. HDR programs operate in linear Rec.2020, 1 = 10000 nits.
use serde::{Serialize,Deserialize};
use douno_core::Result;
use crate::{compositor::{Key,Ease,Mask,Shape,animated},graph::{Graph,Node},looks::{ColorLayer,Look,Qualifier},pro_color::{ProGrade,Curve},tracking::MaskKey};
use douno_color::advanced::Lut3d;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]pub struct KeyValue{pub frame:u64,pub value:i32}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]pub struct Region{pub center_ppm:[u32;2],pub size_ppm:[u32;2],pub feather_ppm:u32,#[serde(default)]pub ellipse:bool,#[serde(default)]pub centers:Vec<Center>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]pub struct Center{pub frame:u64,pub center_ppm:[u32;2]}
impl Region{
 fn compile(&self,frames:u64)->Result<(Mask,Vec<MaskKey>)>{
  if self.center_ppm.iter().any(|v|*v>1000000)||self.size_ppm.iter().any(|v|!(1000..=4000000).contains(v))||self.feather_ppm>1000000||self.centers.len()>256||self.centers.windows(2).any(|w|w[0].frame>=w[1].frame)||self.centers.iter().any(|k|k.frame>=frames||k.center_ppm.iter().any(|v|*v>1000000)){return Err("Invalid grade region".into())}
  Ok((Mask{shape:if self.ellipse{Shape::Ellipse}else{Shape::Rectangle},center:self.center_ppm.map(ppm),size:self.size_ppm.map(ppm),feather:ppm(self.feather_ppm),invert:false},self.centers.iter().map(|k|MaskKey{frame:k.frame,center:k.center_ppm.map(ppm)}).collect()))
 }
}
fn ppm(v:u32)->f32{v as f32/1000000.}
fn keys(k:&[KeyValue],frames:u64,lo:i32,hi:i32,scale:f32)->Result<Vec<Key>>{
 if k.len()>256||k.windows(2).any(|w|w[0].frame>=w[1].frame)||k.iter().any(|x|x.frame>=frames||!(lo..=hi).contains(&x.value)){return Err("Invalid grade keys".into())}
 Ok(k.iter().map(|x|Key{frame:x.frame,value:x.value as f32/scale,ease:Ease::Linear}).collect())
}
// Canonical integer parameters for the visual Studio. The existing Grade variant
// remains byte-compatible with old journals.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default,deny_unknown_fields)]
pub struct VisualGrade{
 #[serde(skip_serializing_if="is_false")]pub calibration_origin:bool,
 #[serde(skip_serializing_if="Vec::is_empty")]pub warper:Vec<crate::pro_color::WarpPoint>,
 #[serde(skip_serializing_if="Option::is_none")]pub spatial:Option<crate::spatial_color::Selection>,
 #[serde(skip_serializing_if="Vec::is_empty")]pub protected_colors:Vec<PaletteColor>,
 #[serde(skip_serializing_if="is_false")]pub auto_origin:bool,
 #[serde(skip_serializing_if="VisualPrimaries::neutral")]pub primaries:VisualPrimaries,
 pub exposure_milli_ev:i32,pub saturation_ppm:u32,pub contrast_ppm:u32,pub vibrance_ppm:i32,
 pub black_lift_ppm:u32,pub shoulder_ppm:u32,pub warm_protection_ppm:u32,
 pub tint_ppm:[[i32;3];3],pub zones_milli_ev:[i32;7],
 pub master_curve_ppm:Vec<[u32;2]>,pub channel_curves_ppm:[Vec<[u32;2]>;3],
 pub matrix_ppm:[[i32;3];3],pub selective_curves:[Vec<[i32;2]>;6],
 pub strength_ppm:u32,pub strength_keys:Vec<KeyValue>,pub qualifier:Option<VisualQualifier>,pub region:Option<Region>,pub invert_region:bool
}
fn is_false(v:&bool)->bool{!*v}
impl Default for VisualGrade{fn default()->Self{Self{
 calibration_origin:false,warper:vec![],spatial:None,protected_colors:vec![],auto_origin:false,primaries:VisualPrimaries::default(),exposure_milli_ev:0,saturation_ppm:1000000,contrast_ppm:1000000,vibrance_ppm:0,black_lift_ppm:0,shoulder_ppm:0,warm_protection_ppm:0,
 tint_ppm:[[0;3];3],zones_milli_ev:[0;7],master_curve_ppm:vec![],channel_curves_ppm:Default::default(),matrix_ppm:[[1000000,0,0],[0,1000000,0],[0,0,1000000]],selective_curves:Default::default(),strength_ppm:1000000,strength_keys:vec![],qualifier:None,region:None,invert_region:false
}}}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct VisualQualifier{pub hue_deg:Option<u32>,pub hue_width_deg:u32,pub min_chroma_ppm:u32,pub luma_min_ppm:u32,pub luma_max_ppm:u32,pub feather_ppm:u32,pub invert:bool}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default,deny_unknown_fields)]
pub struct VisualPrimaries{pub lift_ppm:[i32;3],pub gamma_ppm:[u32;3],pub gain_ppm:[u32;3],pub offset_ppm:[i32;3]}
impl Default for VisualPrimaries{fn default()->Self{Self{lift_ppm:[0;3],gamma_ppm:[1000000;3],gain_ppm:[1000000;3],offset_ppm:[0;3]}}}
impl VisualPrimaries{
 fn neutral(&self)->bool{*self==Self::default()}
 fn compile(&self)->Result<crate::pro_color::Primaries>{
  let p=crate::pro_color::Primaries{lift:self.lift_ppm.map(|v|v as f32/1000000.),gamma:self.gamma_ppm.map(ppm),gain:self.gain_ppm.map(ppm),offset:self.offset_ppm.map(|v|v as f32/1000000.)};
  if !p.valid(){return Err("Visual primary bounds".into())}Ok(p)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct PaletteColor{pub hue_deg:u32,pub width_deg:u32,pub min_chroma_ppm:u32}
impl VisualGrade{
 pub fn compile(&self,frames:u64)->Result<ColorLayer>{
  if self.spatial.as_ref().is_some_and(|s|!s.fits(frames)){return Err("Spatial grade outside clip range".into())}
  let curve=|p:&[[u32;2]]|->Result<Curve>{if p.len()>128||p.iter().flatten().any(|&v|v>1000000){return Err("Visual curve bounds".into())}Ok(Curve(p.iter().map(|x|x.map(ppm)).collect()))};
  let selective=|i:usize|->Result<Curve>{let p=&self.selective_curves[i];if p.len()>128||p.iter().any(|v|!(0..=1000000).contains(&v[0])){return Err("Selective curve bounds".into())}Ok(Curve(p.iter().map(|p|[p[0]as f32/1000000.,p[1]as f32/if i==0{1000.}else{1000000.}]).collect()))};
  let (mut mask,mask_keys)=if let Some(m)=&self.region{let(m,k)=m.compile(frames)?;(Some(m),k)}else{(None,vec![])};
  if self.invert_region{mask.as_mut().ok_or("Inversion requires region")?.invert=true;}
  let qualifier=self.qualifier.as_ref().map(|q|Qualifier{hue_deg:q.hue_deg.map(|v|v as f32),hue_width:q.hue_width_deg as f32,min_chroma:ppm(q.min_chroma_ppm),luma_min:ppm(q.luma_min_ppm),luma_max:ppm(q.luma_max_ppm),feather:ppm(q.feather_ppm),invert:q.invert});
  let tint=self.tint_ppm.map(|v|v.map(|x|x as f32/1000000.));
  let look=Look{exposure_ev:self.exposure_milli_ev as f32/1000.,saturation:ppm(self.saturation_ppm),contrast:ppm(self.contrast_ppm),vibrance:self.vibrance_ppm as f32/1000000.,black_lift:ppm(self.black_lift_ppm),shoulder:ppm(self.shoulder_ppm),warm_protection:ppm(self.warm_protection_ppm),shadow_tint:tint[0],mid_tint:tint[1],highlight_tint:tint[2]};
  let pro=ProGrade{warper:self.warper.clone(),primaries:self.primaries.compile()?,master:curve(&self.master_curve_ppm)?,channels:[curve(&self.channel_curves_ppm[0])?,curve(&self.channel_curves_ppm[1])?,curve(&self.channel_curves_ppm[2])?],matrix:self.matrix_ppm.map(|v|v.map(|x|x as f32/1000000.)),hue_vs_hue:selective(0)?,hue_vs_chroma:selective(1)?,hue_vs_light:selective(2)?,light_vs_chroma:selective(3)?,chroma_vs_chroma:selective(4)?,chroma_vs_light:selective(5)?,zone_ev:self.zones_milli_ev.map(|v|v as f32/1000.),preserve_warm:ppm(self.warm_protection_ppm),..Default::default()};
  let protected_colors=self.protected_colors.iter().map(|p|crate::looks::ProtectedColor{hue:p.hue_deg as f32,width:p.width_deg as f32,min_chroma:ppm(p.min_chroma_ppm)}).collect();
  let layer=ColorLayer{spatial:self.spatial.clone(),protected_colors,look,pro:Some(pro),mask,mask_keys,qualifier,strength:ppm(self.strength_ppm),strength_keys:keys(&self.strength_keys,frames,0,1000000,1000000.)?,..Default::default()};
  if !layer.validate(){return Err("Visual grade out of bounds".into())}Ok(layer)
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="op",rename_all="snake_case",deny_unknown_fields)]pub enum GradeNode{
 Visual{input:usize,grade:Box<VisualGrade>},
 Grade{input:usize,exposure_milli_ev:i32,saturation_ppm:u32,contrast_ppm:u32,strength_ppm:u32,#[serde(default)]strength_keys:Vec<KeyValue>,#[serde(default)]master_curve_ppm:Vec<[u32;2]>,#[serde(default)]channel_curves_ppm:[Vec<[u32;2]>;3],#[serde(default)]hue_deg:Option<u32>,#[serde(default)]region:Option<Region>},
 Mix{a:usize,b:usize,weight_ppm:u32}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="domain",rename_all="snake_case",deny_unknown_fields)]pub enum Program{
 Sdr{nodes:Vec<GradeNode>,output:usize,#[serde(default)]lut_cube:Option<String>},
 Hdr{exposure_milli_ev:i32,#[serde(default)]exposure_keys:Vec<KeyValue>,#[serde(default)]region:Option<Region>},
 HdrAdvanced{exposure_milli_ev:i32,#[serde(default)]exposure_keys:Vec<KeyValue>,zone_milli_ev:[i32;3],saturation_ppm:u32,#[serde(default)]region:Option<Region>}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(tag="domain",rename_all="snake_case")]pub enum Compiled{
 Sdr{graph:Graph,lut:Option<Lut3d>},
 Hdr{exposure_ev:f32,keys:Vec<Key>,mask:Option<Mask>,centers:Vec<MaskKey>},
 HdrAdvanced{exposure_ev:f32,keys:Vec<Key>,zone_ev:[f32;3],saturation:f32,mask:Option<Mask>,centers:Vec<MaskKey>}
}
impl Program{
 pub fn compile(&self,frames:u64)->Result<Compiled>{
  if frames==0{return Err("Empty grade interval".into())}
  match self{
   Self::Sdr{nodes,output,lut_cube}=>{
    if nodes.len()>32{return Err("Grade node budget".into())}
    let mut graph=Graph{nodes:vec![],output:*output};
    for n in nodes{graph.nodes.push(match n{
     GradeNode::Visual{input,grade}=>Node::Grade{input:*input,layer:grade.compile(frames)?},
     GradeNode::Mix{a,b,weight_ppm}=>Node::Mix{a:*a,b:*b,weight:ppm(*weight_ppm),mask:None},
     GradeNode::Grade{input,exposure_milli_ev,saturation_ppm,contrast_ppm,strength_ppm,strength_keys,master_curve_ppm,channel_curves_ppm,hue_deg,region}=>{
      let curve=|p:&[[u32;2]]|->Result<Curve>{if p.len()>128||p.iter().flatten().any(|v|*v>1000000){return Err("Grade curve bounds".into())}Ok(Curve(p.iter().map(|x|x.map(ppm)).collect()))};
      let pro=ProGrade{master:curve(master_curve_ppm)?,channels:[curve(&channel_curves_ppm[0])?,curve(&channel_curves_ppm[1])?,curve(&channel_curves_ppm[2])?],..Default::default()};
      let(mask,mask_keys)=if let Some(m)=region{let(m,k)=m.compile(frames)?;(Some(m),k)}else{(None,vec![])};
      let layer=ColorLayer{strength:ppm(*strength_ppm),strength_keys:keys(strength_keys,frames,0,1000000,1000000.)?,mask,mask_keys,qualifier:hue_deg.map(|h|Qualifier{hue_deg:Some(h as f32),..Default::default()}),look:Look{exposure_ev:*exposure_milli_ev as f32/1000.,saturation:ppm(*saturation_ppm),contrast:ppm(*contrast_ppm),..Default::default()},pro:Some(pro),..Default::default()};
      Node::Grade{input:*input,layer}
     }
    })}
    graph.validate()?;
    let lut=if let Some(t)=lut_cube{if t.len()>24000{return Err("Inline LUT budget".into())}let l=Lut3d::parse(t)?;if l.size>9{return Err("Inline LUT max 9 cubed".into())}Some(l)}else{None};
    Ok(Compiled::Sdr{graph,lut})
   },
   Self::Hdr{exposure_milli_ev,exposure_keys,region}=>{
    if !(-4000..=4000).contains(exposure_milli_ev){return Err("HDR exposure bounds".into())}
    let(mask,centers)=if let Some(m)=region{let(m,k)=m.compile(frames)?;(Some(m),k)}else{(None,vec![])};
    Ok(Compiled::Hdr{exposure_ev:*exposure_milli_ev as f32/1000.,keys:keys(exposure_keys,frames,-4000,4000,1000.)?,mask,centers})
   },
   Self::HdrAdvanced{exposure_milli_ev,exposure_keys,zone_milli_ev,saturation_ppm,region}=>{
    if !(-4000..=4000).contains(exposure_milli_ev)||zone_milli_ev.iter().any(|v|!(-2000..=2000).contains(v))||*saturation_ppm>2000000{return Err("HDR advanced bounds".into())}
    let(mask,centers)=if let Some(m)=region{let(m,k)=m.compile(frames)?;(Some(m),k)}else{(None,vec![])};
    Ok(Compiled::HdrAdvanced{exposure_ev:*exposure_milli_ev as f32/1000.,keys:keys(exposure_keys,frames,-4000,4000,1000.)?,zone_ev:zone_milli_ev.map(|v|v as f32/1000.),saturation:ppm(*saturation_ppm),mask,centers})
   }
  }
 }
}
pub enum Prepared<'a>{Sdr{graph:crate::graph::Prepared<'a>,lut:Option<&'a Lut3d>},Hdr{gain:f32,mask:Option<Mask>},HdrAdvanced{exposure_ev:f32,zone_ev:[f32;3],saturation:f32,mask:Option<Mask>}}
impl Compiled{
 pub fn is_hdr(&self)->bool{matches!(self,Self::Hdr{..}|Self::HdrAdvanced{..})}
 pub fn valid(&self)->bool{match self{Self::Sdr{graph,lut}=>graph.validate().is_ok()&&lut.as_ref().is_none_or(|l|(2..=9).contains(&l.size)&&l.data.len()==l.size.pow(3)&&l.min.iter().zip(l.max).all(|(a,b)|a.is_finite()&&b.is_finite()&&*a<b)&&l.data.iter().flatten().all(|v|v.is_finite()&&(0.0..=1.).contains(v))),Self::Hdr{exposure_ev,keys,mask,centers}=>exposure_ev.is_finite()&&(-4.0..=4.).contains(exposure_ev)&&crate::compositor::keys_valid(keys,-4.,4.)&&mask.as_ref().is_none_or(Mask::validate)&&crate::tracking::valid(centers)&&(centers.is_empty()||mask.is_some()),Self::HdrAdvanced{exposure_ev,keys,zone_ev,saturation,mask,centers}=>exposure_ev.is_finite()&&(-4.0..=4.).contains(exposure_ev)&&crate::compositor::keys_valid(keys,-4.,4.)&&zone_ev.iter().all(|v|v.is_finite()&&(-2.0..=2.).contains(v))&&saturation.is_finite()&&(0.0..=2.).contains(saturation)&&mask.as_ref().is_none_or(Mask::validate)&&crate::tracking::valid(centers)&&(centers.is_empty()||mask.is_some())}}
 pub fn prepare(&self,frame:u64)->Prepared<'_>{match self{Self::Sdr{graph,lut}=>Prepared::Sdr{graph:graph.prepare(frame),lut:lut.as_ref()},Self::Hdr{exposure_ev,keys,mask,centers}=>{let mut mask=mask.clone();if let Some(m)=&mut mask{m.center=crate::tracking::center(centers,frame,m.center)}Prepared::Hdr{gain:2f32.powf(animated(keys,frame,*exposure_ev)),mask}},Self::HdrAdvanced{exposure_ev,keys,zone_ev,saturation,mask,centers}=>{let mut mask=mask.clone();if let Some(m)=&mut mask{m.center=crate::tracking::center(centers,frame,m.center)}Prepared::HdrAdvanced{exposure_ev:animated(keys,frame,*exposure_ev),zone_ev:*zone_ev,saturation:*saturation,mask}}}}
}
// Continuous three-zone weights in absolute luminance; no display clamp.
fn smooth(a:f32,b:f32,x:f32)->f32{let t=((x-a)/(b-a)).clamp(0.,1.);t*t*(3.-2.*t)}
fn luminance(x:[f32;3])->f32{0.2627*x[0]+0.6780*x[1]+0.0593*x[2]}
impl Prepared<'_>{
 pub fn apply(&self,x:[f32;3],u:f32,v:f32)->[f32;3]{self.apply_lut_strength(x,u,v,1.)}
 pub fn apply_lut_strength(&self,x:[f32;3],u:f32,v:f32,strength:f32)->[f32;3]{match self{
  Self::Sdr{graph,lut}=>{let x=graph.apply(x,u,v);if let Some(l)=lut{if strength==0.{return x}let y=l.sample(x.map(crate::compositor::encode709)).map(|x|douno_color::Transfer::Bt709.decode(x));if strength==1.{y}else{std::array::from_fn(|i|x[i]+strength*(y[i]-x[i]))}}else{x}},
  Self::Hdr{gain,mask}=>{let a=mask.as_ref().map_or(1.,|m|m.coverage(u,v));x.map(|v|v*(1.+a*(gain-1.)))},
  Self::HdrAdvanced{exposure_ev,zone_ev,saturation,mask}=>{
   let a=mask.as_ref().map_or(1.,|m|m.coverage(u,v));if a==0.||(*exposure_ev==0.&&*zone_ev==[0.;3]&&*saturation==1.){return x}
   let y=luminance(x);let nits=y.max(0.)*10000.;let low=1.-smooth(20.,100.,nits);let high=smooth(203.,1000.,nits);let mid=1.-low-high;
   let gain=2f32.powf(*exposure_ev+low*zone_ev[0]+mid*zone_ev[1]+high*zone_ev[2]);
   x.map(|v|{let graded=(y+(v-y)* *saturation)*gain;v+a*(graded-v)})
  }
 }}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn hdr_no_clipping_and_keyframes(){let p=Program::Hdr{exposure_milli_ev:0,exposure_keys:vec![KeyValue{frame:0,value:0},KeyValue{frame:10,value:1000}],region:None}.compile(11).unwrap();assert_eq!(p.prepare(10).apply([0.8,0.4,0.2],0.5,0.5),[1.6,0.8,0.4]);assert!((p.prepare(5).apply([0.1;3],0.5,0.5)[0]-0.1*2f32.sqrt()).abs()<1e-6);}
 #[test]fn advanced_zones_and_headroom(){let p=Program::HdrAdvanced{exposure_milli_ev:0,exposure_keys:vec![],zone_milli_ev:[1000,0,1000],saturation_ppm:1000000,region:None}.compile(10).unwrap();assert!(p.is_hdr()&&p.valid());let g=p.prepare(0);for (x,y) in [(0.001,0.002),(0.015,0.015),(0.15,0.30),(0.8,1.6)]{assert!((g.apply([x;3],0.5,0.5)[0]-y).abs()<1e-6);}}
 #[test]fn advanced_neutral_and_saturation(){let make=|saturation_ppm|Program::HdrAdvanced{exposure_milli_ev:0,exposure_keys:vec![],zone_milli_ev:[0;3],saturation_ppm,region:None};let x=[0.4,0.2,-0.01];let p=make(1000000).compile(1).unwrap();assert_eq!(p.prepare(0).apply(x,0.,0.),x);let p=make(0).compile(1).unwrap();let g=p.prepare(0).apply(x,0.,0.);assert!(g.iter().all(|v|(*v-luminance(x)).abs()<1e-6));assert!(make(2000001).compile(1).is_err());}
 #[test]fn visual_neutral_and_bounds(){
  let build=|grade|Program::Sdr{nodes:vec![GradeNode::Visual{input:0,grade:Box::new(grade)}],output:1,lut_cube:None};
  let x=[0.18,0.3,0.5];let p=build(VisualGrade::default()).compile(10).unwrap();assert_eq!(p.prepare(0).apply(x,0.5,0.5),x);
  let g=VisualGrade{exposure_milli_ev:1000,..Default::default()};let p=build(g).compile(10).unwrap();assert!(p.prepare(0).apply(x,0.5,0.5)[0]>x[0]);
  assert!(build(VisualGrade{contrast_ppm:0,..Default::default()}).compile(1).is_err());
  assert!(build(VisualGrade{master_curve_ppm:vec![[500000,0],[100000,0]],..Default::default()}).compile(1).is_err());
  assert!(build(VisualGrade{invert_region:true,..Default::default()}).compile(1).is_err());
 }
 #[test]fn visual_region_and_keyframes(){
  let p=Program::Sdr{nodes:vec![GradeNode::Visual{input:0,grade:Box::new(VisualGrade{exposure_milli_ev:1000,strength_keys:vec![KeyValue{frame:0,value:0},KeyValue{frame:2,value:1000000}],region:Some(Region{center_ppm:[500000;2],size_ppm:[200000;2],feather_ppm:0,ellipse:false,centers:vec![]}),..Default::default()})}],output:1,lut_cube:None}.compile(3).unwrap();
  let x=[0.18;3];assert_eq!(p.prepare(0).apply(x,0.5,0.5),x);assert_eq!(p.prepare(2).apply(x,0.0,0.0),x);assert!(p.prepare(2).apply(x,0.5,0.5)[0]>x[0]);
 }
 #[test]fn cycle_rejected(){assert!(Program::Sdr{nodes:vec![GradeNode::Mix{a:1,b:0,weight_ppm:1000000}],output:1,lut_cube:None}.compile(10).is_err());}
}
