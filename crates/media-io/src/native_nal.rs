//! Original bounded AVC/HEVC NAL framing and RBSP reader.
//! Syntax foundations only: no entropy decoder or picture reconstruction.
use douno_core::Result;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Codec{Avc,Hevc}
#[derive(Debug,PartialEq,Eq)]pub struct Nal<'a>{pub kind:u8,pub temporal_id:Option<u8>,pub bytes:&'a[u8]}
pub fn nal(codec:Codec,x:&[u8])->Result<Nal<'_>>{
 let h=*x.first().ok_or("Empty NAL")?;
 if h&128!=0{return Err("Forbidden NAL bit".into());}
 let(kind,temporal_id)=match codec{Codec::Avc=>{let k=h&31;if k==0||k>=24{return Err("Unsupported AVC NAL type".into());}(k,None)},Codec::Hevc=>{let b=*x.get(1).ok_or("Short HEVC header")?;if b&7==0{return Err("Invalid temporal id".into());}((h>>1)&63,Some((b&7)-1))}};
 Ok(Nal{kind,temporal_id,bytes:x})
}
pub fn length_prefixed(codec:Codec,mut x:&[u8],width:usize)->Result<Vec<Nal<'_>>>{
 if !(1..=4).contains(&width)||x.len()>64*1024*1024{return Err("NAL input budget".into());}
 let mut v=Vec::new();
 while !x.is_empty(){
  if v.len()>=65536||x.len()<width{return Err("NAL count or framing".into());}
  let n=x[..width].iter().fold(0usize,|a,&b|(a<<8)|usize::from(b));x=&x[width..];
  if n==0||n>x.len(){return Err("NAL extent".into());}v.push(nal(codec,&x[..n])?);x=&x[n..];
 }Ok(v)
}
pub fn rbsp(escaped:&[u8])->Result<Vec<u8>>{
 if escaped.len()>16*1024*1024{return Err("RBSP budget".into());}
 let mut out=Vec::with_capacity(escaped.len());let mut zeros=0;
 for(i,&b)in escaped.iter().enumerate(){
  if zeros>=2&&b==3{if escaped.get(i+1).is_none_or(|v|*v>3){return Err("Invalid emulation prevention".into());}zeros=0;continue;}
  if zeros>=2&&b<3{return Err("Unescaped start-code pattern".into());}
  out.push(b);zeros=if b==0{zeros+1}else{0};
 }Ok(out)
}
pub struct Bits<'a>{data:&'a[u8],pos:usize}
impl<'a> Bits<'a>{
 pub fn new(data:&'a[u8])->Self{Self{data,pos:0}}
 pub fn read(&mut self,n:u8)->Result<u32>{
  if n>32||self.pos.checked_add(n as usize).is_none_or(|end|end>self.data.len().saturating_mul(8)){return Err("Bitstream exhausted".into());}
  let mut v=0;for _ in 0..n{v=(v<<1)|u32::from((self.data[self.pos/8]>>(7-self.pos%8))&1);self.pos+=1;}Ok(v)
 }
 pub fn ue(&mut self)->Result<u32>{let mut z=0;while self.read(1)?==0{z+=1;if z>31{return Err("Exp-Golomb overflow".into());}}Ok(((1u32<<z)-1)+self.read(z)?)}
 pub fn se(&mut self)->Result<i32>{let n=self.ue()?;let m=i32::try_from((u64::from(n)+1)/2)?;Ok(if n%2==0{-m}else{m})}
}
/// Initial AVC SPS syntax fields only. Do not infer unsupported profiles or dimensions.
pub fn avc_sps_identity(x:&[u8])->Result<(u8,u8,u32)>{
 if nal(Codec::Avc,x)?.kind!=7{return Err("Expected AVC SPS".into());}
 let data=rbsp(&x[1..])?;let mut b=Bits::new(&data);
 let profile=b.read(8)? as u8;let _constraints=b.read(8)?;let level=b.read(8)? as u8;let id=b.ue()?;
 if id>31{return Err("Invalid SPS ID".into());}Ok((profile,level,id))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn framing_and_rbsp(){assert_eq!(length_prefixed(Codec::Avc,&[0,2,0x67,0x80],2).unwrap()[0].kind,7);assert!(length_prefixed(Codec::Avc,&[0,5,0x67],2).is_err());assert_eq!(rbsp(&[0,0,3,1]).unwrap(),vec![0,0,1]);assert!(rbsp(&[0,0,3,4]).is_err());}
 #[test]fn bits_and_sps(){let mut b=Bits::new(&[0b1010_0110]);assert_eq!(b.ue().unwrap(),0);assert_eq!(b.ue().unwrap(),1);assert_eq!(b.ue().unwrap(),2);assert_eq!(avc_sps_identity(&[0x67,100,0,40,128]).unwrap(),(100,40,0));}
}
