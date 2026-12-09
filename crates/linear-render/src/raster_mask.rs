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
