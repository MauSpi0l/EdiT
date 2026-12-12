//! Versioned, integer-authored kinetic typography. Runtime expands to existing vector Scalar curves.
use super::*;
use serde::{Deserialize,Serialize};
use std::collections::{BTreeMap,BTreeSet};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Unit{Cluster,Word,Title}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Order{Forward,Reverse,Seeded}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Falloff{Hard,Ramp,Triangle,SmoothRamp,ReverseRamp}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Ease{Linear,Smooth,CubicOut,CubicIn,CubicInOut}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Axis{pub tag:String,pub milli:i32}
#[derive(Clone,Debug,Serialize)]pub struct AxisInfo{pub tag:String,pub min:i32,pub default:i32,pub max:i32}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Animator{pub unit:Unit,pub order:Order,pub seed:u32,pub range:[u16;2],pub falloff:Falloff,pub amount:u16,pub start:u16,pub duration:u16,pub stagger:u16,pub ease:Ease,pub offset:[i32;2],pub scale:u16,pub rotation:i32,pub opacity:u16}
impl Default for Animator{fn default()->Self{Self{unit:Unit::Cluster,order:Order::Forward,seed:42,range:[0,1000],falloff:Falloff::Hard,amount:1000,start:0,duration:14,stagger:2,ease:Ease::CubicOut,offset:[0,80],scale:1000,rotation:0,opacity:0}}}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Style{pub schema:u32,#[serde(default,skip_serializing_if="Option::is_none")]pub object:Option<ObjectTransform>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub position_keys:Vec<PositionKey>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub features:Vec<String>,#[serde(default,skip_serializing_if="String::is_empty")]pub language:String,#[serde(default,skip_serializing_if="Option::is_none")]pub spatial:Option<douno_linear_render::spatial_title::Config>,#[serde(default,skip_serializing_if="Option::is_none")]pub appearance:Option<Appearance>,#[serde(default,skip_serializing_if="Option::is_none")]pub font_sha256:Option<String>,pub rgb:[u8;3],pub plate:u16,pub size:u16,pub tracking:i32,pub position:[i32;2],pub opacity:u16,pub kern:bool,pub liga:bool,pub axes:Vec<Axis>,pub animators:Vec<Animator>}
impl Default for Style{fn default()->Self{Self{schema:1,object:None,position_keys:vec![],features:vec![],language:String::new(),spatial:None,appearance:None,font_sha256:None,rgb:[248;3],plate:0,size:64,tracking:0,position:[0,0],opacity:1000,kern:true,liga:true,axes:vec![],animators:vec![]}}}
impl Style{
 pub fn valid(&self)->bool{let mut tags=BTreeSet::new();self.schema==1&&self.object.as_ref().is_none_or(ObjectTransform::valid)&&self.position_keys.len()<=32&&self.position_keys.windows(2).all(|w|w[0].frame<w[1].frame)&&self.position_keys.iter().all(|k|k.frame<600&&k.position.iter().all(|x|(-1500..=1500).contains(x)))&&self.features.len()<=FEATURES.len()&&self.features.iter().all(|v|FEATURES.contains(&v.as_str()))&&self.features.iter().collect::<BTreeSet<_>>().len()==self.features.len()&&self.language.len()<=35&&self.language.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')&&self.spatial.as_ref().is_none_or(|s|s.valid())&&self.appearance.as_ref().is_none_or(Appearance::valid)&&self.font_sha256.as_ref().is_none_or(|s|s.len()==64&&s.bytes().all(|v|v.is_ascii_hexdigit()))&&self.plate<=1000&&(10..=600).contains(&self.size)&&(-50..=300).contains(&self.tracking)&&self.position.iter().all(|v|(-1500..=1500).contains(v))&&self.opacity<=1000&&self.axes.len()<=16&&self.axes.iter().all(|a|a.tag.len()==4&&a.tag.bytes().all(|b|b.is_ascii_alphanumeric()||b==b' ')&&tags.insert(&a.tag)&&(-10000000..=10000000).contains(&a.milli))&&self.animators.len()<=4&&self.animators.iter().all(|a|a.range[0]<a.range[1]&&a.range[1]<=1000&&a.amount<=1000&&a.start<=600&&a.duration>0&&a.duration<=600&&a.stagger<=60&&a.offset.iter().all(|v|(-2000..=2000).contains(v))&&(10..=3000).contains(&a.scale)&&(-360000..=360000).contains(&a.rotation)&&a.opacity<=1000)}
}
pub fn axes(bytes:&[u8])->Result<Vec<AxisInfo>>{let f=ttf_parser::Face::parse(bytes,0).map_err(|_|err("Invalid font"))?;Ok(f.variation_axes().into_iter().map(|a|AxisInfo{tag:String::from_utf8_lossy(&a.tag.to_bytes()).into_owned(),min:(a.min_value*1000.).ceil()as i32,default:(a.def_value*1000.).round()as i32,max:(a.max_value*1000.).floor()as i32}).collect())}
pub fn configure(face:&mut ttf_parser::Face<'_>,style:&Style)->Result<()>{
 if !style.valid(){return Err(err("Invalid typography style"))}
 for a in &style.axes{let tag=ttf_parser::Tag::from_bytes(a.tag.as_bytes().try_into()?);let axis=face.variation_axes().into_iter().find(|x|x.tag==tag).ok_or("Font does not support selected variation axis")?;let v=a.milli as f32/1000.;if v<axis.min_value||v>axis.max_value||face.set_variation(tag,v).is_none(){return Err(err("Variation axis outside font range"))}}Ok(())
}
pub fn journal_axes(j:&Path)->Result<Vec<AxisInfo>>{let(_,p,_)=commands::render_snapshot(j)?;let path=font(&p)?;if fs::metadata(&path)?.len()>32*MIB{return Err(err("Font budget"))}axes(&fs::read(path)?)}
#[derive(Clone,Copy,Debug)]pub struct GlyphBox{pub cluster:usize,pub bounds:[f32;4]}
#[derive(Clone,Copy,Debug)]struct Selection{rank:usize,weight:f32,pivot:[f32;2]}
#[derive(Clone,Copy,Debug)]pub struct Transform{pub center:[f32;2],pub scale:f32,pub angle:f32,pub opacity:f32}
fn noise(mut x:u32)->u32{x^=x>>16;x=x.wrapping_mul(0x7feb352d);x^=x>>15;x=x.wrapping_mul(0x846ca68b);x^(x>>16)}
fn word_ids(text:&str)->BTreeMap<usize,usize>{let mut ids=BTreeMap::new();let mut word=0;let mut was_space=true;for(i,c)in text.char_indices(){if c.is_whitespace(){was_space=true;}else{if was_space{word+=1;was_space=false;}ids.insert(i,word);}}ids}
pub fn cluster_tracking(clusters:&[usize],tracking:i32,em:u16)->BTreeMap<usize,f32>{let mut out=BTreeMap::new();let mut step=0;for &c in clusters{if !out.contains_key(&c){out.insert(c,step as f32*tracking as f32*f32::from(em)/1000.);step+=1;}}out}
pub struct Plan{selectors:Vec<Vec<Selection>>}
impl Plan{
 pub fn new(text:&str,glyphs:&[GlyphBox],style:&Style)->Self{
 let words=word_ids(text);let mut selectors=vec![];
 for a in &style.animators{let mut groups=Vec::<(usize,[f32;4])>::new();let mut member=vec![];for g in glyphs{let id=match a.unit{Unit::Title=>0,Unit::Cluster=>g.cluster,Unit::Word=>*words.get(&g.cluster).unwrap_or(&0)};let k=if let Some(i)=groups.iter().position(|v|v.0==id){let b=&mut groups[i].1;b[0]=b[0].min(g.bounds[0]);b[1]=b[1].min(g.bounds[1]);b[2]=b[2].max(g.bounds[2]);b[3]=b[3].max(g.bounds[3]);i}else{groups.push((id,g.bounds));groups.len()-1};member.push(k);}
 let n=groups.len();let mut order:Vec<_>=(0..n).collect();match a.order{Order::Forward=>{},Order::Reverse=>order.reverse(),Order::Seeded=>order.sort_by_key(|&i|(noise(a.seed^(i as u32)),i))}
 let mut ranks=vec![0;n];for(i,&k)in order.iter().enumerate(){ranks[k]=i;}
 let mut chosen:Vec<_>=(0..n).filter(|&i|{let p=(i as f32+0.5)*1000./n as f32;p>=a.range[0]as f32&&p<a.range[1]as f32}).collect();chosen.sort_by_key(|&i|ranks[i]);let selected:BTreeMap<_,_>=chosen.iter().enumerate().map(|(r,&i)|(i,r)).collect();
 selectors.push(member.iter().map(|&k|{let p=(k as f32+0.5)*1000./n as f32;let q=((p-a.range[0]as f32)/(a.range[1]-a.range[0])as f32).clamp(0.,1.);let weight=if selected.contains_key(&k){(match a.falloff{Falloff::Hard=>1.,Falloff::Ramp=>q,Falloff::Triangle=>1.-(2.*q-1.).abs(),Falloff::SmoothRamp=>q*q*(3.-2.*q),Falloff::ReverseRamp=>1.-q})*a.amount as f32/1000.}else{0.};let b=groups[k].1;Selection{rank:*selected.get(&k).unwrap_or(&0),weight,pivot:[(b[0]+b[2])*0.5,(b[1]+b[3])*0.5]}}).collect());
 }Self{selectors}
 }
 pub fn evaluate(&self,style:&Style,i:usize,center:[f32;2],frame:u64)->Transform{
 // Compose each selected transform in animator order; pivot remains in the original title coordinate system.
 let mut t=Transform{center,scale:1.,angle:0.,opacity:1.};
 for(a,sel)in style.animators.iter().zip(&self.selectors){let s=sel[i];if s.weight==0.{continue}let start=u64::from(a.start)+s.rank as u64*u64::from(a.stagger);let u=(frame.saturating_sub(start)as f32/f32::from(a.duration)).clamp(0.,1.);let ease=match a.ease{Ease::Linear=>u,Ease::Smooth=>u*u*(3.-2.*u),Ease::CubicOut=>1.-(1.-u).powi(3),Ease::CubicIn=>u.powi(3),Ease::CubicInOut=>if u<0.5{4.*u.powi(3)}else{1.-(-2.*u+2.).powi(3)/2.}};let k=s.weight*(1.-ease);let scale=1.+(a.scale as f32/1000.-1.)*k;let angle=a.rotation as f32/1000.*k;let (sin,cos)=angle.to_radians().sin_cos();let dx=t.center[0]-s.pivot[0];let dy=t.center[1]-s.pivot[1];t.center=[s.pivot[0]+scale*(cos*dx-sin*dy)+a.offset[0]as f32/1000.*k,s.pivot[1]+scale*(sin*dx+cos*dy)+a.offset[1]as f32/1000.*k];t.scale*=scale;t.angle+=angle;t.opacity*=1.+(a.opacity as f32/1000.-1.)*k;
 }t
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn kinetic_cluster_word_and_range(){let glyphs=[GlyphBox{cluster:0,bounds:[0.,0.,0.1,0.1]},GlyphBox{cluster:0,bounds:[0.1,0.,0.2,0.1]},GlyphBox{cluster:2,bounds:[0.3,0.,0.4,0.1]},GlyphBox{cluster:4,bounds:[0.5,0.,0.6,0.1]}];let mut s=Style::default();let mut a=Animator::default();a.rotation=90000;a.scale=500;a.duration=10;a.stagger=3;s.animators.push(a.clone());let p=Plan::new("abc d",&glyphs,&s);let x=p.evaluate(&s,0,[0.05,0.05],0);let y=p.evaluate(&s,1,[0.15,0.05],0);assert!((x.center[0]-y.center[0]).abs()<1e-6);assert!(((x.center[1]-y.center[1]).abs()-0.05).abs()<1e-6);assert_eq!(x.opacity,y.opacity);assert_eq!(p.evaluate(&s,0,[0.05,0.05],10).opacity,1.);assert!(p.evaluate(&s,2,[0.35,0.05],10).opacity<1.);a.unit=Unit::Word;a.range=[0,500];a.order=Order::Seeded;s.animators=vec![a];let p=Plan::new("abc d",&glyphs,&s);assert_eq!(p.evaluate(&s,3,[0.55,0.05],0).opacity,1.);assert_eq!(p.evaluate(&s,0,[0.05,0.05],0).opacity,0.);let t=cluster_tracking(&[0,0,2,4],100,1000);assert_eq!(t[&0],0.);assert_eq!(t[&2],100.);}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]pub enum Fill{Solid,Gradient,Video}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]pub enum Reveal{None,Left,Right,Top,Bottom}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Appearance{pub fill:Fill,pub gradient:[u8;3],pub angle:i32,pub stroke:u16,pub stroke_rgb:[u8;3],pub shadow:u16,pub shadow_offset:[i32;2],pub shadow_rgb:[u8;3],pub reveal:Reveal,pub reveal_frames:u16,pub feather:u16,pub backdrop:[u8;3],pub arc:i32}
impl Default for Appearance{fn default()->Self{Self{fill:Fill::Solid,gradient:[112,93,238],angle:0,stroke:0,stroke_rgb:[0;3],shadow:0,shadow_offset:[8,8],shadow_rgb:[0;3],reveal:Reveal::None,reveal_frames:24,feather:10,backdrop:[12;3],arc:0}}}
impl Appearance{pub fn valid(&self)->bool{(-360..=360).contains(&self.angle)&&self.stroke<=40&&self.shadow<=1000&&self.shadow_offset.iter().all(|v|(-100..=100).contains(v))&&(1..=600).contains(&self.reveal_frames)&&self.feather<=100&&(-120..=120).contains(&self.arc)}}
pub fn journal_font_digest(j:&Path)->Result<String>{let(_,p,_)=commands::render_snapshot(j)?;let path=font(&p)?;if fs::metadata(&path)?.len()>32*MIB{return Err(err("Font budget"))}hash(&path)}
pub fn bend(t:Transform,pivot:[f32;2],center:[f32;2],width:f32,angle:i32)->Transform{
 if angle==0||width<=1e-6{return t}let a=(angle as f32).to_radians();let radius=width/a;let theta=(pivot[0]-center[0])/radius;let(s,c)=theta.sin_cos();let dx=t.center[0]-pivot[0];let dy=t.center[1]-center[1];Transform{center:[center[0]+radius*s+c*dx-s*dy,center[1]+radius*(1.-c)+s*dx+c*dy],angle:t.angle+theta.to_degrees(),..t}
}
#[cfg(test)]mod path_tests{use super::*;#[test]fn shared_arc_pivot(){let t=Transform{center:[0.2,0.1],scale:1.,angle:0.,opacity:1.};let b=bend(t,[0.2,0.],[0.;2],1.,90);let c=bend(Transform{center:[0.2,0.2],..t},[0.2,0.],[0.;2],1.,90);assert!(((c.center[0]-b.center[0]).hypot(c.center[1]-b.center[1])-0.1).abs()<1e-6);assert_eq!(b.angle,c.angle);}}

pub const FEATURES:[&str;6]=["calt","dlig","smcp","onum","tnum","ss01"];
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct PositionKey{pub frame:u16,pub position:[i32;2],pub smooth:bool}
impl Style{
 pub fn position_at(&self,frame:f64)->[f64;2]{
  let k=&self.position_keys;
  if k.is_empty(){return self.position.map(f64::from)}
  if frame<=f64::from(k[0].frame){return k[0].position.map(f64::from)}
  for pair in k.windows(2){let(a,b)=(&pair[0],&pair[1]);if frame<=f64::from(b.frame){let t=(frame-f64::from(a.frame))/f64::from(b.frame-a.frame);let t=if a.smooth{t*t*(3.-2.*t)}else{t};return std::array::from_fn(|i|f64::from(a.position[i])+(f64::from(b.position[i])-f64::from(a.position[i]))*t)}}
  k.last().unwrap().position.map(f64::from)
 }
 pub fn put_position_key(&mut self,frame:u16,position:[i32;2],smooth:bool)->bool{
  if frame>=600||position.iter().any(|x|!(-1500..=1500).contains(x)){return false}
  let key=PositionKey{frame,position,smooth};
  match self.position_keys.binary_search_by_key(&frame,|k|k.frame){Ok(i)=>self.position_keys[i]=key,Err(i)=>{if self.position_keys.len()>=32{return false}self.position_keys.insert(i,key)}}true
 }
}
#[cfg(test)]mod e225_position_tests{use super::*;#[test]fn e225_position_keys(){let mut s=Style::default();assert_eq!(s.position_at(12.),[0.,0.]);assert!(s.put_position_key(20,[400,-200],false));assert!(s.put_position_key(0,[0,0],true));assert_eq!(s.position_at(10.),[200.,-100.]);assert_eq!(s.position_at(5.),[62.5,-31.25]);assert_eq!(s.position_at(40.),[400.,-200.]);assert!(s.put_position_key(20,[200,0],false));assert_eq!(s.position_keys.len(),2);assert!(s.valid());assert!(!s.put_position_key(600,[0,0],false));let j=serde_json::to_value(&s).unwrap();let restored:Style=serde_json::from_value(j).unwrap();assert_eq!(restored.position_keys,s.position_keys);}}

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectTransform{pub scale:u16,pub rotation:i32,pub pivot:[i32;2]}
impl Default for ObjectTransform{fn default()->Self{Self{scale:1000,rotation:0,pivot:[0;2]}}}
impl ObjectTransform{
 pub fn valid(&self)->bool{(100..=4000).contains(&self.scale)&&(-360000..=360000).contains(&self.rotation)&&self.pivot.iter().all(|x|(-1000..=1000).contains(x))}
 pub fn map(&self,point:[f32;2],origin:[f32;2],spatial:bool)->[f32;2]{
  let pivot=if spatial{origin}else{[origin[0]+self.pivot[0]as f32/1000.,origin[1]+self.pivot[1]as f32/1000.]};let angle=if spatial{0.}else{self.rotation as f32/1000.};let(s,c)=angle.to_radians().sin_cos();let k=self.scale as f32/1000.;let x=point[0]-pivot[0];let y=point[1]-pivot[1];[pivot[0]+k*(c*x-s*y),pivot[1]+k*(s*x+c*y)]
 }
}
#[cfg(test)]mod e232_transform_tests{use super::*;#[test]fn object_pivot_rotation_scale(){let o=ObjectTransform{scale:2000,rotation:90000,pivot:[100,0]};let p=o.map([0.2,0.],[0.,0.],false);assert!((p[0]-0.1).abs()<1e-6&&(p[1]-0.2).abs()<1e-6);assert_eq!(o.map([0.2,0.],[0.,0.],true),[0.4,0.]);assert!(o.valid());}}

impl Style{
 /// Move an existing key without overwriting another key or reordering its neighbours.
 pub fn retime_position_key(&mut self,index:usize,frame:u16,duration:u16)->bool{
  if index>=self.position_keys.len()||duration==0||duration>600{return false}
  let lo=if index>0{self.position_keys[index-1].frame.saturating_add(1)}else{0};
  let hi=if index+1<self.position_keys.len(){self.position_keys[index+1].frame.saturating_sub(1).min(duration-1)}else{duration-1};
  if lo>hi{return false}self.position_keys[index].frame=frame.clamp(lo,hi);true
 }
}
#[cfg(test)]mod e232_retime_tests{use super::*;#[test]fn e232_retime_no_collision(){let mut s=Style::default();s.put_position_key(0,[0,0],false);s.put_position_key(10,[100,0],true);s.put_position_key(20,[200,0],false);assert!(s.retime_position_key(1,30,40));assert_eq!(s.position_keys[1].frame,19);assert!(s.retime_position_key(1,0,40));assert_eq!(s.position_keys[1].frame,1);assert!(s.valid());}}
