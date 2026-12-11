//! Declarative journal color programs. SDR graph operators are never run in
//! absolute HDR units. The HDR variant applies only bounded linear exposure.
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
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="op",rename_all="snake_case",deny_unknown_fields)]pub enum GradeNode{
 Grade{input:usize,exposure_milli_ev:i32,saturation_ppm:u32,contrast_ppm:u32,strength_ppm:u32,#[serde(default)]strength_keys:Vec<KeyValue>,#[serde(default)]master_curve_ppm:Vec<[u32;2]>,#[serde(default)]channel_curves_ppm:[Vec<[u32;2]>;3],#[serde(default)]hue_deg:Option<u32>,#[serde(default)]region:Option<Region>},
 Mix{a:usize,b:usize,weight_ppm:u32}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="domain",rename_all="snake_case",deny_unknown_fields)]pub enum Program{
 Sdr{nodes:Vec<GradeNode>,output:usize,#[serde(default)]lut_cube:Option<String>},
 Hdr{exposure_milli_ev:i32,#[serde(default)]exposure_keys:Vec<KeyValue>,#[serde(default)]region:Option<Region>}
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(tag="domain",rename_all="snake_case")]pub enum Compiled{
 Sdr{graph:Graph,lut:Option<Lut3d>},
 Hdr{exposure_ev:f32,keys:Vec<Key>,mask:Option<Mask>,centers:Vec<MaskKey>}
}
impl Program{
 pub fn compile(&self,frames:u64)->Result<Compiled>{
  if frames==0{return Err("Empty grade interval".into())}
  match self{
   Self::Sdr{nodes,output,lut_cube}=>{
    if nodes.len()>32{return Err("Grade node budget".into())}
    let mut graph=Graph{nodes:vec![],output:*output};
    for n in nodes{graph.nodes.push(match n{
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
   }
  }
 }
}
pub enum Prepared<'a>{Sdr{graph:crate::graph::Prepared<'a>,lut:Option<&'a Lut3d>},Hdr{gain:f32,mask:Option<Mask>}}
impl Compiled{
 pub fn is_hdr(&self)->bool{matches!(self,Self::Hdr{..})}
 pub fn valid(&self)->bool{match self{Self::Sdr{graph,lut}=>graph.validate().is_ok()&&lut.as_ref().is_none_or(|l|(2..=9).contains(&l.size)&&l.data.len()==l.size.pow(3)&&l.min.iter().zip(l.max).all(|(a,b)|a.is_finite()&&b.is_finite()&&*a<b)&&l.data.iter().flatten().all(|v|v.is_finite()&&(0.0..=1.).contains(v))),Self::Hdr{exposure_ev,keys,mask,centers}=>exposure_ev.is_finite()&&(-4.0..=4.).contains(exposure_ev)&&crate::compositor::keys_valid(keys,-4.,4.)&&mask.as_ref().is_none_or(Mask::validate)&&crate::tracking::valid(centers)&&(centers.is_empty()||mask.is_some())}}
 pub fn prepare(&self,frame:u64)->Prepared<'_>{match self{Self::Sdr{graph,lut}=>Prepared::Sdr{graph:graph.prepare(frame),lut:lut.as_ref()},Self::Hdr{exposure_ev,keys,mask,centers}=>{let mut mask=mask.clone();if let Some(m)=&mut mask{m.center=crate::tracking::center(centers,frame,m.center)}Prepared::Hdr{gain:2f32.powf(animated(keys,frame,*exposure_ev)),mask}}}}
}
impl Prepared<'_>{
 pub fn apply(&self,x:[f32;3],u:f32,v:f32)->[f32;3]{match self{
  Self::Sdr{graph,lut}=>{let x=graph.apply(x,u,v);if let Some(l)=lut{l.sample(x.map(crate::compositor::encode709)).map(|x|douno_color::Transfer::Bt709.decode(x))}else{x}},
  Self::Hdr{gain,mask}=>{let a=mask.as_ref().map_or(1.,|m|m.coverage(u,v));x.map(|v|v*(1.+a*(gain-1.)))}
 }}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn hdr_no_clipping_and_keyframes(){let p=Program::Hdr{exposure_milli_ev:0,exposure_keys:vec![KeyValue{frame:0,value:0},KeyValue{frame:10,value:1000}],region:None}.compile(11).unwrap();assert_eq!(p.prepare(10).apply([0.8,0.4,0.2],0.5,0.5),[1.6,0.8,0.4]);assert!((p.prepare(5).apply([0.1;3],0.5,0.5)[0]-0.1*2f32.sqrt()).abs()<1e-6);}
 #[test]fn cycle_rejected(){assert!(Program::Sdr{nodes:vec![GradeNode::Mix{a:1,b:0,weight_ppm:1000000}],output:1,lut_cube:None}.compile(10).is_err());}
}
