//! Frame-owned editing geometry from the exact compositor preparation.
use super::*;
use douno_linear_render::{compositor::Style,graphic_matte::PickMatte,nodal::{mesh3d::Mesh,incremental::Rect}};
use douno_motion_graphics::HitShape;
pub(crate) struct Binding{pub id:String,pub layers:std::ops::Range<usize>,pub spatial:Option<usize>}
pub struct PickScene{pub width:usize,pub height:usize,pub frame:u64,groups:Vec<Group>}
struct Group{id:String,bounds:[f32;4],shapes:Vec<HitShape>,mesh:Option<(Mesh,f32)>,matte:Option<PickMatte>}
fn union(a:&mut [f32;4],b:[f32;4]){a[0]=a[0].min(b[0]);a[1]=a[1].min(b[1]);a[2]=a[2].max(b[2]);a[3]=a[3].max(b[3]);}
impl PickScene{
 pub(crate) fn build(style:&Style,bindings:&[Binding],frame:u64,w:usize,h:usize)->Result<Self>{
  let mut flat=vec![];let mut spatial=vec![];
  for b in bindings{let layers=&style.motion.layers[b.layers.clone()];let mut bounds=[f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY];let mut shapes=vec![];let mut mesh=None;
   if let Some(i)=b.spatial{if let Some((m,a))=style.spatial_titles[i].mesh(frame,w,h)?{if a<=0.{continue}let pose=m.at(frame)?;for v in &m.vertices{let p=m.intrinsics.project(pose.camera(v.world)).ok_or("Invalid pick projection")?;let x=((p[0]-w as f64*0.5)/h as f64)as f32;let y=((p[1]-h as f64*0.5)/h as f64)as f32;union(&mut bounds,[x,y,x,y]);}mesh=Some((m,a));}}
   else{for l in layers{if l.id.ends_with("-video-backdrop"){continue}if let Some(s)=l.hit_shape(frame){union(&mut bounds,s.bounds);shapes.push(s);}}}
   if shapes.is_empty()&&mesh.is_none(){continue}
   let matte=layers.first().and_then(|l|style.graphic_mattes.iter().find(|m|m.layers.contains(&l.id))).and_then(|m|PickMatte::new(m,frame));
   let g=Group{id:b.id.clone(),bounds,shapes,mesh,matte};if b.spatial.is_some(){spatial.push(g)}else{flat.push(g)}
  }flat.extend(spatial);Ok(Self{width:w,height:h,frame,groups:flat})
 }
 pub fn bounds(&self,id:&str)->Option<[f32;4]>{self.groups.iter().find(|g|g.id==id).map(|g|g.bounds)}
 /// Topmost first; preserve underlying hit candidates, matching native overlay order.
 pub fn hits(&self,p:[f32;2])->Vec<String>{
  if self.width==0||self.height==0||!p.iter().all(|x|x.is_finite()){return vec![]}
  let w=self.width;let h=self.height;let px=p[0]*h as f32+w as f32*0.5;let py=p[1]*h as f32+h as f32*0.5;if px<0.||py<0.||px>=w as f32||py>=h as f32{return vec![]}let x=px.floor()as usize;let y=py.floor()as usize;
  self.groups.iter().rev().filter(|g|{let weight=g.matte.as_ref().map_or(1.,|m|m.weight(x,y,w,h));if weight<=0.{return false}
   if let Some((m,a))=&g.mesh{m.render(self.frame,w,h,Rect{x,y,w:1,h:1},&||false).is_ok_and(|(v,_)|v[0].a* *a*weight>0.001)}
   else{let a=g.shapes.iter().fold(0f32,|a,s|{let b=s.coverage(p);b+a*(1.-b)});a*weight>0.001}
  }).map(|g|g.id.clone()).collect()
 }
}
