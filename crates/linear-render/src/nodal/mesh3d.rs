//! E17.1 calibrated opaque mesh rasterization, perspective-correct vertex color.
use super::{Pixel,Result};
use crate::spatial_geometry::{Intrinsics,Pose};
use serde::{Serialize,Deserialize};
use std::collections::BTreeMap;
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vertex{pub world:[f64;3],pub rgb:[f32;3]}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mesh{pub intrinsics:Intrinsics,pub pose:Option<Pose>,#[serde(default)]pub poses:BTreeMap<String,Pose>,pub vertices:Vec<Vertex>,pub triangles:Vec<[usize;3]>}
#[derive(Clone,Copy)]struct Projected{p:[f64;2],z:f64,rgb:[f32;3]}
impl Mesh{
 pub fn valid(&self)->bool{(self.pose.is_some()^!self.poses.is_empty())&&self.poses.len()<=4096&&self.poses.keys().all(|k|k.parse::<u64>().is_ok_and(|n|n.to_string()==*k))&&self.pose.iter().chain(self.poses.values()).all(|p|p.valid())&&
 (3..=4096).contains(&self.vertices.len())&&(1..=2048).contains(&self.triangles.len())&&self.vertices.iter().all(|v|v.world.iter().all(|x|x.is_finite()&&x.abs()<=1e6)&&v.rgb.iter().all(|x|x.is_finite()&&x.abs()<=65504.))&&self.triangles.iter().all(|t|t.iter().all(|&i|i<self.vertices.len())&&t[0]!=t[1]&&t[0]!=t[2]&&t[1]!=t[2])}
 pub fn at(&self,frame:u64)->Result<Pose>{self.pose.or_else(||self.poses.get(&frame.to_string()).copied()).ok_or_else(||"missing exact camera pose for requested 3D frame".into())}
 pub fn canonical(&mut self,frame:u64)->Result<()>{self.pose=Some(self.at(frame)?);self.poses.clear();Ok(())}
 pub fn render(&self,frame:u64,w:usize,h:usize,r:super::incremental::Rect,cancel:&dyn Fn()->bool)->Result<(Vec<Pixel>,u64)>{
  if !self.valid()||!self.intrinsics.valid(w,h)||r.w==0||r.h==0||r.x.checked_add(r.w).is_none_or(|x|x>w)||r.y.checked_add(r.h).is_none_or(|y|y>h){return Err("invalid calibrated mesh or ROI".into())}
  let pose=self.at(frame)?;let mut v=Vec::with_capacity(self.vertices.len());for a in &self.vertices{let q=pose.camera(a.world);let p=self.intrinsics.project(q).ok_or("mesh intersects near plane; clipping not yet supported")?;if p.iter().any(|x|x.abs()>1e9)||q[2]>1e6{return Err("projection outside numeric budget".into())}v.push(Projected{p,z:q[2],rgb:a.rgb});}
  let n=r.w*r.h;let mut out=vec![Pixel::default();n];let mut depth=vec![f64::INFINITY;n];let mut tested=0u64;
  let edge=|a:[f64;2],b:[f64;2],p:[f64;2]|(b[0]-a[0])*(p[1]-a[1])-(b[1]-a[1])*(p[0]-a[0]);
  for t in &self.triangles{if cancel(){return Err("3D cancelled".into())}let [a,b,c]=t.map(|i|v[i]);let area=edge(a.p,b.p,c.p);if area.abs()<1e-10{continue}
   let lo_x=a.p[0].min(b.p[0]).min(c.p[0]).floor().max(r.x as f64).min((r.x+r.w)as f64)as usize;let hi_x=a.p[0].max(b.p[0]).max(c.p[0]).ceil().max(r.x as f64).min((r.x+r.w)as f64)as usize;
   let lo_y=a.p[1].min(b.p[1]).min(c.p[1]).floor().max(r.y as f64).min((r.y+r.h)as f64)as usize;let hi_y=a.p[1].max(b.p[1]).max(c.p[1]).ceil().max(r.y as f64).min((r.y+r.h)as f64)as usize;
   for y in lo_y..hi_y{if y%16==0&&cancel(){return Err("3D cancelled".into())}for x in lo_x..hi_x{tested+=1;if tested>268_435_456{return Err("mesh raster work budget exceeded".into())}let p=[x as f64+0.5,y as f64+0.5];let q=[edge(b.p,c.p,p)/area,edge(c.p,a.p,p)/area,edge(a.p,b.p,p)/area];if q.iter().any(|&x|x< -1e-12){continue}let a0=q[0]/a.z;let b0=q[1]/b.z;let c0=q[2]/c.z;let d=a0+b0+c0;if d<=0.{continue}let z=1./d;let i=(y-r.y)*r.w+x-r.x;if z>=depth[i]{continue}let rgb=std::array::from_fn(|j|((a0*f64::from(a.rgb[j])+b0*f64::from(b.rgb[j])+c0*f64::from(c.rgb[j]))/d)as f32);depth[i]=z;out[i]=Pixel::from_straight(rgb,1.);}
   }
  }Ok((out,tested))
 }
}
