//! E17.2: bounded robust calibrated multiview triangulation; independent holdouts for camera translation.
use super::{Result,mesh3d::{Mesh,Vertex}};
use crate::spatial_geometry::{Intrinsics,Pose};
use serde::{Serialize,Deserialize};
use std::collections::{BTreeMap,BTreeSet};
type V=[f64;3];
fn dot(a:V,b:V)->f64{a.iter().zip(b).map(|(x,y)|x*y).sum()}
fn sub(a:V,b:V)->V{std::array::from_fn(|i|a[i]-b[i])}
fn unit(a:V)->V{let n=dot(a,a).sqrt();a.map(|v|v/n)}
fn dist(a:V,b:V)->f64{let d=sub(a,b);dot(d,d).sqrt()}
fn solve(mut a:[[f64;3];3],mut b:V)->Option<V>{let scale=a.iter().flatten().map(|v|v.abs()).fold(0.,f64::max);if scale<=1e-12{return None}for i in 0..3{let j=(i..3).max_by(|&j,&k|a[j][i].abs().total_cmp(&a[k][i].abs()))?;if a[j][i].abs()<scale*1e-8{return None}a.swap(i,j);b.swap(i,j);let d=a[i][i];for k in i..3{a[i][k]/=d;}b[i]/=d;let row=a[i];let rhs=b[i];for j in 0..3{if j==i{continue}let v=a[j][i];for k in i..3{a[j][k]-=v*row[k];}b[j]-=v*rhs;}}b.iter().all(|v|v.is_finite()&&v.abs()<=1e6).then_some(b)}
fn fit(rays:&[(V,V)])->Option<V>{let mut a=[[0.;3];3];let mut b=[0.;3];for &(c,d) in rays{for i in 0..3{for j in 0..3{let p=if i==j{1.}else{0.}-d[i]*d[j];a[i][j]+=p;b[i]+=p*c[j];}}}solve(a,b)}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct View{pub frame:u64,pub intrinsics:Intrinsics,pub pose:Pose,pub raster_sha256:String}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Observation{pub frame:u64,pub xy:[f64;2]}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Track{pub id:u64,pub rgb:[f32;3],pub observations:Vec<Observation>}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Request{pub width:usize,pub height:usize,pub source_sha256:String,pub calibration_provenance:String,pub views:Vec<View>,pub tracks:Vec<Track>,#[serde(default)]pub triangles:Vec<[u64;3]>,pub render_frame:u64,pub max_error_px:f64}
#[derive(Clone,Debug,Serialize)]pub struct Point{pub id:u64,pub world:Option<V>,pub inlier_frames:Vec<u64>,pub reprojection_rmse_px:Option<f64>,pub parallax_deg:Option<f64>,pub state:&'static str}
#[derive(Serialize)]pub struct Report{pub source_sha256:String,pub calibration_provenance:String,pub points:Vec<Point>,pub accepted:usize,pub rejected:usize,pub mesh:Option<Mesh>,pub omitted_triangles:usize,pub elapsed_us:u128,pub scope:&'static str}
fn digest(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn pixel(p:[f64;2],w:usize,h:usize)->bool{p[0]>=0.&&p[0]<w as f64&&p[1]>=0.&&p[1]<h as f64}
fn error(v:&View,p:V,xy:[f64;2])->f64{v.intrinsics.project(v.pose.camera(p)).map_or(f64::INFINITY,|q|(q[0]-xy[0]).hypot(q[1]-xy[1]))}
fn angle(a:V,b:V)->f64{dot(a,b).clamp(-1.,1.).acos().to_degrees()}
fn recover(t:&Track,views:&BTreeMap<u64,&View>,threshold:f64)->Point{
 let fail=|state|Point{id:t.id,world:None,inlier_frames:vec![],reprojection_rmse_px:None,parallax_deg:None,state};
 let obs:Vec<_>=t.observations.iter().map(|o|{let v=views[&o.frame];(o,v,(v.pose.translation,unit(v.pose.rotate(v.intrinsics.ray(o.xy)))))}).collect();
 let assess=|p:V|{let ids:Vec<_>=obs.iter().enumerate().filter_map(|(i,(o,v,_))|(error(v,p,o.xy)<=threshold).then_some(i)).collect();let cost=ids.iter().map(|&i|{let(o,v,_)=obs[i];error(v,p,o.xy).powi(2)}).sum::<f64>();(ids,cost)};
 let mut best:Option<(Vec<usize>,f64)>=None;
 for i in 0..obs.len(){for j in i+1..obs.len(){let a=obs[i].2;let b=obs[j].2;if dist(a.0,b.0)<1e-6||angle(a.1,b.1)<1.5{continue}if let Some(p)=fit(&[a,b]){let(ids,cost)=assess(p);if best.as_ref().is_none_or(|(old,c)|ids.len()>old.len()||ids.len()==old.len()&&cost<*c){best=Some((ids,cost));}}}}
 let Some((mut ids,_))=best else{return fail("insufficient_parallax")};if ids.len()<3||ids.len()*5<obs.len()*3{return fail("insufficient_consensus")}
 let mut point=[0.;3];for _ in 0..2{let rays:Vec<_>=ids.iter().map(|&i|obs[i].2).collect();let Some(p)=fit(&rays)else{return fail("ill_conditioned")};point=p;ids=assess(p).0;if ids.len()<3||ids.len()*5<obs.len()*3{return fail("insufficient_consensus")}}
 let mut parallax=0f64;for (i,&a) in ids.iter().enumerate(){for &b in &ids[i+1..]{parallax=parallax.max(angle(obs[a].2.1,obs[b].2.1));}}if parallax<1.5{return fail("insufficient_parallax")}
 let rmse=(ids.iter().map(|&i|error(obs[i].1,point,obs[i].0.xy).powi(2)).sum::<f64>()/ids.len()as f64).sqrt();
 Point{id:t.id,world:Some(point),inlier_frames:ids.iter().map(|&i|obs[i].0.frame).collect(),reprojection_rmse_px:Some(rmse),parallax_deg:Some(parallax),state:"calibrated_consensus"}
}
pub fn run(q:&Request,cancel:&dyn Fn()->bool)->Result<Report>{
 let start=std::time::Instant::now();if !(16..=8192).contains(&q.width)||!(16..=8192).contains(&q.height)||!(2..=16).contains(&q.views.len())||(q.views.len()<3&&!q.tracks.is_empty())||q.tracks.len()>4096||q.triangles.len()>2048||!digest(&q.source_sha256)||!matches!(q.calibration_provenance.as_str(),"synthetic"|"calibrated_external")||!(0.1..=5.).contains(&q.max_error_px){return Err("invalid reconstruction contract".into())}
 let views:BTreeMap<_,_>=q.views.iter().map(|v|(v.frame,v)).collect();if views.len()!=q.views.len()||!views.contains_key(&q.render_frame)||q.views.iter().any(|v|!digest(&v.raster_sha256)||!v.pose.valid()||!v.intrinsics.valid(q.width,q.height)){return Err("invalid view calibration".into())}
 let mut seen=BTreeSet::new();let mut points=vec![];let mut vertices=vec![];let mut map=BTreeMap::new();
 for t in &q.tracks{if cancel(){return Err("reconstruction cancelled".into())}let mut frames=BTreeSet::new();if t.id==0||!seen.insert(t.id)||!(3..=16).contains(&t.observations.len())||t.rgb.iter().any(|v|!v.is_finite()||v.abs()>65504.)||t.observations.iter().any(|o|!views.contains_key(&o.frame)||!frames.insert(o.frame)||!pixel(o.xy,q.width,q.height)){return Err("invalid track observations".into())}let p=recover(t,&views,q.max_error_px);if let Some(world)=p.world{map.insert(t.id,vertices.len());vertices.push(Vertex{world,rgb:t.rgb});}points.push(p);}
 let mut triangles=vec![];let mut omitted=0;for t in &q.triangles{if t.iter().any(|id|!seen.contains(id))||t[0]==t[1]||t[1]==t[2]||t[0]==t[2]{return Err("invalid authored topology".into())}if let (Some(&a),Some(&b),Some(&c))=(map.get(&t[0]),map.get(&t[1]),map.get(&t[2])){triangles.push([a,b,c]);}else{omitted+=1}}
 let accepted=vertices.len();let v=views[&q.render_frame];let mesh=if triangles.is_empty(){None}else{Some(Mesh{intrinsics:v.intrinsics,pose:Some(v.pose),poses:BTreeMap::new(),vertices,triangles,texture:None,occlusion:None})};
 Ok(Report{source_sha256:q.source_sha256.clone(),calibration_provenance:q.calibration_provenance.clone(),accepted,rejected:points.len()-accepted,points,mesh,omitted_triangles:omitted,elapsed_us:start.elapsed().as_micros(),scope:"static correspondences and supplied calibrated views; no automatic matching, unknown pose, dense geometry or verified physical scale"})
}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct Anchor{pub world:V,pub xy:[f64;2]}
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(deny_unknown_fields)]
pub struct CameraRequest{pub width:usize,pub height:usize,pub intrinsics:Intrinsics,pub rotation:[[f64;3];3],pub training:Vec<Anchor>,pub holdout:Vec<Anchor>,pub max_error_px:f64}
#[derive(Serialize)]pub struct CameraReport{pub pose:Pose,pub training_rmse_px:f64,pub holdout_rmse_px:f64,pub max_holdout_px:f64,pub scope:&'static str}
pub fn camera(q:&CameraRequest)->Result<CameraReport>{
 let mut pose=Pose{rotation:q.rotation,translation:[0.;3]};if !(16..=8192).contains(&q.width)||!(16..=8192).contains(&q.height)||!pose.valid()||!q.intrinsics.valid(q.width,q.height)||!(6..=128).contains(&q.training.len())||!(4..=128).contains(&q.holdout.len())||!(0.1..=5.).contains(&q.max_error_px){return Err("camera translation contract".into())}
 let all:Vec<_>=q.training.iter().chain(&q.holdout).collect();for(i,a)in all.iter().enumerate(){if !pixel(a.xy,q.width,q.height)||a.world.iter().any(|v|!v.is_finite()||v.abs()>1e6)||all[..i].iter().any(|b|dist(a.world,b.world)<1e-6){return Err("invalid or overlapping camera anchors".into())}}
 let rays:Vec<_>=q.training.iter().map(|a|(a.world,unit(pose.rotate(q.intrinsics.ray(a.xy))))).collect();pose.translation=fit(&rays).ok_or("degenerate camera translation")?;
 let residual=|a:&Anchor|q.intrinsics.project(pose.camera(a.world)).map_or(f64::INFINITY,|p|(p[0]-a.xy[0]).hypot(p[1]-a.xy[1]));let train=q.training.iter().map(|a|residual(a).powi(2)).sum::<f64>();let errors:Vec<_>=q.holdout.iter().map(residual).collect();let max=errors.iter().copied().fold(0.,f64::max);let tr=(train/q.training.len()as f64).sqrt();let hr=(errors.iter().map(|v|v*v).sum::<f64>()/errors.len()as f64).sqrt();if !pose.valid()||tr>q.max_error_px||max>q.max_error_px{return Err("camera reprojection gate failed".into())}
 Ok(CameraReport{pose,training_rmse_px:tr,holdout_rmse_px:hr,max_holdout_px:max,scope:"translation only, known orientation and intrinsics, disjoint supplied 3D anchors"})
}

// E17.4: local six-degree pose refinement, not global PnP initialization.
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub struct RefineRequest{pub width:usize,pub height:usize,pub intrinsics:Intrinsics,pub initial:Pose,pub training:Vec<Anchor>,pub holdout:Vec<Anchor>,pub max_error_px:f64}
#[derive(Serialize)]pub struct RefineReport{pub pose:Pose,pub initial_rmse_px:f64,pub training_rmse_px:f64,pub holdout_rmse_px:f64,pub max_holdout_px:f64,pub iterations:usize,pub scope:&'static str}
fn shift_pose(p:Pose,d:[f64;6])->Pose{
 let v=[d[0],d[1],d[2]];let t=dot(v,v).sqrt();let (s,c)=if t<1e-8{(1.-t*t/6.,0.5-t*t/24.)}else{(t.sin()/t,(1.-t.cos())/(t*t))};
 let k=[[0.,-v[2],v[1]],[v[2],0.,-v[0]],[-v[1],v[0],0.]];
 let r:[[f64;3];3]=std::array::from_fn(|i|std::array::from_fn(|j|{let base=if i==j{1.}else{0.};base+s*k[i][j]+c*(0..3).map(|l|k[i][l]*k[l][j]).sum::<f64>()}));
 Pose{rotation:std::array::from_fn(|i|std::array::from_fn(|j|(0..3).map(|l|r[i][l]*p.rotation[l][j]).sum())),translation:std::array::from_fn(|i|p.translation[i]+d[i+3])}
}
fn solve6(mut a:[[f64;6];6],mut b:[f64;6])->Option<[f64;6]>{
 let scale=a.iter().flatten().map(|x|x.abs()).fold(0.,f64::max);if scale<=1e-12{return None}
 for i in 0..6{let j=(i..6).max_by(|&j,&k|a[j][i].abs().total_cmp(&a[k][i].abs()))?;if a[j][i].abs()<scale*1e-10{return None}a.swap(i,j);b.swap(i,j);let d=a[i][i];for k in i..6{a[i][k]/=d;}b[i]/=d;let row=a[i];let rhs=b[i];for j in 0..6{if i==j{continue}let d=a[j][i];for k in i..6{a[j][k]-=d*row[k];}b[j]-=d*rhs;}}
 b.iter().all(|v|v.is_finite()).then_some(b)
}
pub fn refine(q:&RefineRequest,cancel:&dyn Fn()->bool)->Result<RefineReport>{
 if !(16..=8192).contains(&q.width)||!(16..=8192).contains(&q.height)||!q.initial.valid()||!q.intrinsics.valid(q.width,q.height)||!(8..=128).contains(&q.training.len())||!(4..=128).contains(&q.holdout.len())||!(0.1..=5.).contains(&q.max_error_px){return Err("pose refinement contract".into())}
 let all:Vec<_>=q.training.iter().chain(&q.holdout).collect();for(i,a)in all.iter().enumerate(){if !pixel(a.xy,q.width,q.height)||a.world.iter().any(|v|!v.is_finite()||v.abs()>1e6)||all[..i].iter().any(|b|dist(a.world,b.world)<1e-6){return Err("invalid or overlapping pose anchors".into())}}
 let project=|p:Pose,a:&Anchor|q.intrinsics.project(p.camera(a.world));
 let score=|p:Pose,anchors:&[Anchor]|->Option<(f64,f64)>{let(mut sum,mut max)=(0.,0f64);for a in anchors{let xy=project(p,a)?;let e=(xy[0]-a.xy[0]).hypot(xy[1]-a.xy[1]);sum+=e*e;max=max.max(e);}Some(((sum/anchors.len()as f64).sqrt(),max))};
 let mut p=q.initial;let initial=score(p,&q.training).ok_or("invalid initial pose projection")?.0;let mut cost=initial;let mut it=0;
 for _ in 0..40{if cancel(){return Err("pose refinement cancelled".into())}let mut normal=[[0.;6];6];let mut rhs=[0.;6];
  for a in &q.training{let xy=project(p,a).ok_or("invalid pose")?;let residual=[a.xy[0]-xy[0],a.xy[1]-xy[1]];let mut jac=[[0.;6];2];for k in 0..6{let mut d=[0.;6];d[k]=1e-5;let plus=project(shift_pose(p,d),a).ok_or("pose Jacobian")?;d[k]=-1e-5;let minus=project(shift_pose(p,d),a).ok_or("pose Jacobian")?;for j in 0..2{jac[j][k]=(plus[j]-minus[j])/2e-5;}}
   for i in 0..6{for j in 0..6{normal[i][j]+=jac[0][i]*jac[0][j]+jac[1][i]*jac[1][j];}rhs[i]+=jac[0][i]*residual[0]+jac[1][i]*residual[1];}}
  let d=solve6(normal,rhs).ok_or("ill-conditioned pose refinement")?;if d.iter().map(|x|x*x).sum::<f64>().sqrt()<1e-10{break}
  let mut accepted=false;for n in 0..12{let s=0.5f64.powi(n);let candidate=shift_pose(p,d.map(|v|v*s));if !candidate.valid(){continue}if let Some((e,_))=score(candidate,&q.training){if e<cost{p=candidate;cost=e;it+=1;accepted=true;break}}}if !accepted{break}
 }
 let (hold,max)=score(p,&q.holdout).ok_or("holdout behind camera")?;if cost>q.max_error_px||max>q.max_error_px{return Err("six-degree held-out pose gate failed".into())}
 Ok(RefineReport{pose:p,initial_rmse_px:initial,training_rmse_px:cost,holdout_rmse_px:hold,max_holdout_px:max,iterations:it,scope:"local six-degree refinement with supplied intrinsics, initial pose and disjoint 3D anchors; not global PnP or bundle adjustment"})
}
