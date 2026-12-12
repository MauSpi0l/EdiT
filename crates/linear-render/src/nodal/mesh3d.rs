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
pub struct Texture{pub width:usize,pub height:usize,pub rgb8:Vec<u8>,pub uv:Vec<[f64;2]>}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Occlusion{pub width:usize,pub height:usize,pub z:Vec<Option<f32>>,pub margin:f32}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Mesh{pub intrinsics:Intrinsics,pub pose:Option<Pose>,#[serde(default)]pub poses:BTreeMap<String,Pose>,pub vertices:Vec<Vertex>,pub triangles:Vec<[usize;3]>,#[serde(default)]pub texture:Option<Texture>,#[serde(default)]pub occlusion:Option<Occlusion>}
#[derive(Clone,Copy)]struct Projected{p:[f64;2],z:f64,rgb:[f32;3],uv:[f64;2]}
pub(crate) struct Projection{vertices:Vec<Projected>,width:usize,height:usize,bounds:[f64;4]}
impl Projection{pub(crate) fn intersects(&self,x:usize,y:usize,w:usize,h:usize)->bool{self.bounds[0].floor()<(x+w)as f64&&self.bounds[1].floor()<(y+h)as f64&&self.bounds[2].ceil()>x as f64&&self.bounds[3].ceil()>y as f64}}
impl Mesh{
 pub fn valid(&self)->bool{self.texture.as_ref().is_none_or(|t|(1..=384).contains(&t.width)&&(1..=384).contains(&t.height)&&t.rgb8.len()==t.width*t.height*3&&t.uv.len()==self.vertices.len()&&t.uv.iter().flatten().all(|v|(0.0..=1.).contains(v)))&&self.occlusion.as_ref().is_none_or(|o|self.pose.is_some()&&(1..=384).contains(&o.width)&&(1..=384).contains(&o.height)&&o.z.len()==o.width*o.height&&(0.0..=1.).contains(&o.margin)&&o.z.iter().flatten().all(|v|v.is_finite()&&*v>0.))&&(self.pose.is_some()^!self.poses.is_empty())&&self.poses.len()<=4096&&self.poses.keys().all(|k|k.parse::<u64>().is_ok_and(|n|n.to_string()==*k))&&self.pose.iter().chain(self.poses.values()).all(|p|p.valid())&&
 (3..=4096).contains(&self.vertices.len())&&(1..=2048).contains(&self.triangles.len())&&self.vertices.iter().all(|v|v.world.iter().all(|x|x.is_finite()&&x.abs()<=1e6)&&v.rgb.iter().all(|x|x.is_finite()&&x.abs()<=65504.))&&self.triangles.iter().all(|t|t.iter().all(|&i|i<self.vertices.len())&&t[0]!=t[1]&&t[0]!=t[2]&&t[1]!=t[2])}
 pub fn at(&self,frame:u64)->Result<Pose>{self.pose.or_else(||self.poses.get(&frame.to_string()).copied()).ok_or_else(||"missing exact camera pose for requested 3D frame".into())}
 /// Screen-space bounds using the same camera transform as the native rasterizer.
 pub fn projected_bounds(&self,frame:u64)->Result<[f64;4]>{if !self.valid(){return Err("Invalid pick mesh".into())}let pose=self.at(frame)?;let mut b=[f64::INFINITY,f64::INFINITY,f64::NEG_INFINITY,f64::NEG_INFINITY];for v in &self.vertices{let p=self.intrinsics.project(pose.camera(v.world)).ok_or("Invalid pick projection")?;b[0]=b[0].min(p[0]);b[1]=b[1].min(p[1]);b[2]=b[2].max(p[0]);b[3]=b[3].max(p[1]);}Ok(b)}
 pub fn canonical(&mut self,frame:u64)->Result<()>{self.pose=Some(self.at(frame)?);self.poses.clear();Ok(())}
 pub fn render(&self,frame:u64,w:usize,h:usize,r:super::incremental::Rect,cancel:&dyn Fn()->bool)->Result<(Vec<Pixel>,u64)>{let v=self.project_frame(frame,w,h)?;self.render_projected(&v,r,cancel)}
 pub(crate) fn project_frame(&self,frame:u64,w:usize,h:usize)->Result<Projection>{
  if !self.valid()||!self.intrinsics.valid(w,h)||self.occlusion.as_ref().is_some_and(|o|o.width!=w||o.height!=h){return Err("invalid calibrated mesh".into())}
  let pose=self.at(frame)?;let mut v=Vec::with_capacity(self.vertices.len());let mut bounds=[f64::INFINITY,f64::INFINITY,f64::NEG_INFINITY,f64::NEG_INFINITY];for(i,a)in self.vertices.iter().enumerate(){let q=pose.camera(a.world);let p=self.intrinsics.project(q).ok_or("mesh intersects near plane; clipping not yet supported")?;if p.iter().any(|x|x.abs()>1e9)||q[2]>1e6{return Err("projection outside numeric budget".into())}bounds[0]=bounds[0].min(p[0]);bounds[1]=bounds[1].min(p[1]);bounds[2]=bounds[2].max(p[0]);bounds[3]=bounds[3].max(p[1]);v.push(Projected{p,z:q[2],rgb:a.rgb,uv:self.texture.as_ref().map_or([0.;2],|t|t.uv[i])});}Ok(Projection{vertices:v,width:w,height:h,bounds})
 }
 /// Internal ROI replay for the same validated mesh and frame; no per-tile reprojection.
 pub(crate) fn render_projected(&self,projection:&Projection,r:super::incremental::Rect,cancel:&dyn Fn()->bool)->Result<(Vec<Pixel>,u64)>{
  let(w,h)=(projection.width,projection.height);let v=&projection.vertices;
  if v.len()!=self.vertices.len()||r.w==0||r.h==0||r.x.checked_add(r.w).is_none_or(|x|x>w)||r.y.checked_add(r.h).is_none_or(|y|y>h){return Err("invalid projected mesh ROI".into())}
  let n=r.w*r.h;let mut out=vec![Pixel::default();n];let mut depth=vec![f64::INFINITY;n];let mut tested=0u64;
  let edge=|a:[f64;2],b:[f64;2],p:[f64;2]|(b[0]-a[0])*(p[1]-a[1])-(b[1]-a[1])*(p[0]-a[0]);
  for t in &self.triangles{if cancel(){return Err("3D cancelled".into())}let [a,b,c]=t.map(|i|v[i]);let area=edge(a.p,b.p,c.p);if area.abs()<1e-10{continue}
   let lo_x=a.p[0].min(b.p[0]).min(c.p[0]).floor().max(r.x as f64).min((r.x+r.w)as f64)as usize;let hi_x=a.p[0].max(b.p[0]).max(c.p[0]).ceil().max(r.x as f64).min((r.x+r.w)as f64)as usize;
   let lo_y=a.p[1].min(b.p[1]).min(c.p[1]).floor().max(r.y as f64).min((r.y+r.h)as f64)as usize;let hi_y=a.p[1].max(b.p[1]).max(c.p[1]).ceil().max(r.y as f64).min((r.y+r.h)as f64)as usize;
   for y in lo_y..hi_y{if y%16==0&&cancel(){return Err("3D cancelled".into())}for x in lo_x..hi_x{tested+=1;if tested>268_435_456{return Err("mesh raster work budget exceeded".into())}let p=[x as f64+0.5,y as f64+0.5];let q=[edge(b.p,c.p,p)/area,edge(c.p,a.p,p)/area,edge(a.p,b.p,p)/area];if q.iter().any(|&x|x< -1e-12){continue}let a0=q[0]/a.z;let b0=q[1]/b.z;let c0=q[2]/c.z;let d=a0+b0+c0;if d<=0.{continue}let z=1./d;let i=(y-r.y)*r.w+x-r.x;if z>=depth[i]||self.occlusion.as_ref().is_some_and(|o|o.z[y*w+x].is_none_or(|real|z+f64::from(o.margin)>=f64::from(real))){continue}let rgb=std::array::from_fn(|j|((a0*f64::from(a.rgb[j])+b0*f64::from(b.rgb[j])+c0*f64::from(c.rgb[j]))/d)as f32);let rgb=if let Some(t)=&self.texture{let uv:[f64;2]=std::array::from_fn(|j|((a0*a.uv[j]+b0*b.uv[j]+c0*c.uv[j])/d).clamp(0.,1.));let xx=(uv[0]*t.width as f64-0.5).clamp(0.,(t.width-1)as f64);let yy=(uv[1]*t.height as f64-0.5).clamp(0.,(t.height-1)as f64);let x=xx.floor()as usize;let y=yy.floor()as usize;let x1=(x+1).min(t.width-1);let y1=(y+1).min(t.height-1);let at=|x,y,j|f64::from(crate::compositor::decode_srgb(f32::from(t.rgb8[(y*t.width+x)*3+j])/255.));std::array::from_fn(|j|{let a=xx-x as f64;let b=yy-y as f64;((1.-b)*((1.-a)*at(x,y,j)+a*at(x1,y,j))+b*((1.-a)*at(x,y1,j)+a*at(x1,y1,j)))as f32})}else{rgb};depth[i]=z;out[i]=Pixel::from_straight(rgb,1.);}
   }
  }Ok((out,tested))
 }
}
