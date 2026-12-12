//! PR016 R3: calibrated metric geometry, independent of monocular relative depth.
//! Optical-axis Z in meters, known pinhole intrinsics (undistorted images),
//! optional supplied rigid camera-to-world poses. Never edits the timeline.
use crate::spatial_depth::MaskReport;
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,io::Read,time::Instant};
type V=[f64;3];
fn dot(a:V,b:V)->f64{a.iter().zip(b).map(|(x,y)|x*y).sum()}
fn add(a:V,b:V)->V{std::array::from_fn(|i|a[i]+b[i])}
fn sub(a:V,b:V)->V{std::array::from_fn(|i|a[i]-b[i])}
fn mul(a:V,s:f64)->V{a.map(|v|v*s)}
fn cross(a:V,b:V)->V{[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]]}
fn norm(a:V)->f64{dot(a,a).sqrt()}
fn hash(b:&[u8])->String{format!("{:x}",Sha256::digest(b))}
fn digest_ok(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
pub struct Intrinsics{pub fx:f64,pub fy:f64,pub cx:f64,pub cy:f64}
impl Intrinsics{
 pub(crate) fn valid(self,w:usize,h:usize)->bool{[self.fx,self.fy,self.cx,self.cy].iter().all(|x|x.is_finite())&&self.fx>=0.1*w as f64&&self.fx<=100.*w as f64&&self.fy>=0.1*h as f64&&self.fy<=100.*h as f64&&(0.0..w as f64).contains(&self.cx)&&(0.0..h as f64).contains(&self.cy)}
 pub(crate) fn ray(self,p:[f64;2])->V{[(p[0]-self.cx)/self.fx,(p[1]-self.cy)/self.fy,1.]}
 pub(crate) fn project(self,p:V)->Option<[f64;2]>{if p[2]<=0.001||!p.iter().all(|v|v.is_finite()){return None}Some([self.fx*p[0]/p[2]+self.cx,self.fy*p[1]/p[2]+self.cy])}
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
pub struct Pose{pub rotation:[[f64;3];3],pub translation:V}
impl Pose{
 pub(crate) fn valid(self)->bool{self.rotation.iter().flatten().chain(self.translation.iter()).all(|v|v.is_finite()&&v.abs()<=1e6)&&
 (0..3).all(|i|(0..3).all(|j|(dot(self.rotation[i],self.rotation[j])-if i==j{1.}else{0.}).abs()<=1e-6))&&
 (dot(self.rotation[0],cross(self.rotation[1],self.rotation[2]))-1.).abs()<=1e-6}
 pub(crate) fn rotate(self,p:V)->V{self.rotation.map(|r|dot(r,p))}
 fn world(self,p:V)->V{add(self.rotate(p),self.translation)}
 pub(crate) fn camera(self,p:V)->V{let p=sub(p,self.translation);std::array::from_fn(|i|(0..3).map(|j|self.rotation[j][i]*p[j]).sum())}
}
#[derive(Deserialize)]pub struct Map{pub frame:u64,pub raster_sha256:String,pub metric_z_sha256:Option<String>,pub intrinsics:Intrinsics,pub camera_to_world:Option<Pose>,#[serde(default)]pub cut:bool}
#[derive(Deserialize)]pub struct Anchor{pub frame:u64,pub id:u64,pub corners_px:[[f64;2];4]}
#[derive(Deserialize)]pub struct Request{pub mask_report:MaskReport,pub maps:Vec<Map>,pub calibration_sha256:String,pub depth_provenance:String,pub anchor:Option<Anchor>}
#[derive(Clone,Debug,Serialize)]pub struct Plane{pub normal_camera:V,pub distance_camera_m:f64,pub normal_world:Option<V>,pub distance_world_m:Option<f64>,pub centroid_camera_m:V,pub centroid_world_m:Option<V>,pub samples:usize,pub fit_inliers:usize,pub validation_samples:usize,pub validation_rmse_relative:f64,pub validation_p90_relative:f64,pub validation_rmse_m:f64,pub support_condition:f64}
#[derive(Serialize)]pub struct Object{pub id:u64,pub state:&'static str,pub plane:Option<Plane>}
#[derive(Serialize)]pub struct Placement{pub id:u64,pub anchor_frame:u64,pub state:&'static str,pub corners_px:Option<[[f64;2];4]>,pub normal_delta_deg:Option<f64>,pub plane_delta_m:Option<f64>}
#[derive(Serialize)]pub struct PlaneRelation{pub a:u64,pub b:u64,pub visible_centroid_distance_m:f64,pub unoriented_normal_angle_deg:f64,pub parallel_plane_separation_m:Option<f64>}
fn plane_relation(a:&Object,b:&Object)->Option<PlaneRelation>{
 let(x,y)=(a.plane.as_ref()?,b.plane.as_ref()?);
 let cosine=dot(x.normal_camera,y.normal_camera).clamp(-1.,1.);let angle=cosine.abs().acos().to_degrees();
 // A unique distance between planes exists only when parallel. For
 // near-parallel planes use no scalar separation; retain centroid distance.
 let separation=if angle<=1e-5{Some((x.distance_camera_m-if cosine<0.{-y.distance_camera_m}else{y.distance_camera_m}).abs())}else{None};
 Some(PlaneRelation{a:a.id,b:b.id,visible_centroid_distance_m:norm(sub(x.centroid_camera_m,y.centroid_camera_m)),unoriented_normal_angle_deg:angle,parallel_plane_separation_m:separation})
}
#[derive(Serialize)]pub struct Frame{pub frame:u64,pub raster_sha256:String,pub metric_z_sha256:Option<String>,pub objects:Vec<Object>,pub relations:Vec<PlaneRelation>,pub placement:Option<Placement>}
#[derive(Default,Serialize)]pub struct Audit{pub attempted:usize,pub accepted:usize,pub rejected:usize,pub missing_maps:usize,pub placement_accepted:usize,pub placement_rejected:usize,pub sampled_pixels:usize,pub plane_relations:usize,pub elapsed_ms:f64}
#[derive(Serialize)]pub struct Report{pub source_sha256:String,pub association:String,pub calibration_sha256:String,pub depth_provenance:String,pub frames:Vec<Frame>,pub audit:Audit,pub scope:&'static str,pub applied:bool}
#[derive(Clone,Copy)]struct Sample{ray:V,z:f64}
fn percentile(mut a:Vec<f64>,p:f64)->f64{a.sort_unstable_by(f64::total_cmp);let k=p*(a.len()-1)as f64;let i=k.floor()as usize;let j=k.ceil()as usize;a[i]+(a[j]-a[i])*(k-i as f64)}
// Centered least squares: inverse Z = a*x + b*y + c, a plane under
// the pinhole model. Condition gate rejects narrow/collinear support.
fn fit(s:&[Sample])->Option<(V,f64)>{
 if s.len()<24{return None}let n=s.len()as f64;
 let mean=[s.iter().map(|p|p.ray[0]).sum::<f64>()/n,s.iter().map(|p|p.ray[1]).sum::<f64>()/n,s.iter().map(|p|1./p.z).sum::<f64>()/n];
 let(mut xx,mut yy,mut xy,mut xz,mut yz)=(0.,0.,0.,0.,0.);
 for p in s{let x=p.ray[0]-mean[0];let y=p.ray[1]-mean[1];let z=1./p.z-mean[2];xx+=x*x;yy+=y*y;xy+=x*y;xz+=x*z;yz+=y*z}
 let trace=xx+yy;let det=xx*yy-xy*xy;if trace<=1e-10||det<=0.{return None}let condition=det/(trace*trace);if condition<0.01{return None}
 let a=(yy*xz-xy*yz)/det;let b=(xx*yz-xy*xz)/det;let q=[a,b,mean[2]-a*mean[0]-b*mean[1]];
 if !q.iter().all(|v|v.is_finite())||norm(q)<=1e-9{return None}Some((q,condition))
}
fn z_pred(q:V,p:Sample)->Option<f64>{let v=dot(q,p.ray);(v>1e-9).then_some(1./v)}
fn relative(q:V,p:Sample)->f64{z_pred(q,p).map_or(f64::INFINITY,|v|(v-p.z).abs()/p.z)}
fn plane(samples:&[Sample],pose:Option<Pose>)->Option<Plane>{
 if samples.len()<64{return None}
 // Fixed disjoint spatial sample partition. Only training selects parameters.
 let mut train=vec![];let mut valid=vec![];for(i,&p)in samples.iter().enumerate(){if i%5==0{valid.push(p)}else{train.push(p)}}
 if valid.len()<12{return None}let total=train.len();let mut active=train.clone();
 for _ in 0..3{let(q,_)=fit(&active)?;let cutoff=(3.*percentile(train.iter().map(|&p|relative(q,p)).collect(),0.5)).clamp(0.005,0.05);active=train.iter().copied().filter(|&p|relative(q,p)<=cutoff).collect();if active.len()*100<75*total{return None}}
 let(q,condition)=fit(&active)?;let mut errors=Vec::new();let mut sq=0.;let mut sq_m=0.;
 for &p in &valid{let z=z_pred(q,p)?;let e=(z-p.z).abs();let r=e/p.z;errors.push(r);sq+=r*r;sq_m+=e*e}
 let rmse=(sq/valid.len()as f64).sqrt();let p90=percentile(errors,0.9);if rmse>0.015||p90>0.02{return None}
 let l=norm(q);let normal=mul(q,1./l);let distance=1./l;let centroid=mul(active.iter().fold([0.;3],|s,p|add(s,mul(p.ray,p.z))),1./active.len()as f64);
 let nw=pose.map(|p|p.rotate(normal));let dw=pose.zip(nw).map(|(p,n)|distance+dot(n,p.translation));
 Some(Plane{normal_camera:normal,distance_camera_m:distance,normal_world:nw,distance_world_m:dw,centroid_camera_m:centroid,centroid_world_m:pose.map(|p|p.world(centroid)),samples:samples.len(),fit_inliers:active.len(),validation_samples:valid.len(),validation_rmse_relative:rmse,validation_p90_relative:p90,validation_rmse_m:(sq_m/valid.len()as f64).sqrt(),support_condition:condition})
}
fn pixel(p:[f64;2],w:usize,h:usize)->Option<usize>{if !p.iter().all(|v|v.is_finite())||p[0]<0.||p[1]<0.||p[0]>=w as f64||p[1]>=h as f64{return None}Some(p[1].floor()as usize*w+p[0].floor()as usize)}
fn valid_quad(p:[[f64;2];4])->bool{let mut sign=0.;for i in 0..4{let a=p[i];let b=p[(i+1)%4];let c=p[(i+2)%4];let z=(b[0]-a[0])*(c[1]-b[1])-(b[1]-a[1])*(c[0]-b[0]);if !z.is_finite()||z.abs()<1e-3||i>0&&z*sign<=0.{return false}sign=z;}true}
fn inside(rs:&[[usize;2]],p:usize)->bool{let i=rs.partition_point(|v|v[0]<=p);i>0&&p-rs[i-1][0]<rs[i-1][1]}
// Canonical receipt: little-endian dimensions, frame, K, pose presence,
 // rotation (row major), translation, and cut flag. This binds values, not
 // the physical validity of the caller's calibration.
fn calibration_digest(q:&Request)->String{
 let mut h=Sha256::new();h.update(b"edit-calibration-v1");h.update((q.mask_report.width as u64).to_le_bytes());h.update((q.mask_report.height as u64).to_le_bytes());
 for m in &q.maps{h.update(m.frame.to_le_bytes());for v in [m.intrinsics.fx,m.intrinsics.fy,m.intrinsics.cx,m.intrinsics.cy]{h.update(v.to_le_bytes());}
 h.update([u8::from(m.camera_to_world.is_some())]);if let Some(p)=m.camera_to_world{for v in p.rotation.iter().flatten().chain(p.translation.iter()){h.update(v.to_le_bytes());}}
 h.update([u8::from(m.cut)]);
 }format!("{:x}",h.finalize())
}
fn quad_support(c:[[f64;2];4],rs:&[[usize;2]],w:usize,h:usize)->bool{
 // Sample the entire projected quadrilateral, not just its vertices.
 let mut ok=0;for y in 0..5{for x in 0..5{let(u,v)=(x as f64/4.,y as f64/4.);let p=std::array::from_fn(|k|(1.-v)*((1.-u)*c[0][k]+u*c[1][k])+v*((1.-u)*c[3][k]+u*c[2][k]));if pixel(p,w,h).is_some_and(|p|inside(rs,p)){ok+=1}}}ok>=23
}
pub fn run(q:&Request,mut packed:impl Read)->Result<Report,String>{
 let t=Instant::now();let r=&q.mask_report;let(w,h)=(r.width,r.height);let n=w.checked_mul(h).ok_or("geometry dimensions")?;
 if !(16..=192).contains(&w)||!(16..=192).contains(&h)||r.applied||!digest_ok(&r.source_sha256)||!digest_ok(&q.calibration_sha256)||q.depth_provenance.is_empty()||q.depth_provenance.len()>128||!matches!(q.depth_provenance.as_str(),"calibrated_sensor_z_m"|"calibrated_stereo_z_m"|"synthetic_z_m")||crate::tracking_adaptive_masks::association_profile(&r.association).is_none()||r.frames.is_empty()||r.frames.len()>120||r.frames.len()!=q.maps.len()||r.frames.len()!=r.measured.len()||r.frames.len()!=r.raster_sha256.len(){return Err("metric geometry contract".into())}
 if calibration_digest(q)!=q.calibration_sha256{return Err("calibration receipt mismatch".into())}
 if let Some(a)=&q.anchor{if a.id==0||!valid_quad(a.corners_px)||a.corners_px.iter().any(|&p|pixel(p,w,h).is_none())||!r.frames.iter().any(|f|f.frame==a.frame){return Err("invalid anchor".into())}}
 let mut bytes=vec![0;n*4];let mut audit=Audit::default();let mut frames=vec![];let mut last=None;
 let mut anchor_world:Option<([[f64;3];4],V,f64)>=None;
 for(i,f)in r.frames.iter().enumerate(){let m=&q.maps[i];let obs=&r.measured[i];
 if f.frame!=m.frame||f.frame!=obs.frame||last.is_some_and(|v|f.frame<=v)||m.raster_sha256!=r.raster_sha256[i]||!digest_ok(&m.raster_sha256)||!m.intrinsics.valid(w,h)||m.camera_to_world.is_some_and(|p|!p.valid())||f.items.len()>32||obs.observations.len()>32{return Err("metric frame binding".into())}
 if m.cut||last.is_some_and(|v:u64|v.checked_add(1)!=Some(f.frame)){anchor_world=None}last=Some(f.frame);
 let mut d=None;if let Some(k)=&m.metric_z_sha256{if !digest_ok(k){return Err("metric map hash".into())}packed.read_exact(&mut bytes).map_err(|e|e.to_string())?;if hash(&bytes)!=*k{return Err("metric map identity".into())}d=Some(bytes.chunks_exact(4).map(|p|f32::from_le_bytes([p[0],p[1],p[2],p[3]])).collect::<Vec<_>>());}else{audit.missing_maps+=1}
 let mut objects=vec![];let mut ids=BTreeSet::new();let mut owner=vec![false;n];let mut placement=None;
 for x in &f.items{
 if x.id==0||!ids.insert(x.id)||!x.uncertainty.is_finite()||!(0.0..=1.0).contains(&x.uncertainty){return Err("metric identity".into())}
 let Some(rs)=&x.mask_runs else{continue};let mut end=0;let mut count=0;for &[s,l] in rs{let e=s.checked_add(l).ok_or("mask overflow")?;if l==0||s<end||e>n{return Err("invalid mask".into())}for v in &mut owner[s..e]{if *v{return Err("overlap".into())}*v=true}end=e;count+=l}
 let eligible=x.measured_index.is_some()&&x.uncertainty<=0.38&&matches!(x.state.as_str(),"semantic_anchor"|"measured_supported_mask_estimate"|"partial_visible_estimate")&&obs.observations.iter().any(|v|v.id==x.id&&v.detection_index==x.measured_index);
 let mut result=None;
 if let Some(z)=d.as_ref().filter(|_|eligible){
 audit.attempted+=1;let stride=count.div_ceil(4096).max(1);let mut samples=vec![];let mut k=0;let mut total=0;
 for &[s,l] in rs{for p in s..s+l{if k%stride==0{total+=1;let v=z[p]as f64;if v.is_finite()&&(0.01..=1000.).contains(&v){samples.push(Sample{ray:m.intrinsics.ray([(p%w)as f64+0.5,(p/w)as f64+0.5]),z:v});}}k+=1}}
 audit.sampled_pixels+=samples.len();if samples.len()*100>=80*total{result=plane(&samples,m.camera_to_world)}
 if result.is_some(){audit.accepted+=1}else{audit.rejected+=1}
 }
 if let Some(a)=q.anchor.as_ref().filter(|a|a.id==x.id&&f.frame>=a.frame){
 let mut p=Placement{id:x.id,anchor_frame:a.frame,state:"unresolved",corners_px:None,normal_delta_deg:None,plane_delta_m:None};
 if let(Some(pl),Some(pose))=(&result,m.camera_to_world){
 if let(Some(nw),Some(dw))=(pl.normal_world,pl.distance_world_m){
 if f.frame==a.frame{
 let mut world=[[0.;3];4];let mut ok=true;
 for (i,&v) in a.corners_px.iter().enumerate(){let ray=m.intrinsics.ray(v);let den=dot(pl.normal_camera,ray);if den<=1e-9||!pixel(v,w,h).is_some_and(|p|inside(rs,p)){ok=false;break}world[i]=pose.world(mul(ray,pl.distance_camera_m/den));}
 if ok&&quad_support(a.corners_px,rs,w,h){anchor_world=Some((world,nw,dw));}
 }
 if let Some((world,normal,dist))=anchor_world{
 let angle=dot(normal,nw).clamp(-1.,1.).acos().to_degrees();let delta=(dist-dw).abs();
 // Compare plane offsets locally at the original world anchor, not at the
 // world origin (offsets become unstable under rotations far from origin).
 let local=world.iter().map(|&v|(dot(nw,v)-dw).abs()).fold(0.,f64::max);
 p.normal_delta_deg=Some(angle);p.plane_delta_m=Some(local);
 if angle<=5.&&local<=0.02_f64.max(0.01*pl.distance_camera_m)&&delta.is_finite(){
 let mut corners=[[0.;2];4];let mut ok=true;for(i,&v)in world.iter().enumerate(){if let Some(c)=m.intrinsics.project(pose.camera(v)){if pixel(c,w,h).is_some_and(|p|inside(rs,p)){corners[i]=c}else{ok=false}}else{ok=false}}
 if ok&&valid_quad(corners)&&quad_support(corners,rs,w,h){p.state="calibrated_planar_candidate";p.corners_px=Some(corners);}
 }
 }
 }}
 if p.corners_px.is_some(){audit.placement_accepted+=1}else{audit.placement_rejected+=1}placement=Some(p);
 }
 objects.push(Object{id:x.id,state:if result.is_some(){"calibrated_plane_candidate"}else{"unresolved"},plane:result});
 }
 objects.sort_by_key(|v|v.id);let mut relations=vec![];for i in 0..objects.len(){for j in i+1..objects.len(){if let Some(p)=plane_relation(&objects[i],&objects[j]){relations.push(p)}}}audit.plane_relations+=relations.len();frames.push(Frame{frame:f.frame,raster_sha256:m.raster_sha256.clone(),metric_z_sha256:m.metric_z_sha256.clone(),objects,relations,placement});
 }
 let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("trailing metric map".into())}
 audit.elapsed_ms=t.elapsed().as_secs_f64()*1000.;Ok(Report{source_sha256:r.source_sha256.clone(),association:r.association.clone(),calibration_sha256:q.calibration_sha256.clone(),depth_provenance:q.depth_provenance.clone(),frames,audit,scope:"caller-supplied calibrated metric Z and poses; held-out within-surface fit, not independent sensor calibration or scene reconstruction",applied:false})
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn exact_plane_and_projection(){let k=Intrinsics{fx:100.,fy:100.,cx:48.,cy:48.};let q=[0.1,-0.08,0.5];let s:Vec<_>=(12..84).step_by(3).flat_map(|y|(12..84).step_by(3).map(move|x|{let ray=k.ray([x as f64,y as f64]);Sample{ray,z:1./dot(q,ray)}})).collect();let p=plane(&s,None).unwrap();assert!(p.validation_rmse_m<1e-10);assert!(norm(sub(p.normal_camera,mul(q,1./norm(q))))<1e-10);assert!((p.distance_camera_m-1./norm(q)).abs()<1e-10);let v=k.ray([20.,30.]);let p=k.project(mul(v,2.)).unwrap();assert!((p[0]-20.).hypot(p[1]-30.)<1e-12);}
 #[test]fn nonplanar_and_collinear_rejected(){let s:Vec<_>=(0..100).map(|i|{let x=(i%10)as f64/10.;let y=(i/10)as f64/10.;Sample{ray:[x,y,1.],z:1.+x*x+y*y}}).collect();assert!(plane(&s,None).is_none());let s:Vec<_>=(0..100).map(|i|Sample{ray:[i as f64/100.,0.,1.],z:2.}).collect();assert!(plane(&s,None).is_none());}
 #[test]fn rigid_transform_and_reflection(){let p=Pose{rotation:[[0.,-1.,0.],[1.,0.,0.],[0.,0.,1.]],translation:[1.,2.,3.]};assert!(p.valid());let x=[0.3,0.5,2.];assert!(norm(sub(p.camera(p.world(x)),x))<1e-12);let p=Pose{rotation:[[-1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],translation:[0.;3]};assert!(!p.valid());}
 #[test]fn parallel_plane_relation(){let s:Vec<_>=(0..100).map(|i|Sample{ray:[(i%10)as f64/10.-0.45,(i/10)as f64/10.-0.45,1.],z:2.}).collect();let mut t=s.clone();for p in &mut t{p.z=4.;}let a=Object{id:1,state:"test",plane:plane(&s,None)};let b=Object{id:2,state:"test",plane:plane(&t,None)};let r=plane_relation(&a,&b).unwrap();assert!((r.parallel_plane_separation_m.unwrap()-2.).abs()<1e-10);assert!(r.unoriented_normal_angle_deg<1e-5);assert!((r.visible_centroid_distance_m-2.).abs()<0.2);}
}
