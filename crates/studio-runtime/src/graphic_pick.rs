//! Frame-owned editing geometry from the exact compositor preparation.
use super::*;
use douno_linear_render::{compositor::Style,graphic_matte::PickMatte,nodal::{mesh3d::Mesh,incremental::Rect}};
use douno_motion_graphics::HitShape;
#[derive(Clone)]pub(crate) struct Binding{pub id:String,pub layers:std::ops::Range<usize>,pub spatial:Option<usize>}
pub struct PickScene{pub width:usize,pub height:usize,pub frame:u64,groups:Vec<Group>}
struct Group{id:String,bounds:[f32;4],shapes:Vec<HitShape>,mesh:Option<(Mesh,f32)>,matte:Option<PickMatte>}
fn union(a:&mut [f32;4],b:[f32;4]){a[0]=a[0].min(b[0]);a[1]=a[1].min(b[1]);a[2]=a[2].max(b[2]);a[3]=a[3].max(b[3]);}
impl PickScene{
 pub(crate) fn build(style:&Style,bindings:&[Binding],frame:u64,w:usize,h:usize)->Result<Self>{
  let mut flat=vec![];let mut spatial=vec![];
  for b in bindings{let layers=&style.motion.layers[b.layers.clone()];let mut bounds=[f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY];let mut shapes=vec![];let mut mesh=None;
   if let Some(i)=b.spatial{if let Some((m,a))=style.spatial_titles[i].mesh(frame,w,h)?{if a<=0.{continue}let p=m.projected_bounds(frame)?;bounds=[((p[0]-w as f64*0.5)/h as f64)as f32,((p[1]-h as f64*0.5)/h as f64)as f32,((p[2]-w as f64*0.5)/h as f64)as f32,((p[3]-h as f64*0.5)/h as f64)as f32];mesh=Some((m,a));}}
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

#[cfg(test)]mod e232_pick_tests{
 use super::*;use douno_motion_graphics::{Layer,Scalar,Shape,Paint};use douno_linear_render::{graphic_matte::GraphicMatte,raster_mask::{TemporalMask,from_alpha16},spatial_title::{Config,Title}};
 fn layer(id:&str,ring:bool)->Layer{let mut contours=vec![vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]]];if ring{contours.push(vec![[-0.2,-0.2],[-0.2,0.2],[0.2,0.2],[0.2,-0.2]]);}Layer{id:id.into(),start:0,end:30,shape:Shape::WindingPath{contours},paint:Paint::Solid{rgb:[1.;3]},x:Scalar::Constant(0.),y:Scalar::Constant(0.),width:Scalar::Constant(0.8),height:Scalar::Constant(0.8),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()}}
 #[test]fn e232_ordered_pick_and_mask(){let mut s=Style::default();s.motion.layers=vec![layer("bottom",false),layer("top",true)];let b=[Binding{id:"bottom".into(),layers:0..1,spatial:None},Binding{id:"top".into(),layers:1..2,spatial:None}];let p=PickScene::build(&s,&b,15,96,96).unwrap();assert_eq!(p.hits([0.,0.]),vec!["bottom"]);assert_eq!(p.hits([0.3,0.]),vec!["top","bottom"]);assert!(p.hits([0.49,0.49]).is_empty());let mask=from_alpha16(3,3,&[0;9]).unwrap();s.graphic_mattes.push(GraphicMatte{layers:vec!["top".into()],start:15,mask:TemporalMask{frames:vec![mask]},source_size:[96,96],cover:false,inside:true});let p=PickScene::build(&s,&b,15,96,96).unwrap();assert_eq!(p.hits([0.3,0.]),vec!["bottom"]);}
 #[test]fn e232_spatial_pick_uses_e17(){let mut s=Style::default();let l=layer("ring",true);let mut cfg=Config::default();cfg.yaw=[0;2];cfg.pitch=[0;2];s.spatial_titles.push(Title::from_layers(&[l.clone()],&cfg,[255;3],1000).unwrap());s.motion.layers=vec![layer("bottom",false),l];let b=[Binding{id:"space".into(),layers:1..2,spatial:Some(0)},Binding{id:"bottom".into(),layers:0..1,spatial:None}];let p=PickScene::build(&s,&b,15,96,96).unwrap();assert_eq!(p.hits([0.,0.]),vec!["bottom"]);assert_eq!(p.hits([0.3,0.]),vec!["space","bottom"]);let (m,_)=s.spatial_titles[0].mesh(15,96,96).unwrap().unwrap();let (pixels,_)=m.render(15,96,96,Rect{x:0,y:0,w:96,h:96},&||false).unwrap();for y in (0..96).step_by(7){for x in (0..96).step_by(7){let q=[(x as f32+0.5-48.)/96.,(y as f32+0.5-48.)/96.];assert_eq!(p.hits(q).iter().any(|id|id=="space"),pixels[y*96+x].a>0.);}}}
}
