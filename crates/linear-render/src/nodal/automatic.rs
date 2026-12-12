//! E17.3: automatic sparse correspondences and calibrated rectified stereo sampled surface.
use super::{Result,mesh3d::{Mesh,Vertex},reconstruction::{self,View,Track,Observation}};
use crate::{surface_tracking::Anchor,spatial_geometry::Pose,compositor::decode_srgb};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::collections::BTreeMap;
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Stereo{pub other_frame:u64,pub min_disparity:usize,pub max_disparity:usize,pub step:usize,pub max_relative_jump:f64,#[serde(default)]pub texture:bool,#[serde(default)]pub detail:bool}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Request{pub width:usize,pub height:usize,pub source_sha256:String,pub calibration_provenance:String,pub views:Vec<View>,pub reference_frame:u64,pub roi:[usize;4],pub radius:usize,pub max_error_px:f64,pub stereo:Option<Stereo>}
#[derive(Serialize)]pub struct Dense{pub grid:[usize;2],pub attempted:usize,pub valid:usize,pub omitted_triangles:usize,pub patch_tests:u64,pub mesh:Option<Mesh>,pub depth_samples:Vec<Option<f64>>,pub sample_x:Vec<usize>,pub sample_y:Vec<usize>,pub scope:&'static str}
#[derive(Serialize)]pub struct Report{pub sparse:reconstruction::Report,pub matched_tracks:usize,pub pair_matches:Vec<(u64,usize)>,pub dense:Option<Dense>,pub elapsed_us:u128}
fn gray(rgb:&[u8])->Vec<u8>{rgb.chunks_exact(3).map(|p|((54*u32::from(p[0])+183*u32::from(p[1])+19*u32::from(p[2])+128)>>8)as u8).collect()}
fn color(rgb:&[u8],i:usize)->[f32;3]{std::array::from_fn(|k|decode_srgb(f32::from(rgb[3*i+k])/255.))}
fn digest(p:&[u8])->String{format!("{:x}",Sha256::digest(p))}
fn patch(a:&[u8],w:usize,x:usize,y:usize)->[i32;25]{std::array::from_fn(|i|i32::from(a[(y+i/5-2)*w+x+i%5-2]))}
fn disparity(a:&[u8],b:&[u8],w:usize,x:usize,y:usize,sign:i64,min:usize,max:usize,tests:&mut u64)->Option<usize>{
 let p=patch(a,w,x,y);let sum=p.iter().sum::<i32>();let texture=25*p.iter().map(|v|v*v).sum::<i32>()-sum*sum;if texture<25*25*36{return None}
 let(mut best,mut second,mut d0)=(i64::MAX,i64::MAX,0usize);
 for d in min..=max{let xx=x as i64+sign*d as i64;if xx<2||xx>=w as i64-2{continue}*tests+=1;let q=patch(b,w,xx as usize,y);let delta=sum-q.iter().sum::<i32>();let e=p.iter().zip(q).map(|(a,b)|{let v=i64::from(25*(a-b)-delta);v*v}).sum::<i64>();if e<best{second=best;best=e;d0=d}else if e<second{second=e}}
 if second==i64::MAX||best==second||best as f64>0.65*second as f64||best as f64/(25.*625.)>144.{None}else{Some(d0)}
}
// E27. Retain exact 5x5 matches. Only retry rejected points with more context.
// Reject weak texture, ambiguous costs and inconsistent reverse disparities.
fn wide(a:&[u8],b:&[u8],w:usize,x:usize,y:usize,sign:i64,min:usize,max:usize,tests:&mut u64)->Option<usize>{
 if x<4||y<4||x+4>=w||y+4>=a.len()/w{return None}
 let patch=|im:&[u8],cx:usize|-> [i64;81] {std::array::from_fn(|k|im[(y+k/9-4)*w+cx+k%9-4] as i64)};
 let p=patch(a,x);let sum=p.iter().sum::<i64>();
 if 81*p.iter().map(|v|v*v).sum::<i64>()-sum*sum < 81*81*36{return None}
 let(mut best,mut second,mut d0)=(i64::MAX,i64::MAX,0);
 for d in min..=max{
  let xx=x as i64+sign*d as i64;
  if xx<4||xx>=w as i64-4{continue}
  *tests+=1;
  let q=patch(b,xx as usize);
  let delta=sum-q.iter().sum::<i64>();
  let cost=p.iter().zip(q).map(|(l,r)|{let v=81*(l-r)-delta;v*v}).sum::<i64>();
  if cost<best{second=best;best=cost;d0=d}else{second=second.min(cost)}
 }
 (second!=i64::MAX && best<second && best*100<=second*60 && best<=81*81*81*100).then_some(d0)
}
fn checked_disparity(a:&[u8],b:&[u8],w:usize,x:usize,y:usize,s:&Stereo,tests:&mut u64)->Option<usize>{
 for search in [disparity,wide].into_iter().take(if s.detail{2}else{1}){
  if let Some(d)=search(a,b,w,x,y,-1,s.min_disparity,s.max_disparity,tests){
   if search(b,a,w,x-d,y,1,s.min_disparity,s.max_disparity,tests)==Some(d){return Some(d)}
  }
 }
 None
}
fn dense(q:&Request,s:&Stereo,views:&BTreeMap<u64,&View>,rasters:&BTreeMap<u64,Vec<u8>>,grays:&BTreeMap<u64,Vec<u8>>,cancel:&dyn Fn()->bool)->Result<Dense>{
 let a=views[&q.reference_frame];let b=views.get(&s.other_frame).ok_or("missing stereo view")?;let k=a.intrinsics;
 let equal=[(k.fx,b.intrinsics.fx),(k.fy,b.intrinsics.fy),(k.cy,b.intrinsics.cy)].iter().all(|(a,b)|(a-b).abs()<1e-8);
 let same_rot=a.pose.rotation.iter().flatten().zip(b.pose.rotation.iter().flatten()).all(|(a,b)|(a-b).abs()<1e-8);
 let delta=a.pose.camera(b.pose.translation);if !equal||!same_rot||delta[0]<=1e-6||delta[1].abs()>delta[0]*1e-6||delta[2].abs()>delta[0]*1e-6{return Err("rectified stereo requires matching focal lengths, vertical principal point and R and positive horizontal baseline".into())}
 if !(1..=64).contains(&s.min_disparity)||s.max_disparity<=s.min_disparity||s.max_disparity>96||!(2..=32).contains(&s.step)||!(0.01..=0.25).contains(&s.max_relative_jump){return Err("invalid stereo budget".into())}
 let [rx,ry,rw,rh]=q.roi;let xs:Vec<_>=(rx.max(2)..(rx+rw).min(q.width-2)).step_by(s.step).collect();let ys:Vec<_>=(ry.max(2)..(ry+rh).min(q.height-2)).step_by(s.step).collect();let nx=xs.len();let ny=ys.len();if nx<2||ny<2||nx*ny>4096||2*(nx-1)*(ny-1)>2048{return Err("stereo grid exceeds mesh budget; increase step".into())}
 let mut depth=vec![None;nx*ny];let mut index=vec![None;nx*ny];let mut verts=vec![];let mut uv=vec![];let mut tests=0;
 for (j,&y) in ys.iter().enumerate(){if cancel(){return Err("stereo cancelled".into())}for (i,&x) in xs.iter().enumerate(){let Some(d)=checked_disparity(&grays[&a.frame],&grays[&b.frame],q.width,x,y,s,&mut tests)else{continue};
 let corrected=d as f64+b.intrinsics.cx-k.cx;if corrected<=0.{continue}let z=k.fx*delta[0]/corrected;if !(0.001..=1e6).contains(&z){continue}let ray=k.ray([x as f64+0.5,y as f64+0.5]);let v=a.pose.rotate(ray.map(|v|v*z));let world=std::array::from_fn(|i|v[i]+a.pose.translation[i]);if world.iter().any(|v|!v.is_finite()||v.abs()>1e6){continue}let p=j*nx+i;depth[p]=Some(z);index[p]=Some(verts.len());verts.push(Vertex{world,rgb:color(&rasters[&a.frame],y*q.width+x)});uv.push([(x as f64+0.5)/q.width as f64,(y as f64+0.5)/q.height as f64]);
 }}
 let mut triangles=vec![];let mut omitted=0;for j in 0..ny-1{for i in 0..nx-1{let p=j*nx+i;for t in [[p,p+1,p+nx],[p+1,p+nx+1,p+nx]]{if let [Some(a),Some(b),Some(c)]=t.map(|k|depth[k]){let lo=a.min(b).min(c);let hi=a.max(b).max(c);if (hi-lo)/lo<=s.max_relative_jump{triangles.push(t.map(|k|index[k].unwrap()));continue}}omitted+=1;}}}
 let valid=verts.len();let mesh=if triangles.is_empty(){None}else{Some(Mesh{intrinsics:k,pose:Some(a.pose),poses:BTreeMap::new(),vertices:verts,triangles,texture:if s.texture{Some(super::mesh3d::Texture{width:q.width,height:q.height,rgb8:rasters[&a.frame].clone(),uv})}else{None},occlusion:None})};Ok(Dense{grid:[nx,ny],attempted:nx*ny,valid,omitted_triangles:omitted,patch_tests:tests,mesh,depth_samples:depth,sample_x:xs,sample_y:ys,scope:"rectified stereo sampled grid, integer disparity, bidirectional uniqueness, vertex colors, no hole filling or learned depth"})
}
pub fn run(q:&Request,rasters:&BTreeMap<u64,Vec<u8>>,cancel:&dyn Fn()->bool)->Result<Report>{
 let start=std::time::Instant::now();let(w,h)=(q.width,q.height);let [x,y,rw,rh]=q.roi;
 if !(16..=384).contains(&w)||!(16..=384).contains(&h)||!(2..=16).contains(&q.views.len())||(q.views.len()==2&&q.stereo.is_none())||!(1..=12).contains(&q.radius)||rw==0||rh==0||x.checked_add(rw).is_none_or(|v|v>w)||y.checked_add(rh).is_none_or(|v|v>h){return Err("automatic reconstruction geometry/ROI contract".into())}
 let views:BTreeMap<_,_>=q.views.iter().map(|v|(v.frame,v)).collect();if views.len()!=q.views.len()||rasters.len()!=views.len()||!views.contains_key(&q.reference_frame)||q.views.iter().any(|v|!v.pose.valid()||!v.intrinsics.valid(w,h)||rasters.get(&v.frame).is_none_or(|r|r.len()!=w*h*3||digest(r)!=v.raster_sha256)){return Err("automatic reconstruction raster/calibration identity".into())}
 let grays:BTreeMap<_,_>=rasters.iter().map(|(&id,v)|(id,gray(v))).collect();let a=&grays[&q.reference_frame];let mut mask=vec![0;w*h];for j in y..y+rh{mask[j*w+x..j*w+x+rw].fill(1)}let anchor=Anchor::prepare_dense(a,&mask,w,h)?;
 let mut by_point=BTreeMap::<(usize,usize),Vec<Observation>>::new();let mut pair_matches=vec![];
 for (&id,b) in &grays{if id==q.reference_frame{continue}if cancel(){return Err("automatic reconstruction cancelled".into())}let matches=anchor.propagate(b,q.radius)?;pair_matches.push((id,matches.points.len()));for p in matches.points{let key=(p.before[0]as usize,p.before[1]as usize);by_point.entry(key).or_default().push(Observation{frame:id,xy:p.after.map(|v|v+0.5)});}}
 let mut tracks=vec![];for ((x,y),mut observations) in by_point{if observations.len()<2{continue}observations.push(Observation{frame:q.reference_frame,xy:[x as f64+0.5,y as f64+0.5]});observations.sort_by_key(|o|o.frame);tracks.push(Track{id:tracks.len()as u64+1,rgb:color(&rasters[&q.reference_frame],y*w+x),observations});}
 let matched_tracks=tracks.len();let request=reconstruction::Request{width:w,height:h,source_sha256:q.source_sha256.clone(),calibration_provenance:q.calibration_provenance.clone(),views:q.views.clone(),tracks,triangles:vec![],render_frame:q.reference_frame,max_error_px:q.max_error_px};
 let sparse=reconstruction::run(&request,cancel)?;let dense=q.stereo.as_ref().map(|s|dense(q,s,&views,rasters,&grays,cancel)).transpose()?;Ok(Report{sparse,matched_tracks,pair_matches,dense,elapsed_us:start.elapsed().as_micros()})
}
