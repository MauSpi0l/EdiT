//! Source-space alpha coverage. Exact u16 storage, bounded row-major RLE.
use serde::{Serialize,Deserialize};
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct RasterMask{pub width:usize,pub height:usize,pub runs_hex:String}
impl RasterMask{
 pub fn decode(&self)->Option<Vec<u16>>{
 let n=self.width.checked_mul(self.height)?;if self.width.min(self.height)<3||self.width.max(self.height)>192||self.runs_hex.len()>56000||self.runs_hex.len()%8!=0||self.runs_hex.is_empty(){return None}
 let bytes=self.runs_hex.as_bytes();let mut out=Vec::with_capacity(n);let mut previous=None;
 fn word(s:&[u8])->Option<u16>{s.iter().try_fold(0u16,|v,&c|{let a=match c{b'0'..=b'9'=>c-b'0',b'a'..=b'f'=>c-b'a'+10,_=>return None};Some((v<<4)|u16::from(a))})}
 for q in bytes.chunks_exact(8){let count=word(&q[..4])?as usize;let value=word(&q[4..])?;if count==0||previous==Some(value)||out.len().checked_add(count)?>n{return None}out.resize(out.len()+count,value);previous=Some(value);}
 (out.len()==n).then_some(out)
 }
 pub fn valid(&self)->bool{self.decode().is_some()}
 pub fn sample(&self,decoded:&[u16],u:f32,v:f32)->f32{
 if !(0.0..1.).contains(&u)||!(0.0..1.).contains(&v)||decoded.len()!=self.width*self.height{return 0.}
 let x=(u*self.width as f32-0.5).clamp(0.,(self.width-1)as f32);let y=(v*self.height as f32-0.5).clamp(0.,(self.height-1)as f32);
 let (a,b)=(x.floor()as usize,y.floor()as usize);let(c,d)=((a+1).min(self.width-1),(b+1).min(self.height-1));let fx=x-a as f32;let fy=y-b as f32;
 let p=|x,y|decoded[y*self.width+x]as f32/65535.;(p(a,b)*(1.-fx)+p(c,b)*fx)*(1.-fy)+(p(a,d)*(1.-fx)+p(c,d)*fx)*fy
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn hole_and_fractional_alpha(){let m=RasterMask{width:3,height:3,runs_hex:"0004ffff000180000004ffff".into()};let a=m.decode().unwrap();assert_eq!(a[4],32768);assert!((m.sample(&a,0.5,0.5)-32768./65535.).abs()<1e-6);let mut bad=m.clone();bad.runs_hex="000affff".into();assert!(!bad.valid());bad.runs_hex="0004ffff0005ffff".into();assert!(!bad.valid());assert_eq!(m.sample(&a,-0.1,0.5),0.);}}

/// Editable nested contours; even-odd fill. No crossing/touching loops.
/// Unlike raster coverage this is a geometric approximation.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct ContourMask{pub loops_ppm:Vec<Vec<[u32;2]>>}
impl ContourMask{
 pub fn prepare(&self)->Option<Vec<Vec<[f32;2]>>>{
  if self.loops_ppm.is_empty()||self.loops_ppm.len()>16||self.loops_ppm.iter().map(Vec::len).sum::<usize>()>256||self.loops_ppm.iter().flatten().flatten().any(|v|*v>1000000){return None}
  let pts:Vec<Vec<[f32;2]>>=self.loops_ppm.iter().map(|p|p.iter().map(|v|v.map(|x|x as f32/1000000.)).collect()).collect();
  if pts.iter().any(|p|!crate::tracking::polygon_valid(p)){return None}
  type P=[u32;2];
  fn cross(a:P,b:P,c:P)->i64{let d=|a:u32,b:u32|a as i64-b as i64;d(b[0],a[0])*d(c[1],a[1])-d(b[1],a[1])*d(c[0],a[0])}
  fn on(a:P,b:P,c:P)->bool{cross(a,b,c)==0&&(0..2).all(|i|c[i]>=a[i].min(b[i])&&c[i]<=a[i].max(b[i]))}
  for (i,p) in self.loops_ppm.iter().enumerate(){for q in &self.loops_ppm[i+1..]{for (&a,&b) in p.iter().zip(p.iter().cycle().skip(1)){for (&c,&d) in q.iter().zip(q.iter().cycle().skip(1)){
   let (x,y,z,w)=(cross(a,b,c),cross(a,b,d),cross(c,d,a),cross(c,d,b));
   if (x.signum()*y.signum()<0&&z.signum()*w.signum()<0)||on(a,b,c)||on(a,b,d)||on(c,d,a)||on(c,d,b){return None}
  }}}}
  Some(pts)
 }
 pub fn coverage(loops:&[Vec<[f32;2]>],p:[f32;2],size:[f32;2])->f32{
  let mut inside=false;let mut d2=f32::INFINITY;
  for contour in loops{for(a,b)in contour.iter().zip(contour.iter().cycle().skip(1)){
   if (a[1]>p[1])!=(b[1]>p[1])&&p[0]<(b[0]-a[0])*(p[1]-a[1])/(b[1]-a[1])+a[0]{inside=!inside}
   let(dx,dy)=((b[0]-a[0])*size[0],(b[1]-a[1])*size[1]);let(qx,qy)=((p[0]-a[0])*size[0],(p[1]-a[1])*size[1]);let l2=dx*dx+dy*dy;
   let t=if l2>0.{((qx*dx+qy*dy)/l2).clamp(0.,1.)}else{0.};let(ex,ey)=(qx-dx*t,qy-dy*t);d2=d2.min(ex*ex+ey*ey);
  }}
  (0.5+if inside{d2.sqrt()}else{-d2.sqrt()}).clamp(0.,1.)
 }
}
#[cfg(test)]mod contour_tests{use super::*;
 #[test]fn parity_and_crossing_rejection(){let rect=|a,b|vec![[a,a],[b,a],[b,b],[a,b]];let mut m=ContourMask{loops_ppm:vec![rect(100000,900000),rect(300000,700000),rect(450000,550000)]};let p=m.prepare().unwrap();let f=|x,y|ContourMask::coverage(&p,[x,y],[100.,100.]);assert_eq!(f(0.2,0.2),1.);assert_eq!(f(0.4,0.4),0.);assert_eq!(f(0.5,0.5),1.);assert_eq!(f(0.05,0.05),0.);m.loops_ppm.push(rect(200000,400000));assert!(m.prepare().is_none());}
}

 /// Exact per-frame source alpha; no implicit hold, interpolation or missing frame.
 #[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
 #[serde(deny_unknown_fields)]
 pub struct TemporalMask{pub frames:Vec<RasterMask>}
 impl TemporalMask{
 pub fn valid(&self)->bool{!self.frames.is_empty()&&self.frames.len()<=120&&self.frames.iter().map(|m|m.runs_hex.len()).sum::<usize>()<=48000&&self.frames.iter().all(|m|m.width==self.frames[0].width&&m.height==self.frames[0].height&&m.valid())}
 pub fn at(&self,frame:u64)->Option<&RasterMask>{self.frames.get(usize::try_from(frame).ok()?)}
 }
 pub fn from_binary_runs(w:usize,h:usize,runs:&[[usize;2]])->Option<RasterMask>{
 if w.min(h)<3||w.max(h)>192||runs.is_empty(){return None}
 let n=w*h;let mut end=0;let mut pixels=vec![0u8;n];
 for &[start,len] in runs{let stop=start.checked_add(len)?;if len==0||start<end||stop>n{return None}pixels[start..stop].fill(1);end=stop;}
 from_alpha16(w,h,&pixels.into_iter().map(|v|u16::from(v)*65535).collect::<Vec<_>>())
 }
 /// Lossless canonical u16 RLE, shared by binary and reviewed alpha masks.
 pub fn from_alpha16(w:usize,h:usize,pixels:&[u16])->Option<RasterMask>{
 if w.min(h)<3||w.max(h)>192||pixels.len()!=w.checked_mul(h)?{return None}
 let mut hex=String::new();let mut start=0;let n=pixels.len();
 while start<n{let v=pixels[start];let mut stop=start+1;while stop<n&&pixels[stop]==v{stop+=1}use std::fmt::Write;write!(&mut hex,"{:04x}{:04x}",stop-start,v).ok()?;if hex.len()>56000{return None}start=stop;}
 let m=RasterMask{width:w,height:h,runs_hex:hex};m.valid().then_some(m)
 }
 #[cfg(test)]mod alpha_roundtrip_tests{use super::*;#[test]fn exact_fractional(){let p=[0,0,0,32768,32768,65535,65535,65535,65535];let m=from_alpha16(3,3,&p).unwrap();assert_eq!(m.decode().unwrap(),p);assert!(from_alpha16(3,3,&p[..8]).is_none());}}
 #[cfg(test)]mod temporal_tests{use super::*;#[test]fn binary_runs_exact(){let a=from_binary_runs(4,4,&[[1,2],[9,3]]).unwrap();assert_eq!(a.decode().unwrap().iter().filter(|&&v|v==65535).count(),5);assert!(from_binary_runs(4,4,&[[3,3],[4,2]]).is_none());assert!(from_binary_runs(4,4,&[[15,2]]).is_none());let t=TemporalMask{frames:vec![a]};assert!(t.valid());assert!(t.at(1).is_none());}}
