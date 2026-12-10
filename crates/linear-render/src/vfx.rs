//! Source-coordinate chroma matte, despill and animated polygon roto, shared by CPU and GPU preparation.
use serde::{Serialize,Deserialize};
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Chroma{pub color:[f32;3],pub tolerance:f32,pub softness:f32,pub despill:f32}
impl Chroma{pub fn valid(&self)->bool{self.color.iter().all(|v|(0.0..=1.).contains(v))&&self.color.iter().sum::<f32>()>0.01&&(0.0..=1.).contains(&self.tolerance)&&(0.001..=1.).contains(&self.softness)&&(0.0..=1.).contains(&self.despill)}pub fn apply(&self,rgb:[f32;3])->([f32;3],f32){let norm=|c:[f32;3]|{let sum=c.iter().sum::<f32>().max(1e-6);c.map(|v|v/sum)};let a=norm(rgb);let b=norm(self.color);let d=(a.iter().zip(b).map(|(x,y)|(x-y).powi(2)).sum::<f32>()).sqrt();let t=((d-self.tolerance)/self.softness).clamp(0.,1.);let alpha=t*t*(3.-2.*t);let k=(0..3).max_by(|&i,&j|self.color[i].total_cmp(&self.color[j])).unwrap();let others=(0..3).filter(|&i|i!=k).map(|i|rgb[i]).fold(0.,f32::max);let mut c=rgb;c[k]-=(c[k]-others).max(0.)*self.despill*(1.-alpha);(c,alpha)}}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct RotoKey{pub frame:u64,pub points:Vec<[f32;2]>}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Roto{pub keys:Vec<RotoKey>,pub feather:f32,#[serde(default)]pub invert:bool}
impl Roto{pub fn valid(&self)->bool{!self.keys.is_empty()&&self.keys.len()<=4096&&(0.0..=0.25).contains(&self.feather)&&self.keys.windows(2).all(|w|w[0].frame<w[1].frame)&&self.keys.iter().all(|k|(3..=128).contains(&k.points.len())&&k.points.len()==self.keys[0].points.len()&&k.points.iter().flatten().all(|v|(-1.0..=2.).contains(v)))}pub fn at(&self,f:u64)->Vec<[f32;2]>{let i=self.keys.partition_point(|k|k.frame<=f);if i==0{return self.keys[0].points.clone()}if i==self.keys.len(){return self.keys[i-1].points.clone()}let(a,b)=(&self.keys[i-1],&self.keys[i]);let t=(f-a.frame)as f32/(b.frame-a.frame)as f32;a.points.iter().zip(&b.points).map(|(a,b)|[a[0]+t*(b[0]-a[0]),a[1]+t*(b[1]-a[1])]).collect()}pub fn coverage(&self,points:&[[f32;2]],p:[f32;2])->f32{let mut inside=false;let mut distance=f32::INFINITY;for (a,b) in points.iter().zip(points.iter().cycle().skip(1)){if (a[1]>p[1])!=(b[1]>p[1])&&p[0]<(b[0]-a[0])*(p[1]-a[1])/(b[1]-a[1])+a[0]{inside=!inside}let d=[b[0]-a[0],b[1]-a[1]];let q=[p[0]-a[0],p[1]-a[1]];let t=((q[0]*d[0]+q[1]*d[1])/(d[0]*d[0]+d[1]*d[1]).max(1e-12)).clamp(0.,1.);distance=distance.min((q[0]-t*d[0]).hypot(q[1]-t*d[1]));}let a=if self.feather==0.{if inside{1.}else{0.}}else{let t=(0.5+if inside{distance/self.feather}else{-distance/self.feather}).clamp(0.,1.);t*t*(3.-2.*t)};if self.invert{1.-a}else{a}}}
#[cfg(test)]mod tests{use super::*;#[test]fn green(){let k=Chroma{color:[0.,1.,0.],tolerance:0.1,softness:0.2,despill:1.};assert_eq!(k.apply([0.,0.5,0.]).1,0.);assert_eq!(k.apply([1.,0.,0.]).1,1.);}#[test]fn roto(){let r=Roto{keys:vec![RotoKey{frame:0,points:vec![[0.,0.],[1.,0.],[1.,1.],[0.,1.]]}],feather:0.05,invert:false};assert!(r.valid());let p=r.at(0);assert_eq!(r.coverage(&p,[0.5,0.5]),1.);assert_eq!(r.coverage(&p,[1.2,0.5]),0.);}}

/// FilmCraft project/src/mask.rs, 9e131cf131a3878d73ef3a853f2ff788e5f2a9c3:
/// quarter-circle constant and four-vertex ellipse construction adapted to normalized
/// coordinates. MIT license retained at third_party/filmcraft/LICENSE-MIT.
pub const BEZIER_KAPPA:f64=0.552_284_749_830_793_4;
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezierVertex{pub p:[f32;2],#[serde(default)]pub t_in:[f32;2],#[serde(default)]pub t_out:[f32;2]}
impl BezierVertex{
 pub fn smooth(p:[f32;2],t:[f32;2])->Self{Self{p,t_in:t.map(|v|-v),t_out:t}}
}
pub fn ellipse_vertices(center:[f32;2],radius:[f32;2])->Vec<BezierVertex>{
 let [x,y]=center;let [rx,ry]=radius;let k=BEZIER_KAPPA as f32;
 vec![BezierVertex::smooth([x,y-ry],[rx*k,0.]),BezierVertex::smooth([x+rx,y],[0.,ry*k]),BezierVertex::smooth([x,y+ry],[-rx*k,0.]),BezierVertex::smooth([x-rx,y],[0.,-ry*k])]
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezierKey{pub frame:u64,pub vertices:Vec<BezierVertex>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezierMask{pub keys:Vec<BezierKey>,pub feather:f32}
impl BezierMask{
 /// Fixed sample count preserves point correspondence through existing Roto keyframes.
 /// Bounded approximation, not FilmCraft's adaptive 0.05px flattening.
 pub fn to_roto(&self)->Option<Roto>{self.flatten(None)}
 /// Adapted Wang chord-count bound from FilmCraft project/src/mask.rs (MIT).
 /// Shared maximum count per segment across keyframes preserves point identity.
 pub fn to_roto_at_size(&self,size:[f32;2],tol:f32)->Option<Roto>{if size.iter().any(|v|!v.is_finite()||*v<=0.)||!tol.is_finite()||!(0.05..=2.).contains(&tol){return None}self.flatten(Some((size,tol)))}
 fn flatten(&self,metric:Option<([f32;2],f32)>)->Option<Roto>{
 let n=self.keys.first()?.vertices.len();
 if !(3..=16).contains(&n)||self.keys.len()>600||self.keys[0].frame!=0||!self.keys.windows(2).all(|w|w[0].frame<w[1].frame)||!(0.0..=0.25).contains(&self.feather){return None}
 let inside=|p:[f32;2]|p.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v));
 let mut steps=vec![if metric.is_some(){1}else{8};n];
 if let Some((size,tol))=metric{for key in &self.keys{if key.vertices.len()!=n{return None}for i in 0..n{let a=&key.vertices[i];let b=&key.vertices[(i+1)%n];let q:[f32;2]=std::array::from_fn(|j|a.p[j]+a.t_out[j]);let r:[f32;2]=std::array::from_fn(|j|b.p[j]+b.t_in[j]);if ![a.p,q,r,b.p].into_iter().all(inside){return None}let norm=|v:[f32;2]|(v[0]*size[0]).hypot(v[1]*size[1]);let d1=norm(std::array::from_fn(|j|a.p[j]-2.*q[j]+r[j]));let d2=norm(std::array::from_fn(|j|q[j]-2.*r[j]+b.p[j]));let count=if a.t_out==[0.;2]&&b.t_in==[0.;2]{1}else{((0.75*d1.max(d2)/tol).sqrt().ceil()as usize).max(1)};if count>128{return None}steps[i]=steps[i].max(count);}}}
 if steps.iter().sum::<usize>()>128{return None}
 let mut keys=vec![];
 for key in &self.keys{
 if key.vertices.len()!=n{return None}
 let mut points=Vec::with_capacity(n*8);
 for i in 0..n{let a=&key.vertices[i];let b=&key.vertices[(i+1)%n];let q=std::array::from_fn(|j|a.p[j]+a.t_out[j]);let r=std::array::from_fn(|j|b.p[j]+b.t_in[j]);if ![a.p,q,r,b.p].into_iter().all(inside){return None}
 for step in 0..steps[i]{let t=step as f32/steps[i]as f32;let u=1.-t;points.push(std::array::from_fn(|j|u*u*u*a.p[j]+3.*u*u*t*q[j]+3.*u*t*t*r[j]+t*t*t*b.p[j]));}}
 let area=points.iter().zip(points.iter().cycle().skip(1)).map(|(a,b)|a[0]*b[1]-a[1]*b[0]).sum::<f32>().abs()/2.;
 if area<0.0001||points.iter().zip(points.iter().cycle().skip(1)).any(|(a,b)|(a[0]-b[0]).hypot(a[1]-b[1])<1e-6){return None}
 // Reject nonadjacent segment intersections; touching is not accepted either.
 let cross=|a:[f32;2],b:[f32;2],c:[f32;2]|(b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0]);
 let on=|a:[f32;2],b:[f32;2],c:[f32;2]|cross(a,b,c).abs()<1e-8&&c[0]>=a[0].min(b[0])&&c[0]<=a[0].max(b[0])&&c[1]>=a[1].min(b[1])&&c[1]<=a[1].max(b[1]);
 for i in 0..points.len(){let ni=(i+1)%points.len();for j in i+1..points.len(){let nj=(j+1)%points.len();if ni==j||nj==i{continue}
 let(a,b,c,d)=(points[i],points[ni],points[j],points[nj]);if cross(a,b,c)*cross(a,b,d)<0.&&cross(c,d,a)*cross(c,d,b)<0.||on(a,b,c)||on(a,b,d)||on(c,d,a)||on(c,d,b){return None}
 }}
 keys.push(RotoKey{frame:key.frame,points});
 }
 let r=Roto{keys,feather:self.feather,invert:false};r.valid().then_some(r)
 }
}
#[cfg(test)]mod bezier_tests{use super::*;
 #[test]fn ellipse_adapter(){let m=BezierMask{keys:vec![BezierKey{frame:0,vertices:ellipse_vertices([0.5,0.5],[0.2,0.3])},BezierKey{frame:10,vertices:ellipse_vertices([0.6,0.5],[0.2,0.3])}],feather:0.01};let r=m.to_roto().unwrap();assert_eq!(r.keys[0].points.len(),32);assert!((r.at(5)[0][0]-0.55).abs()<1e-6);assert_eq!(r.coverage(&r.at(5),[0.55,0.5]),1.);assert_eq!(r.coverage(&r.at(5),[0.05,0.05]),0.);}
}

/// One-pixel edge falloff adapted from FilmCraft render/src/mask.rs at
/// 9e131cf131a3878d73ef3a853f2ff788e5f2a9c3, MIT; see third_party/filmcraft.
/// Distances are in output raster pixels, preserving aspect and zoom.
impl Roto{
 pub fn hard_coverage_pixels(&self,points:&[[f32;2]],p:[f32;2],size:[f32;2])->f32{
  let [w,h]=size;let mut inside=false;let mut d2=f32::INFINITY;
  for(a,b)in points.iter().zip(points.iter().cycle().skip(1)){
   if (a[1]>p[1])!=(b[1]>p[1])&&p[0]<(b[0]-a[0])*(p[1]-a[1])/(b[1]-a[1])+a[0]{inside=!inside}
   let(dx,dy)=((b[0]-a[0])*w,(b[1]-a[1])*h);let(qx,qy)=((p[0]-a[0])*w,(p[1]-a[1])*h);
   let l2=dx*dx+dy*dy;let t=if l2>0.{((qx*dx+qy*dy)/l2).clamp(0.,1.)}else{0.};
   let(ex,ey)=(qx-dx*t,qy-dy*t);d2=d2.min(ex*ex+ey*ey);
  }
  let d=d2.sqrt();let a=(0.5+if inside{d}else{-d}).clamp(0.,1.);if self.invert{1.-a}else{a}
 }
}
#[cfg(test)]mod raster_edge_tests{use super::*;
 #[test]fn fractional_edge_and_aspect(){let r=Roto{keys:vec![RotoKey{frame:0,points:vec![[0.25,0.25],[0.75,0.25],[0.75,0.75],[0.25,0.75]]}],feather:0.,invert:false};let p=r.at(0);let f=|x,y|r.hard_coverage_pixels(&p,[x,y],[200.,100.]);assert!((f(0.25,0.5)-0.5).abs()<1e-6);assert!((f(0.25+0.25/200.,0.5)-0.75).abs()<1e-5);assert!((f(0.5,0.25-0.25/100.)-0.25).abs()<1e-5);assert_eq!(f(0.5,0.5),1.);assert_eq!(f(0.1,0.1),0.);}
}

#[cfg(test)]mod adaptive_bezier_tests{use super::*;
 #[test]fn pixel_bound_and_shared_topology(){let m=BezierMask{keys:vec![BezierKey{frame:0,vertices:ellipse_vertices([0.5,0.5],[0.12,0.16])},BezierKey{frame:10,vertices:ellipse_vertices([0.5,0.5],[0.24,0.30])}],feather:0.};let low=m.to_roto_at_size([320.,180.],0.5).unwrap();let high=m.to_roto_at_size([1920.,1080.],0.5).unwrap();assert!(high.keys[0].points.len()>low.keys[0].points.len());assert_eq!(high.keys[0].points.len(),high.keys[1].points.len());assert!(m.to_roto_at_size([7680.,4320.],0.05).is_none());}
}
