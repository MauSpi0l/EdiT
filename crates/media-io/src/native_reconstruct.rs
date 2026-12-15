//! Original decoding primitives. These are not a complete AVC/HEVC decoder.
//! H.264 section 8.5 integer inverse transform; input is already inverse-scaled.
use crate::native_nal::Bits;
use douno_core::Result;
fn pass(v:[i64;4])->[i64;4]{
 let a=v[0]+v[2];let b=v[0]-v[2];
 let c=(v[1]>>1)-v[3];let d=v[1]+(v[3]>>1);
 [a+d,b+c,b-c,a-d]
}
pub fn avc_inverse4x4(coeff:[i32;16])->Result<[i32;16]>{
 let mut tmp=[0i64;16];let mut out=[0i32;16];
 for y in 0..4{let i=y*4;tmp[i..i+4].copy_from_slice(&pass(std::array::from_fn(|x|i64::from(coeff[i+x]))));}
 for x in 0..4{let v=pass(std::array::from_fn(|y|tmp[y*4+x]));for y in 0..4{out[y*4+x]=i32::try_from((v[y]+32)>>6)?;}}
 Ok(out)
}
fn peak(bits:u8)->Result<u16>{if !(8..=16).contains(&bits){return Err("Unsupported sample depth".into());}Ok(((1u32<<bits)-1) as u16)}
/// AVC 4x4 DC prediction for an available top/left boundary.
pub fn avc_intra_dc4(top:Option<[u16;4]>,left:Option<[u16;4]>,bits:u8)->Result<[u16;16]>{
 let max=peak(bits)?;
 if top.iter().chain(left.iter()).flatten().any(|v|*v>max){return Err("Invalid reference sample".into());}
 let sum=|v:[u16;4]|v.iter().map(|n|u32::from(*n)).sum::<u32>();
 let dc=match(top,left){(Some(a),Some(b))=>(sum(a)+sum(b)+4)>>3,(Some(a),None)|(None,Some(a))=>(sum(a)+2)>>2,(None,None)=>1u32<<(bits-1)};
 Ok([dc as u16;16])
}
/// Integer-pel reference prediction with edge extension. Fractional filters remain separate.
pub fn inter_integer4(reference:&[u16],width:usize,height:usize,x:i64,y:i64,bits:u8)->Result<[u16;16]>{
 let max=peak(bits)?;if width==0||height==0||width.checked_mul(height)!=Some(reference.len())||width>16384||height>16384{return Err("Invalid reference plane".into());}
 let mut out=[0;16];for j in 0..4{for i in 0..4{
  let a=x.saturating_add(i as i64).clamp(0,width as i64-1) as usize;let b=y.saturating_add(j as i64).clamp(0,height as i64-1) as usize;
  let v=reference[b*width+a];if v>max{return Err("Invalid reference sample".into());}out[j*4+i]=v;
 }}Ok(out)
}
pub fn reconstruct4(prediction:[u16;16],residual:[i32;16],bits:u8)->Result<[u16;16]>{
 let max=peak(bits)?;if prediction.iter().any(|v|*v>max){return Err("Invalid prediction".into());}
 Ok(std::array::from_fn(|i|(i64::from(prediction[i])+i64::from(residual[i])).clamp(0,i64::from(max)) as u16))
}
/// CABAC arithmetic bypass/termination primitives only; no context-coded bins yet.
pub struct Arithmetic<'a>{bits:Bits<'a>,range:u32,offset:u32,terminated:bool}
impl<'a> Arithmetic<'a>{
 /// Caller supplies byte-aligned CABAC payload after slice header.
 pub fn new(data:&'a[u8])->Result<Self>{let mut bits=Bits::new(data);let offset=bits.read(9)?;if offset>=510{return Err("Invalid CABAC initial offset".into());}Ok(Self{bits,range:510,offset,terminated:false})}
 pub fn bypass(&mut self)->Result<bool>{if self.terminated{return Err("CABAC terminated".into());}self.offset=(self.offset<<1)|self.bits.read(1)?;let bin=self.offset>=self.range;if bin{self.offset-=self.range;}Ok(bin)}
 pub fn terminate(&mut self)->Result<bool>{
  if self.terminated{return Err("CABAC terminated".into());}self.range-=2;
  if self.offset>=self.range{self.terminated=true;return Ok(true);}
  while self.range<256{self.range<<=1;self.offset=(self.offset<<1)|self.bits.read(1)?;}Ok(false)
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn transform_and_reconstruct(){let mut c=[0;16];c[0]=64;assert_eq!(avc_inverse4x4(c).unwrap(),[1;16]);assert_eq!(reconstruct4([1023;16],[1;16],10).unwrap(),[1023;16]);assert_eq!(avc_intra_dc4(None,None,10).unwrap(),[512;16]);}
 #[test]fn integer_and_bypass(){assert_eq!(inter_integer4(&[7],1,1,-3,4,8).unwrap(),[7;16]);let mut a=Arithmetic::new(&[0,0,0]).unwrap();assert!(!a.bypass().unwrap());assert!(!a.terminate().unwrap());assert!(Arithmetic::new(&[255,255]).is_err());}
}

/// Exact comparison of tightly packed, unshifted planar 4:2:0 decoded samples.
/// NV12/P010 adapters must normalize their storage layout first. A passing
/// comparison establishes equality only for the supplied trusted reference.
#[derive(Debug,PartialEq,Eq)]pub struct FrameProof{pub samples:u64,pub max_delta:u16,pub squared_error:u128}
pub fn compare_420(actual:[&[u16];3],reference:[&[u16];3],width:usize,height:usize,bits:u8)->Result<FrameProof>{
 let max=peak(bits)?;
 if width==0||height==0||width>8192||height>8192{return Err("Invalid decoded geometry".into());}
 let y=width.checked_mul(height).ok_or("Plane size overflow")?;
 let uv=width.div_ceil(2).checked_mul(height.div_ceil(2)).ok_or("Chroma size overflow")?;
 let mut proof=FrameProof{samples:0,max_delta:0,squared_error:0};
 for (p,n) in [y,uv,uv].into_iter().enumerate(){
  if actual[p].len()!=n||reference[p].len()!=n{return Err("Decoded plane length mismatch".into());}
  for (&a,&b) in actual[p].iter().zip(reference[p]){
   if a>max||b>max{return Err("Decoded sample depth mismatch".into());}
   let d=a.abs_diff(b);proof.max_delta=proof.max_delta.max(d);
   proof.squared_error+=u128::from(d)*u128::from(d);proof.samples+=1;
  }
 }
 Ok(proof)
}
#[test]fn decoded_plane_contract(){
 let y=[64,64,64,64];let u=[512];let v=[512];
 let p=compare_420([&y,&u,&v],[&y,&u,&v],2,2,10).unwrap();
 assert_eq!(p,FrameProof{samples:6,max_delta:0,squared_error:0});
 assert!(compare_420([&y,&u,&v],[&y,&u,&v],2,2,8).is_err());
}
