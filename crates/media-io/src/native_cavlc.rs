//! Original AVC CAVLC residual-block parser. Codewords from ITU-T H.264
//! tables 9-5, 9-7 through 9-10. Leading sentinel preserves codeword length.
//! Caller supplies neighbor availability and the block category; scan order output.
use crate::{native_nal::Bits,native_reconstruct::cavlc_levels};
use douno_core::Result;
const TOKENS:&[&[u32]]=&[&[3,69,5,263,68,9,519,262,133,35,1031,518,261,67,2055,1030,517,132,8207,2054,1029,260,8203,8206,2053,516,8200,8202,8205,1028,16399,16398,8201,2052,16395,16394,16397,8204,32783,32782,16393,16396,32779,32778,32781,16392,65551,32769,32777,32780,65547,65550,65549,32776,65543,65546,65545,65548,65540,65542,65541,65544],
&[7,75,6,71,39,11,135,74,73,21,263,70,69,20,260,134,133,38,519,262,261,72,2063,518,517,68,2059,2062,2061,132,4111,2058,2057,516,4107,4110,4109,2060,4104,4106,4105,2056,8207,8206,8205,4108,8203,8202,8201,8204,8199,16395,8198,8200,16393,16392,16394,8193,16391,16390,16389,16388],
&[31,79,30,75,47,29,72,44,46,28,143,42,43,27,139,40,41,26,137,78,77,25,136,74,73,24,271,142,141,45,267,270,138,76,527,266,269,140,523,526,265,268,520,522,525,264,1037,519,521,524,1033,1036,1035,1034,1029,1032,1031,1030,1025,1028,1027,1026],
&[5,71,3,68,70,9,67,131,130,69,66,259,258,128],
&[3,143,5,142,141,9,519,140,139,33,518,517,138,65,1031,1030,516,137,2055,2054,1029,136,4103,4102,2053,1028,8199,4101,4100,2052]];
const ZEROS:&[&[u32]]=&[&[3,11,10,19,18,35,34,67,66,131,130,259,258,515,514,513],
&[15,14,13,12,11,21,20,19,18,35,34,67,66,65,64],
&[21,15,14,13,20,19,12,11,18,35,34,65,33,64],
&[35,15,21,20,14,13,12,19,11,18,34,33,32],
&[21,20,19,15,14,13,12,11,18,33,17,32],
&[65,33,15,14,13,12,11,10,17,9,64],
&[65,33,13,12,11,7,10,17,9,64],
&[65,17,33,11,7,6,10,9,64],
&[65,64,17,7,6,9,5,33],
&[33,32,9,7,6,5,17],
&[16,17,9,10,3,11],
&[16,17,5,3,9],
&[8,9,3,5],
&[4,5,3],
&[2,3]];
const ZEROS4:&[&[u32]]=&[&[3,5,9,8],
&[3,5,4],
&[3,2]];
const ZEROS8:&[&[u32]]=&[&[3,10,11,18,19,17,33,32],
&[8,5,9,12,13,14,15],
&[8,9,5,6,14,15],
&[14,4,5,6,15],
&[4,5,6,7],
&[4,5,3],
&[2,3]];
const RUNS:&[&[u32]]=&[&[3,2],
&[3,5,4],
&[7,6,5,4],
&[7,6,5,9,8],
&[7,6,11,10,9,8],
&[7,8,9,11,10,13,12],
&[15,14,13,12,11,10,9,17,33,65,129,257,513,1025,2049]];

fn vlc(b:&mut Bits<'_>,table:&[u32])->Result<usize>{
 let mut code=1u32;
 for _ in 0..16{
  code=(code<<1)|b.read(1)?;
  if let Some(i)=table.iter().position(|&v|v==code){return Ok(i);}
  let width=32-code.leading_zeros();
  if !table.iter().any(|&v|{let n=32-v.leading_zeros();n>width&&(v>>(n-width))==code}){return Err("Invalid CAVLC prefix".into());}
 }
 Err("Invalid CAVLC VLC".into())
}
pub fn neighbor_context(a:Option<u8>,b:Option<u8>)->Result<i8>{
 if a.into_iter().chain(b).any(|n|n>16){return Err("Invalid neighbor coefficient count".into());}
 Ok(match(a,b){(Some(x),Some(y))=>(x + y).div_ceil(2),(Some(x),None)|(None,Some(x))=>x,_=>0}as i8)
}
pub fn coeff_token(b:&mut Bits<'_>,nc:i8)->Result<(u8,u8)>{
 if (8..=16).contains(&nc){
  let v=b.read(6)? as u8;if v==3{return Ok((0,0));}
  let(t,o)=(v/4+1,v%4);if o>t{return Err("Reserved coeff_token".into());}return Ok((t,o));
 }
 let table=match nc{0..=1=>0,2..=3=>1,4..=7=>2,-1=>3,-2=>4,_=>return Err("Invalid CAVLC context".into())};
 let mut i=vlc(b,TOKENS[table])?;
 for t in 0u8..=16{let n=usize::from(t.min(3))+1;if i<n{return Ok((t,i as u8));}i-=n;}
 Err("Invalid coeff_token".into())
}
pub fn total_zeros(b:&mut Bits<'_>,total:u8,max:u8)->Result<u8>{
 if !matches!(max,4|8|15|16)||total==0||total>max{return Err("Invalid coefficient capacity".into());}
 if total==max{return Ok(0);}
 let tables=match max{4=>ZEROS4,8=>ZEROS8,_=>ZEROS};
 let n=vlc(b,tables[total as usize-1])? as u8;if n>max-total{return Err("Too many zeros".into());}Ok(n)
}
pub fn run_before(b:&mut Bits<'_>,left:u8)->Result<u8>{
 if left==0{return Ok(0);}if left>15{return Err("Invalid zeros remaining".into());}
 let n=vlc(b,RUNS[left.min(7)as usize-1])? as u8;if n>left{return Err("Run exceeds zero count".into());}Ok(n)
}
pub fn residual(b:&mut Bits<'_>,nc:i8,max:u8)->Result<([i32;16],u8)>{
 if !matches!((nc,max),(-1,4)|(-2,8)|(0..=16,15|16)){return Err("Invalid residual category".into());}
 let (total,trailing)=coeff_token(b,nc)?;
 if total>max{return Err("Coefficient count exceeds capacity".into());}
 let mut out=[0;16];if total==0{return Ok((out,0));}
 let levels=cavlc_levels(b,total,trailing)?;
 let mut left=total_zeros(b,total,max)?;let mut runs=[0;16];
 for i in 0..usize::from(total-1){let n=run_before(b,left)?;runs[i]=n;left-=n;}
 runs[total as usize-1]=left;
 let mut p=0usize;
 for i in (0..total as usize).rev(){p+=runs[i]as usize;if p>=max as usize{return Err("Residual position overflow".into());}out[p]=levels[i];p+=1;}
 Ok((out,total))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn every_vlc_word(){for t in TOKENS.iter().chain(ZEROS).chain(ZEROS4).chain(ZEROS8).chain(RUNS){for(i,&v)in t.iter().enumerate(){let n=31-v.leading_zeros();let x=((v-(1<<n))<<(32-n)).to_be_bytes();assert_eq!(vlc(&mut Bits::new(&x),t).unwrap(),i);}}}
 #[test]fn residual_vectors(){
 // nc=0: coeff_token 01 (one trailing one), sign 0, total_zeros 010 (two).
 let (out,n)=residual(&mut Bits::new(&[0b01001000]),0,16).unwrap();assert_eq!(n,1);assert_eq!(out[2],1);
 assert_eq!(residual(&mut Bits::new(&[128]),0,16).unwrap().1,0);
 assert!(residual(&mut Bits::new(&[]),0,16).is_err());
 assert_eq!(coeff_token(&mut Bits::new(&[0b00001100]),8).unwrap(),(0,0));
 }
}

/// Neighbor counts for a raster block grid. Slice boundaries are represented
/// by unavailable entries, including when another slice has decoded that block.
pub struct NeighborGrid{width:usize,height:usize,counts:Vec<Option<u8>>}
impl NeighborGrid{
 pub fn new(width:usize,height:usize)->Result<Self>{
  let n=width.checked_mul(height).ok_or("CAVLC grid overflow")?;
  if n==0||n>1_048_576{return Err("CAVLC grid budget".into());}
  Ok(Self{width,height,counts:vec![None;n]})
 }
 pub fn context(&self,x:usize,y:usize)->Result<i8>{
  if x>=self.width||y>=self.height{return Err("Block outside CAVLC grid".into());}
  let i=y*self.width+x;
  neighbor_context(if x>0{self.counts[i-1]}else{None},if y>0{self.counts[i-self.width]}else{None})
 }
 pub fn decode(&mut self,b:&mut Bits<'_>,x:usize,y:usize,max:u8)->Result<[i32;16]>{
  let nc=self.context(x,y)?;let i=y*self.width+x;
  if self.counts[i].is_some(){return Err("Duplicate residual block".into());}
  let (out,n)=residual(b,nc,max)?;self.counts[i]=Some(n);Ok(out)
 }
 pub fn mark_zero(&mut self,x:usize,y:usize)->Result<()>{
  self.context(x,y)?;let i=y*self.width+x;
  if self.counts[i].is_some(){return Err("Duplicate residual block".into());}self.counts[i]=Some(0);Ok(())
 }
 pub fn reset_slice(&mut self){self.counts.fill(None);}
}
#[test]fn native_cavlc_grid_and_multiblock(){
 let mut g=NeighborGrid::new(2,2).unwrap();
 let mut b=Bits::new(&[0b01001010]); // first block: +1 at scan position 2, next empty.
 assert_eq!(g.decode(&mut b,0,0,16).unwrap()[2],1);
 assert_eq!(g.context(1,0).unwrap(),1);
 assert_eq!(g.decode(&mut b,1,0,16).unwrap(),[0;16]);
 assert_eq!(g.context(1,1).unwrap(),0);
 assert!(g.mark_zero(1,0).is_err());g.reset_slice();assert_eq!(g.context(1,0).unwrap(),0);
}
