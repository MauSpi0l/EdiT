//! Bounded per-frame projective overlay, normalized canvas coordinates.
//! Quad order: top-left, top-right, bottom-right, bottom-left of overlay.
//! Exact frame lookup; no extrapolation.
use serde::{Deserialize,Serialize};
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemporalQuad{pub frames:Vec<[[u32;2];4]>}
#[derive(Clone,Copy)]pub struct Warp{inverse:[[f64;3];3]}
fn project(m:[[f64;3];3],p:[f64;2])->Option<[f64;2]>{
 let d=m[2][0]*p[0]+m[2][1]*p[1]+m[2][2];if !d.is_finite()||d.abs()<1e-10{return None}
 let q=[(m[0][0]*p[0]+m[0][1]*p[1]+m[0][2])/d,(m[1][0]*p[0]+m[1][1]*p[1]+m[1][2])/d];q.iter().all(|v|v.is_finite()).then_some(q)
}
impl Warp{
 pub fn prepare(q:[[u32;2];4])->Option<Self>{
 if q.iter().flatten().any(|&v|v>1_000_000){return None}
 let p=q.map(|v|v.map(|x|x as f64/1e6));
 for i in 0..4{let a=p[i];let b=p[(i+1)%4];let c=p[(i+2)%4];let z=(b[0]-a[0])*(c[1]-b[1])-(b[1]-a[1])*(c[0]-b[0]);if z<=1e-6{return None}}
 let dx1=p[1][0]-p[2][0];let dx2=p[3][0]-p[2][0];let dx3=p[0][0]-p[1][0]+p[2][0]-p[3][0];
 let dy1=p[1][1]-p[2][1];let dy2=p[3][1]-p[2][1];let dy3=p[0][1]-p[1][1]+p[2][1]-p[3][1];
 let den=dx1*dy2-dx2*dy1;if den.abs()<1e-9{return None}
 let g=(dx3*dy2-dx2*dy3)/den;let h=(dx1*dy3-dx3*dy1)/den;
 if [1.,1.+g,1.+h,1.+g+h].iter().any(|v|!v.is_finite()||*v<0.05||*v>20.){return None}
 let m=[[p[1][0]-p[0][0]+g*p[1][0],p[3][0]-p[0][0]+h*p[3][0],p[0][0]],[p[1][1]-p[0][1]+g*p[1][1],p[3][1]-p[0][1]+h*p[3][1],p[0][1]],[g,h,1.]];
 let [[a,b,c],[d,e,f],[g,h,i]]=m;
 let adj=[[e*i-f*h,c*h-b*i,b*f-c*e],[f*g-d*i,a*i-c*g,c*d-a*f],[d*h-e*g,b*g-a*h,a*e-b*d]];
 let det=a*adj[0][0]+b*adj[1][0]+c*adj[2][0];if !det.is_finite()||det.abs()<1e-9{return None}
 let inv=adj.map(|r|r.map(|v|v/det));let unit=[[0.,0.],[1.,0.],[1.,1.],[0.,1.]];
 for k in 0..4{let a=project(m,unit[k])?;let b=project(inv,p[k])?;if (a[0]-p[k][0]).hypot(a[1]-p[k][1])>1e-9||(b[0]-unit[k][0]).hypot(b[1]-unit[k][1])>1e-9{return None}}
 Some(Self{inverse:inv})
 }
 pub fn uv(&self,p:[f64;2])->Option<[f32;2]>{let q=project(self.inverse,p)?;if q.iter().any(|v|!(0.0..1.).contains(v)){return None}Some(q.map(|v|v as f32))}
}
impl TemporalQuad{
 pub fn valid(&self)->bool{!self.frames.is_empty()&&self.frames.len()<=120&&self.frames.iter().all(|&q|Warp::prepare(q).is_some())}
 pub fn at(&self,frame:u64)->Option<Warp>{Warp::prepare(*self.frames.get(usize::try_from(frame).ok()?)?)}
 /// Transform source-normalized geometry using the same centered contain/cover
 /// fit used by the compositor. Cropped anchors fail rather than clamp.
 pub fn canvas(&self,source:[usize;2],dst:[u32;2],cover:bool)->Option<Self>{
 if !self.valid()||source.contains(&0)||dst.contains(&0){return None}
 let sx=dst[0]as f64/source[0]as f64;let sy=dst[1]as f64/source[1]as f64;let s=if cover{sx.max(sy)}else{sx.min(sy)};
 let scales=[s/sx,s/sy];let mut frames=vec![];
 for q in &self.frames{let mut p=[[0u32;2];4];for i in 0..4{for k in 0..2{let v=0.5+(q[i][k]as f64/1e6-0.5)*scales[k];if !(0.0..=1.).contains(&v){return None}p[i][k]=(v*1e6).round()as u32}}frames.push(p)}
 let out=Self{frames};out.valid().then_some(out)
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn perspective_inverse_and_crop(){let q=[[200000,200000],[800000,100000],[700000,800000],[300000,700000]];let w=Warp::prepare(q).unwrap();let p=w.uv([0.5,0.45]).unwrap();assert!(p.iter().all(|v|*v>0.&&*v<1.));assert!(w.uv([0.05,0.05]).is_none());assert!(Warp::prepare([q[0],q[2],q[1],q[3]]).is_none());let t=TemporalQuad{frames:vec![q]};assert!(t.at(1).is_none());assert!(t.canvas([1920,1080],[1080,1920],true).is_none());assert!(t.canvas([1920,1080],[1080,1920],false).is_some());}
}
