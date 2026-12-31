//! E16.1 typed multi-source image DAG. CPU reference, full-frame, linear premultiplied FP32.
//!
//! Rotoscopia/tracking nodales (paquete 4-5-7): `RotoMask` consume la
//! `FeatherMask` animada existente (polígono Roto + feather en px) y
//! `TrackedMask` la máscara conducida por tracking NCC ya aprobada;
//! en un frame perdido la máscara vale 0 (la capa no se compone, como
//! declara `tracked_mask`) y el nodo se nombra en
//! `Plan::abstained_mask_nodes`: nunca se inventa una posición.
//! `PlanarWarp` aplica una homografía destino→origen (warp inverso,
//! sin huecos) para tracking planar/screen replacement; fuera de
//! cuadro o en la línea de horizonte el píxel es transparente.
#![forbid(unsafe_code)]
use crate::{compositor::{Pixel,Blend,Mask,Key,animated,keys_valid},scene_program::SceneProgram,tracking::{self,MaskKey}};
use douno_color::{authority::scene::ScenePixel,craft_full::Gamut};
use douno_core::Result;
use serde::{Deserialize,Serialize};
use std::collections::{BTreeMap,BTreeSet};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]#[serde(rename_all="snake_case")]
pub enum Domain{Linear709,Linear2020}
impl Domain{fn gamut(self)->Gamut{match self{Self::Linear709=>Gamut::Bt709,Self::Linear2020=>Gamut::Bt2020}}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]enum Kind{Image,Mask}
#[derive(Clone,Debug,Serialize)]
pub struct Node{pub id:String,#[serde(flatten)]pub op:Op}
impl<'de> Deserialize<'de> for Node{
 fn deserialize<D:serde::Deserializer<'de>>(d:D)->std::result::Result<Self,D::Error>{
  use serde::de::Error;
  let mut fields=serde_json::Map::<String,serde_json::Value>::deserialize(d)?;
  let id=fields.remove("id").and_then(|v|v.as_str().map(str::to_owned)).ok_or_else(||D::Error::custom("node id required"))?;
  let op=serde_json::from_value(serde_json::Value::Object(fields)).map_err(D::Error::custom)?;
  Ok(Self{id,op})
 }
}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(tag="op",rename_all="snake_case",deny_unknown_fields)]
pub enum Op{
 FrameSwitch{base:String,spatial:String,ranges:Vec<[u64;2]>},Mesh3d{mesh:Box<mesh3d::Mesh>},
 Source{source:String},Solid{rgb:[f32;3],alpha:f32},
 Grade{input:String,program:Box<SceneProgram>},
 Shape{mask:Mask,#[serde(default)]centers:Vec<MaskKey>},
 Alpha{input:String},Invert{input:String},
 ApplyMask{image:String,mask:String},
 Merge{background:String,foreground:String,#[serde(default)]mask:Option<String>,opacity:f32,#[serde(default)]keys:Vec<Key>},
 Mix{a:String,b:String,weight:f32,#[serde(default)]mask:Option<String>},
 Translate{input:String,offset:[f32;2],#[serde(default)]x_keys:Vec<Key>,#[serde(default)]y_keys:Vec<Key>},
 RotoMask{mask:Box<crate::mask_fx::FeatherMask>},
 TrackedMask{mask:Box<crate::tracked_mask::TrackedMask>},
 PlanarWarp{input:String,homography:[[f64;3];3]},
}
impl Op{
 fn kind(&self)->Kind{match self{Self::Shape{..}|Self::Alpha{..}|Self::Invert{..}|Self::RotoMask{..}|Self::TrackedMask{..}=>Kind::Mask,_=>Kind::Image}}
 fn deps(&self)->Vec<(&str,Kind)>{use Kind::*;match self{
 Self::Source{..}|Self::Solid{..}|Self::Shape{..}|Self::Mesh3d{..}|Self::RotoMask{..}|Self::TrackedMask{..}=>vec![],
 Self::FrameSwitch{base,spatial,..}=>vec![(base,Image),(spatial,Image)],
 Self::Grade{input,..}|Self::Alpha{input}|Self::Translate{input,..}|Self::PlanarWarp{input,..}=>vec![(input,Image)],
 Self::Invert{input}=>vec![(input,Mask)],Self::ApplyMask{image,mask}=>vec![(image,Image),(mask,Mask)],
 Self::Merge{background,foreground,mask,..}=>vec![(background.as_str(),Image),(foreground.as_str(),Image)].into_iter().chain(mask.iter().map(|m|(m.as_str(),Mask))).collect(),
 Self::Mix{a,b,mask,..}=>vec![(a.as_str(),Image),(b.as_str(),Image)].into_iter().chain(mask.iter().map(|m|(m.as_str(),Mask))).collect()}}
 fn active(&self,frame:u64)->Vec<(&str,Kind)>{match self{Self::FrameSwitch{base,spatial,ranges}=>vec![(if ranges.iter().any(|r|r[0]<=frame&&frame<r[1]){spatial}else{base},Kind::Image)],_=>self.deps()}}
 fn validate(&self,domain:Domain,frame:u64)->Result<()>{let valid=match self{
 Self::FrameSwitch{ranges,..}=>ranges.len()<=4096&&ranges.iter().all(|r|r[0]<r[1])&&ranges.windows(2).all(|r|r[0][1]<=r[1][0]),Self::Mesh3d{mesh}=>mesh.valid()&&(mesh.texture.is_none()||matches!(domain,Domain::Linear709)),
 Self::Source{source}=>identifier(source),Self::Solid{rgb,alpha}=>rgb.iter().all(|v|v.is_finite()&&v.abs()<=65504.)&&(0.0..=1.).contains(alpha),
 Self::Grade{program,..}=>{if program.detail.is_some()||!program.camera_sources.is_empty()||!program.raw_sources.is_empty(){return Err("nodal grade only accepts pointwise scene program; source interpretation/spatial detail separate".into())}program.prepare_gamut(frame,domain.gamut())?;true},
 Self::Shape{mask,centers}=>mask.validate()&&tracking::valid(centers),
 Self::Merge{opacity,keys,..}=>(0.0..=1.).contains(opacity)&&keys_valid(keys,0.,1.),
 Self::Mix{weight,..}=>(0.0..=1.).contains(weight),
 Self::Translate{offset,x_keys,y_keys,..}=>offset.iter().all(|v|v.is_finite()&&v.abs()<=4.)&&keys_valid(x_keys,-4.,4.)&&keys_valid(y_keys,-4.,4.),
 Self::RotoMask{mask}=>mask.valid(),
 Self::TrackedMask{mask}=>mask.valid(),
 Self::PlanarWarp{homography:h,..}=>h.iter().flatten().all(|v|v.is_finite()&&v.abs()<=1e6)&&{
  let det=h[0][0]*(h[1][1]*h[2][2]-h[1][2]*h[2][1])-h[0][1]*(h[1][0]*h[2][2]-h[1][2]*h[2][0])+h[0][2]*(h[1][0]*h[2][1]-h[1][1]*h[2][0]);
  det.is_finite()&&det.abs()>1e-12},
 _=>true};if !valid{return Err("invalid nodal parameter".into())}Ok(())}
}
fn identifier(s:&str)->bool{!s.is_empty()&&s.len()<=64&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-')}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Graph{pub schema:u32,pub width:usize,pub height:usize,pub domain:Domain,pub nodes:Vec<Node>,pub output:String}
#[derive(Clone,Debug,Serialize)]pub struct Plan{pub order:Vec<String>,pub source_ids:Vec<String>,pub pruned_nodes:usize,pub peak_working_bytes:u64,pub external_source_bytes:u64,pub total_pixel_bytes:u64,/// DAG único tipado del orden activo (ver `spec`): la misma
/// descripción que consumen preview y export.
pub specs:Vec<spec::NodeSpec>,/// Nodos TrackedMask abstenidos en este frame (tracking perdido o
/// fuera de trayectoria): su máscara vale 0 y se nombran aquí.
pub abstained_mask_nodes:Vec<String>}
fn visit(id:&str,nodes:&BTreeMap<&str,&Node>,marks:&mut BTreeMap<String,u8>,out:&mut Vec<String>)->Result<()>{
 match marks.get(id).copied(){Some(1)=>return Err(format!("cycle at {id}").into()),Some(2)=>return Ok(()),_=>{}}
 let n=nodes.get(id).ok_or("missing node")?;marks.insert(id.to_owned(),1);for (dep,_) in n.op.deps(){visit(dep,nodes,marks,out)?;}marks.insert(id.to_owned(),2);out.push(id.to_owned());Ok(())
}
fn visit_active(id:&str,nodes:&BTreeMap<&str,&Node>,seen:&mut BTreeSet<String>,out:&mut Vec<String>,frame:u64)->Result<()>{if !seen.insert(id.to_owned()){return Ok(())}let n=nodes.get(id).ok_or("missing active node")?;for(d,_)in n.op.active(frame){visit_active(d,nodes,seen,out,frame)?;}out.push(id.to_owned());Ok(())}
impl Graph{
 pub fn connections(&self)->Vec<(String,String)>{self.nodes.iter().flat_map(|n|n.op.deps().into_iter().map(move |(id,_)|(id.to_owned(),n.id.clone()))).collect()}
 fn nodes(&self)->BTreeMap<&str,&Node>{self.nodes.iter().map(|n|(n.id.as_str(),n)).collect()}
 pub fn plan(&self,frame:u64,budget:u64)->Result<Plan>{
  if self.schema!=1||self.width==0||self.height==0||self.width>8192||self.height>8192||self.nodes.is_empty()||self.nodes.len()>128||!(1..=2*1024*1024*1024).contains(&budget){return Err("invalid nodal schema/dimensions/budget".into())}
  let nodes=self.nodes();if nodes.len()!=self.nodes.len()||self.nodes.iter().any(|n|!identifier(&n.id)){return Err("duplicate or invalid node id".into())}
  if nodes.get(self.output.as_str()).is_none_or(|n|n.op.kind()!=Kind::Image){return Err("output must be image node".into())}
  for n in &self.nodes{n.op.validate(self.domain,frame)?;for (id,kind) in n.op.deps(){if nodes.get(id).is_none_or(|d|d.op.kind()!=kind){return Err(format!("missing or wrong port type at {} <- {id}",n.id).into())}}}
  // Validate even unreachable cycles, then compute only output-reachable order.
  let mut marks=BTreeMap::new();let mut all=vec![];for id in nodes.keys(){visit(id,&nodes,&mut marks,&mut all)?;}
  let mut order=vec![];visit_active(&self.output,&nodes,&mut BTreeSet::new(),&mut order,frame)?;
  let count=(self.width*self.height)as u64;
  let bytes=|id:&str|count*if nodes[id].op.kind()==Kind::Image{16}else{4};
  let mut uses:BTreeMap<String,usize>=order.iter().map(|id|(id.clone(),0)).collect();
  let mut sources=BTreeSet::new();for id in &order{let n=nodes[id.as_str()];if let Op::Source{source}=&n.op{sources.insert(source.clone());}for(d,_)in n.op.active(frame){*uses.get_mut(d).unwrap()+=1;}}
  let mut live=0u64;let mut peak=0;for id in &order{live+=bytes(id);let scratch=if matches!(&nodes[id.as_str()].op,Op::Mesh3d{..}){count*8}else{0};peak=peak.max(live+scratch);for (d,_)in nodes[id.as_str()].op.active(frame){let u=uses.get_mut(d).unwrap();*u-=1;if *u==0{live-=bytes(d);}}}
  let ext=count*16*sources.len()as u64;let total=ext+peak;if total>budget{return Err(format!("nodal pixel budget {total} exceeds {budget}").into())}
  let specs=self.node_specs(frame)?;
  let abstained_mask_nodes=order.iter().filter(|id|match &nodes[id.as_str()].op{
   Op::TrackedMask{mask}=>mask.steps.get(frame as usize).is_none_or(|s|!s.accepted),
   _=>false}).cloned().collect();
  Ok(Plan{pruned_nodes:self.nodes.len()-order.len(),order,source_ids:sources.into_iter().collect(),peak_working_bytes:peak,external_source_bytes:ext,total_pixel_bytes:total,specs,abstained_mask_nodes})
 }
}
enum Value{Image(Vec<Pixel>),Mask(Vec<f32>)}
fn image<'a>(v:&'a BTreeMap<String,Value>,id:&str)->Result<&'a [Pixel]>{match v.get(id){Some(Value::Image(x))=>Ok(x),_=>Err("image port unavailable".into())}}
fn mask<'a>(v:&'a BTreeMap<String,Value>,id:&str)->Result<&'a [f32]>{match v.get(id){Some(Value::Mask(x))=>Ok(x),_=>Err("mask port unavailable".into())}}
fn pixel_valid(p:Pixel)->bool{(0.0..=1.).contains(&p.a)&&p.rgb.iter().all(|v|v.is_finite()&&v.abs()<=65504.)&&(p.a!=0.||p.rgb==[0.;3])}
fn build<T>(n:usize,cancel:&dyn Fn()->bool,mut f:impl FnMut(usize)->Result<T>)->Result<Vec<T>>{let mut v=Vec::new();v.try_reserve_exact(n).map_err(|_|"nodal allocation failed")?;for i in 0..n{if i%4096==0&&cancel(){return Err("nodal cancelled".into())}v.push(f(i)?);}Ok(v)}
fn sample(x:&[Pixel],w:usize,h:usize,u:f32,v:f32)->Pixel{
 if !(0.0..1.0).contains(&u)||!(0.0..1.0).contains(&v){return Pixel::default()}
 let px=(u*w as f32-0.5).clamp(0.,(w-1)as f32);let py=(v*h as f32-0.5).clamp(0.,(h-1)as f32);
 let a=px.floor()as usize;let b=py.floor()as usize;let c=(a+1).min(w-1);let d=(b+1).min(h-1);
 x[b*w+a].mix(x[b*w+c],px-a as f32).mix(x[d*w+a].mix(x[d*w+c],px-a as f32),py-b as f32)
}
pub fn render(g:&Graph,frame:u64,sources:&BTreeMap<String,Vec<Pixel>>,budget:u64,cancel:&dyn Fn()->bool)->Result<(Vec<Pixel>,Plan)>{
 let plan=g.plan(frame,budget)?;let nodes=g.nodes();let n=g.width*g.height;
 if sources.len()!=plan.source_ids.len()||plan.source_ids.iter().any(|id|sources.get(id).is_none_or(|x|x.len()!=n||x.iter().any(|&p|!pixel_valid(p)))){return Err("source set/extent/pixel contract mismatch".into())}
 let mut live=BTreeMap::new();let mut uses:BTreeMap<String,usize>=plan.order.iter().map(|id|(id.clone(),0)).collect();for id in &plan.order{for(d,_)in nodes[id.as_str()].op.active(frame){*uses.get_mut(d).unwrap()+=1;}}
 let uv=|i:usize|((i%g.width)as f32/g.width as f32+0.5/g.width as f32,(i/g.width)as f32/g.height as f32+0.5/g.height as f32);
 for id in &plan.order{
  let op=&nodes[id.as_str()].op;
  let value=match op{
   Op::FrameSwitch{..}=>{let d=op.active(frame)[0].0;Value::Image(image(&live,d)?.to_vec())},
   Op::Mesh3d{mesh}=>Value::Image(mesh.render(frame,g.width,g.height,incremental::Rect{x:0,y:0,w:g.width,h:g.height},cancel)?.0),
   Op::Source{source}=>Value::Image(build(n,cancel,|i|Ok(sources[source][i]))?),
   Op::Solid{rgb,alpha}=>Value::Image(build(n,cancel,|_|Ok(Pixel::from_straight(*rgb,*alpha)))?),
   Op::Grade{input,program}=>{let x=image(&live,input)?;let p=program.prepare_gamut(frame,g.domain.gamut())?;Value::Image(build(n,cancel,|i|{let q=x[i];if q.a==0.{return Ok(q)}let(u,v)=uv(i);let a=ScenePixel::new(q.straight(),q.a,g.domain.gamut())?;let b=p.apply(a,u,v)?;Ok(if a==b{q}else{Pixel::from_straight(b.rgb(),b.alpha())})})?)},
   Op::Shape{mask:m,centers}=>{let mut m=m.clone();m.center=tracking::center(centers,frame,m.center);Value::Mask(build(n,cancel,|i|{let(u,v)=uv(i);Ok(m.coverage(u,v))})?)},
   Op::Alpha{input}=>{let x=image(&live,input)?;Value::Mask(build(n,cancel,|i|Ok(x[i].a))?)},
   Op::Invert{input}=>{let x=mask(&live,input)?;Value::Mask(build(n,cancel,|i|Ok(1.-x[i]))?)},
   Op::ApplyMask{image:im,mask:m}=>{let x=image(&live,im)?;let m=mask(&live,m)?;Value::Image(build(n,cancel,|i|Ok(x[i].opacity(m[i])))?)},
   Op::Merge{background,foreground,mask:m,opacity,keys}=>{let b=image(&live,background)?;let f=image(&live,foreground)?;let m=m.as_ref().map(|id|mask(&live,id)).transpose()?;let a=animated(keys,frame,*opacity);Value::Image(build(n,cancel,|i|Ok(f[i].opacity(a*m.map_or(1.,|x|x[i])).over(b[i],Blend::Normal)))?)},
   Op::Mix{a,b,weight,mask:m}=>{let a=image(&live,a)?;let b=image(&live,b)?;let m=m.as_ref().map(|id|mask(&live,id)).transpose()?;Value::Image(build(n,cancel,|i|Ok(a[i].mix(b[i],*weight*m.map_or(1.,|x|x[i]))))?)},
   Op::Translate{input,offset,x_keys,y_keys}=>{let x=image(&live,input)?;let dx=animated(x_keys,frame,offset[0]);let dy=animated(y_keys,frame,offset[1]);Value::Image(build(n,cancel,|i|{if dx==0.&&dy==0.{return Ok(x[i])}let(u,v)=uv(i);Ok(sample(x,g.width,g.height,u-dx,v-dy))})?)},
   Op::RotoMask{mask}=>Value::Mask(mask.rasterize(frame,g.width,g.height)?),
   Op::TrackedMask{mask}=>Value::Mask(match mask.rasterize(frame,g.width,g.height)?{
    Some(m)=>m,
    // Frame perdido: abstención declarada en el Plan; máscara a 0.
    None=>vec![0.;n]}),
   Op::PlanarWarp{input,homography:h}=>{let x=image(&live,input)?;Value::Image(build(n,cancel,|i|{
    let(u,v)=uv(i);let(u,v)=(u as f64,v as f64);
    let w=h[2][0]*u+h[2][1]*v+h[2][2];
    if w.abs()<1e-15{return Ok(Pixel::default())}
    let su=((h[0][0]*u+h[0][1]*v+h[0][2])/w) as f32;
    let sv=((h[1][0]*u+h[1][1]*v+h[1][2])/w) as f32;
    Ok(sample(x,g.width,g.height,su,sv))})?)}
  };
  if matches!(&value,Value::Image(x) if x.iter().any(|&p|!pixel_valid(p)))||matches!(&value,Value::Mask(x) if x.iter().any(|v|!(0.0..=1.).contains(v))){return Err(format!("invalid output from node {id}").into())}
  live.insert(id.clone(),value);for(d,_)in op.active(frame){let u=uses.get_mut(d).unwrap();*u-=1;if *u==0{live.remove(d);}}
 }
 match live.remove(&g.output){Some(Value::Image(x))=>Ok((x,plan)),_=>Err("missing image output".into())}
}
#[cfg(test)]mod tests{use super::*;
 fn graph()->Graph{serde_json::from_value(serde_json::json!({"schema":1,"width":2,"height":1,"domain":"linear709","output":"merge","nodes":[{"id":"merge","op":"merge","background":"bg","foreground":"fg","mask":"alpha","opacity":1.0},{"id":"fg","op":"solid","rgb":[2.0,0.0,0.0],"alpha":0.5},{"id":"bg","op":"source","source":"background"},{"id":"alpha","op":"alpha","input":"fg"},{"id":"dead","op":"solid","rgb":[0.0,1.0,0.0],"alpha":1.0}]})).unwrap()}
 #[test]fn typed_dag_and_alpha(){let g=graph();let src=BTreeMap::from([("background".into(),vec![Pixel::from_straight([0.,0.,1.],1.);2])]);let(x,p)=render(&g,0,&src,4096,&||false).unwrap();assert_eq!(x[0],Pixel{rgb:[0.5,0.,0.75],a:1.});assert_eq!(p.pruned_nodes,1);assert!(g.plan(0,p.total_pixel_bytes-1).is_err());assert!(render(&g,0,&src,4096,&||true).is_err());}
 #[test]fn rejects_unknown_node_field(){assert!(serde_json::from_str::<Node>(r#"{"id":"x","op":"solid","rgb":[0,0,0],"alpha":1,"typo":true}"#).is_err());}
 #[test]fn invalid_graphs(){let mut g=graph();g.nodes[4].op=Op::Invert{input:"dead".into()};assert!(g.plan(0,4096).is_err());let mut g=graph();g.nodes[0].op=Op::ApplyMask{image:"bg".into(),mask:"fg".into()};assert!(g.plan(0,4096).is_err());}
 #[test]fn neutral_scene_preserves_signed_hdr(){let g:Graph=serde_json::from_value(serde_json::json!({"schema":1,"width":1,"height":1,"domain":"linear2020","output":"grade","nodes":[{"id":"grade","op":"grade","input":"s","program":{}},{"id":"s","op":"source","source":"input"}]})).unwrap();let p=Pixel::from_straight([-0.25,4.,1.5],0.5);let src=BTreeMap::from([("input".into(),vec![p])]);assert_eq!(render(&g,0,&src,1024,&||false).unwrap().0,vec![p]);} #[test]fn roto_tracked_y_planar_nodales(){
  use crate::mask_fx::FeatherMask;
  use crate::tracked_mask::{TrackedMask,TrackedStep};
  use crate::tracking::TrackParams;
  use crate::vfx::{Roto,RotoKey};
  // Roto: mitad izquierda en frame 0, mitad derecha en frame 10.
  let roto=FeatherMask{shape:Roto{keys:vec![
   RotoKey{frame:0,points:vec![[0.,0.],[0.5,0.],[0.5,1.],[0.,1.]]},
   RotoKey{frame:10,points:vec![[0.5,0.],[1.,0.],[1.,1.],[0.5,1.]]}],
   feather:0.,invert:false},feather_milli_px:0,expand_milli_px:0,opacity:1000};
  let tracked=TrackedMask{seed_ppm:[250_000,500_000],source_size:[4,2],
   polygon_offsets_ppm:vec![[-250_000,-500_000],[250_000,-500_000],[250_000,500_000],[-250_000,500_000]],
   feather_milli_px:0,expand_milli_px:0,opacity:1000,invert:false,
   params:TrackParams::default(),evidence_sha256:"a".repeat(64),
   steps:vec![
    TrackedStep{frame:0,center_ppm:[250_000,500_000],score_milli:1000,margin_milli:1000,accepted:true},
    TrackedStep{frame:1,center_ppm:[250_000,500_000],score_milli:100,margin_milli:0,accepted:false},
    TrackedStep{frame:2,center_ppm:[750_000,500_000],score_milli:950,margin_milli:200,accepted:true}]};
  assert!(tracked.valid());
  let mk=|mask_op:Op|Graph{schema:1,width:4,height:2,domain:Domain::Linear709,output:"out".into(),nodes:vec![
   Node{id:"fg".into(),op:Op::Solid{rgb:[1.,0.,0.],alpha:1.}},
   Node{id:"bg".into(),op:Op::Solid{rgb:[0.,0.,1.],alpha:1.}},
   Node{id:"m".into(),op:mask_op},
   Node{id:"out".into(),op:Op::Merge{background:"bg".into(),foreground:"fg".into(),mask:Some("m".into()),opacity:1.,keys:vec![]}}]};
  let g=mk(Op::RotoMask{mask:Box::new(roto)});
  let (x0,p0)=render(&g,0,&BTreeMap::new(),1<<20,&||false).unwrap();
  assert!(x0[0].rgb[0]>0.9&&x0[3].rgb[2]>0.9,"roto f0 {x0:?}");
  assert!(p0.abstained_mask_nodes.is_empty());
  assert!(p0.specs.iter().any(|s|s.op==spec::OpKind::RotoMask));
  let (x10,_)=render(&g,10,&BTreeMap::new(),1<<20,&||false).unwrap();
  assert!(x10[3].rgb[0]>0.9&&x10[0].rgb[2]>0.9,"roto f10 {x10:?}");
  // Tracked: frame perdido => capa no se compone y nodo nombrado.
  let g=mk(Op::TrackedMask{mask:Box::new(tracked)});
  let (x1,p1)=render(&g,1,&BTreeMap::new(),1<<20,&||false).unwrap();
  assert_eq!(p1.abstained_mask_nodes,vec!["m".to_string()]);
  assert!(x1.iter().all(|p|p.rgb[2]>0.9),"perdido=fondo {x1:?}");
  let (x2,p2)=render(&g,2,&BTreeMap::new(),1<<20,&||false).unwrap();
  assert!(p2.abstained_mask_nodes.is_empty());
  assert!(x2[3].rgb[0]>0.9&&x2[0].rgb[2]>0.9,"tracked f2 {x2:?}");
  // Planar: homografía destino->origen que desplaza media pantalla.
  let g=Graph{schema:1,width:4,height:1,domain:Domain::Linear709,output:"w".into(),nodes:vec![
   Node{id:"s".into(),op:Op::Source{source:"in".into()}},
   Node{id:"w".into(),op:Op::PlanarWarp{input:"s".into(),homography:[[1.,0.,-0.5],[0.,1.,0.],[0.,0.,1.]]}}]};
  let src=BTreeMap::from([("in".into(),vec![
   Pixel::from_straight([1.,0.,0.],1.),Pixel::from_straight([0.,1.,0.],1.),
   Pixel::from_straight([0.,0.,1.],1.),Pixel::from_straight([1.,1.,1.],1.)])]);
  let (x,p)=render(&g,0,&src,1<<20,&||false).unwrap();
  // u=0.625 -> origen 0.125 (rojo); u=0.125 -> fuera (transparente).
  assert!(x[2].rgb[0]>0.9&&x[2].rgb[1]<0.1,"planar {x:?}");
  assert_eq!(x[0].a,0.);
  assert!(p.specs.iter().any(|s|s.op==spec::OpKind::PlanarWarp&&s.roi==spec::RoiKind::Global));
  // Homografía singular: rechazo nombrado en plan.
  let mut bad=g.clone();if let Op::PlanarWarp{homography,..}=&mut bad.nodes[1].op{*homography=[[0.;3];3];}
  assert!(bad.plan(0,1<<20).is_err());
 }
}

pub mod spec;
pub use spec::{Alpha,Cost,DomainSpec,Invalidation,NodeSpec,OpKind,Precision,RoiKind,Units,invalidate,required_regions,validate_specs};

pub mod incremental;

pub mod mesh3d;

pub mod reconstruction;

pub mod automatic;
