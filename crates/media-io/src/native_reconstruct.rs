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
pub struct Arithmetic<'a>{bits:Bits<'a>,range:u32,offset:u32,terminated:bool,failed:bool}
impl<'a> Arithmetic<'a>{
 /// Caller supplies byte-aligned CABAC payload after slice header.
 pub fn new(data:&'a[u8])->Result<Self>{let mut bits=Bits::new(data);let offset=bits.read(9)?;if offset>=510{return Err("Invalid CABAC initial offset".into());}Ok(Self{bits,range:510,offset,terminated:false,failed:false})}
 pub fn bypass(&mut self)->Result<bool>{if self.terminated||self.failed{return Err("CABAC unavailable".into());}self.offset=(self.offset<<1)|self.next_bit()?;let bin=self.offset>=self.range;if bin{self.offset-=self.range;}Ok(bin)}
 pub fn terminate(&mut self)->Result<bool>{
  if self.terminated||self.failed{return Err("CABAC unavailable".into());}self.range-=2;
  if self.offset>=self.range{self.terminated=true;return Ok(true);}
  while self.range<256{self.range<<=1;self.offset=(self.offset<<1)|self.next_bit()?;}Ok(false)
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

/// AVC luma half-pel, six-tap separable interpolation. Coordinates in half pixels.
/// Diagonal filtering retains intermediate precision until the final shift.
pub fn avc_halfpel(plane:&[u16],w:usize,h:usize,x2:i64,y2:i64,bits:u8)->Result<u16>{
 let max=peak(bits)?;
 if w==0||h==0||w>16384||h>16384||w.checked_mul(h)!=Some(plane.len()){return Err("Invalid plane".into());}
 let x=x2.div_euclid(2);let y=y2.div_euclid(2);
 let read=|a:i64,b:i64|->Result<i64>{
  let v=plane[b.clamp(0,h as i64-1)as usize*w+a.clamp(0,w as i64-1)as usize];
  if v>max{return Err("Sample exceeds depth".into());}Ok(i64::from(v))
 };
 let weights=[1i64,-5,20,20,-5,1];
 let horizontal=|row:i64|->Result<i64>{let mut s=0;for(i,k)in weights.iter().enumerate(){s+=k*read(x.saturating_add(i as i64-2),row)?;}Ok(s)};
 let value=match(x2.rem_euclid(2),y2.rem_euclid(2)){
  (0,0)=>read(x,y)?,
  (1,0)=>(horizontal(y)?+16)>>5,
  (0,1)=>{let mut s=0;for(i,k)in weights.iter().enumerate(){s+=k*read(x,y.saturating_add(i as i64-2))?;}(s+16)>>5},
  _=>{let mut s=0;for(i,k)in weights.iter().enumerate(){s+=k*horizontal(y.saturating_add(i as i64-2))?;}(s+512)>>10}
 };
 Ok(value.clamp(0,i64::from(max))as u16)
}
/// HEVC band offset primitive. Offsets are already decoded and scaled.
/// Source and destination are distinct to prevent feedback.
pub fn sao_band(src:&[u16],dst:&mut[u16],bits:u8,start_band:u8,offsets:[i16;4])->Result<()>{
 let max=peak(bits)?;
 if src.len()!=dst.len()||start_band>=32||src.iter().any(|&x|x>max){return Err("Invalid SAO band input".into());}
 for(&x,y)in src.iter().zip(dst){
  let band=(x>>(bits-5))as u8;let index=(band+32-start_band)%32;
  *y=if index<4{(i32::from(x)+i32::from(offsets[index as usize])).clamp(0,i32::from(max))as u16}else{x};
 }Ok(())
}
/// HEVC edge offset for an admitted region. Caller supplies boundary availability
/// via a mask; unavailable neighbors leave the sample unchanged. No cross-tile reads.
pub fn sao_edge(src:&[u16],dst:&mut[u16],w:usize,h:usize,bits:u8,direction:u8,offsets:[i16;5],available:&[bool])->Result<()>{
 let max=peak(bits)?;
 if w==0||h==0||w.checked_mul(h)!=Some(src.len())||src.len()!=dst.len()||src.len()!=available.len()||offsets[2]!=0||src.iter().any(|&x|x>max){return Err("Invalid SAO edge input".into());}
 let(dx,dy)=match direction{0=>(1,0),1=>(0,1),2=>(1,1),3=>(1,-1),_=>return Err("Invalid SAO direction".into())};
 dst.copy_from_slice(src);
 for y in 0..h{for x in 0..w{
  let i=y*w+x;if !available[i]{continue;}
  let(a,b,c,d)=(x as i64-dx,y as i64-dy,x as i64+dx,y as i64+dy);
  if a<0||b<0||c<0||d<0||a>=w as i64||c>=w as i64||b>=h as i64||d>=h as i64{continue;}
  let p=src[b as usize*w+a as usize];let q=src[d as usize*w+c as usize];let v=i32::from(src[i]);
  let cat=(v-i32::from(p)).signum()+(v-i32::from(q)).signum()+2;
  dst[i]=(v+i32::from(offsets[cat as usize])).clamp(0,i32::from(max))as u16;
 }}Ok(())
}
/// AVC normal luma deblocking edge (bS 1..3). Caller provides already scaled
/// alpha/beta/tc0; boundary strength derivation and strong filtering are separate.
pub fn avc_deblock_normal(edge:[u16;6],bits:u8,alpha:u16,beta:u16,tc0:u16)->Result<[u16;6]>{
 let max=peak(bits)?;if edge.iter().any(|&v|v>max){return Err("Invalid edge sample".into());}
 let [p2,p1,p0,q0,q1,q2]=edge.map(i32::from);
 if (p0-q0).abs()>=i32::from(alpha)||(p1-p0).abs()>=i32::from(beta)||(q1-q0).abs()>=i32::from(beta){return Ok(edge);}
 let ap=(p2-p0).abs()<i32::from(beta);let aq=(q2-q0).abs()<i32::from(beta);
 let t=i32::from(tc0);let tc=t+i32::from(ap)+i32::from(aq);
 let delta=(((q0-p0)*4+(p1-q1)+4)>>3).clamp(-tc,tc);
 let clip=|v:i32|v.clamp(0,i32::from(max))as u16;
 let avg=(p0+q0+1)>>1;
 Ok([edge[0],clip(p1+if ap{((p2+avg-2*p1)>>1).clamp(-t,t)}else{0}),clip(p0+delta),clip(q0-delta),clip(q1+if aq{((q2+avg-2*q1)>>1).clamp(-t,t)}else{0}),edge[5]])
}
#[test]fn native_filters_and_subpel(){
 let p=[511u16;16];for y in -2..8{for x in -2..8{assert_eq!(avc_halfpel(&p,4,4,x,y,10).unwrap(),511);}}
 let mut d=[0;4];sao_band(&[0,32,128,1023],&mut d,10,0,[1,2,3,4]).unwrap();assert_eq!(d,[1,34,128,1023]);
 let edge=[100,100,100,104,104,104];let z=avc_deblock_normal(edge,8,20,10,2).unwrap();assert!(z[2]>100&&z[3]<104);
 assert_eq!(avc_deblock_normal(edge,8,1,10,2).unwrap(),edge);
}

/// Probability state for the regular CABAC bin engine. Normative initialization
/// parameters are supplied by the syntax layer (not guessed from a profile).
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct Context{state:u8,mps:bool}
impl Context{
 pub fn avc_init(m:i8,n:i8,qp:u8)->Result<Self>{
  if qp>51{return Err("Invalid CABAC QP".into());}
  let pre=(((i32::from(m)*i32::from(qp)) >> 4)+i32::from(n)).clamp(1,126);
  Ok(if pre<=63{Self{state:(63-pre)as u8,mps:false}}else{Self{state:(pre-64)as u8,mps:true}})
 }
 pub fn state(&self)->(u8,bool){(self.state,self.mps)}
}
// Normative H.264 Table 9-44 probability quantization and 9-45 LPS transitions.
// Same arithmetic model used in HEVC; context selection/init is codec-specific.
const LPS:[[u8;4];64]=[
[128,176,208,240],[128,167,197,227],[128,158,187,216],[123,150,178,205],
[116,142,169,195],[111,135,160,185],[105,128,152,175],[100,122,144,166],
[95,116,137,158],[90,110,130,150],[85,104,123,142],[81,99,117,135],
[77,94,111,128],[73,89,105,122],[69,85,100,116],[66,80,95,110],
[62,76,90,104],[59,72,86,99],[56,69,81,94],[53,65,77,89],
[51,62,73,85],[48,59,69,80],[46,56,66,76],[43,53,63,72],
[41,50,59,69],[39,48,56,65],[37,45,54,62],[35,43,51,59],
[33,41,48,56],[32,39,46,53],[30,37,43,50],[29,35,41,48],
[27,33,39,45],[26,31,37,43],[24,30,35,41],[23,28,33,39],
[22,27,32,37],[21,26,30,35],[20,24,29,33],[19,23,27,31],
[18,22,26,30],[17,21,25,28],[16,20,23,27],[15,19,22,25],
[14,18,21,24],[14,17,20,23],[13,16,19,22],[12,15,18,21],
[12,14,17,20],[11,14,16,19],[11,13,15,18],[10,12,15,17],
[10,12,14,16],[9,11,13,15],[9,11,12,14],[8,10,12,14],
[8,9,11,13],[7,9,11,12],[7,9,10,12],[7,8,10,11],
[6,8,9,11],[6,7,9,10],[6,7,8,9],[2,2,2,2]];
const NEXT_LPS:[u8;64]=[0,0,1,2,2,4,4,5,6,7,8,9,9,11,11,12,13,13,15,15,16,16,18,18,19,19,21,21,22,22,23,24,24,25,26,26,27,27,28,29,29,30,30,30,31,32,32,33,33,33,34,34,35,35,35,36,36,36,37,37,37,38,38,63];
impl Arithmetic<'_>{
 pub fn regular(&mut self,ctx:&mut Context)->Result<bool>{
  if self.terminated||self.failed||!(256..=510).contains(&self.range)||self.offset>=self.range{return Err("Invalid CABAC arithmetic state".into());}
  let lps=u32::from(LPS[ctx.state as usize][((self.range>>6)&3)as usize]);
  self.range-=lps;
  let bin=if self.offset>=self.range{
   self.offset-=self.range;self.range=lps;
   let bin=!ctx.mps;if ctx.state==0{ctx.mps = !ctx.mps;}ctx.state=NEXT_LPS[ctx.state as usize];bin
  }else{ctx.state=if ctx.state==63{63}else{(ctx.state+1).min(62)};ctx.mps};
  while self.range<256{self.range<<=1;self.offset=(self.offset<<1)|self.next_bit()?;}
  Ok(bin)
 }
}
#[test]fn context_regular_bin(){
 let mut a=Arithmetic::new(&[0;4]).unwrap();let mut c=Context::avc_init(0,63,26).unwrap();
 assert_eq!(c.state(),(0,false));assert!(!a.regular(&mut c).unwrap());assert_eq!(c.state(),(1,false));
 let mut a=Arithmetic::new(&[0xf0,0,0]).unwrap();let mut c=Context::avc_init(0,63,26).unwrap();
 assert!(a.regular(&mut c).unwrap());assert_eq!(c.state(),(0,true));
}

/// HEVC Main/Main10 inverse 4x4 DCT-II, after inverse quantization.
/// This is not the intra-luma DST or transform-skip route.
pub fn hevc_inverse4x4(coeff:[i32;16],bits:u8)->Result<[i32;16]>{
 if !(8..=10).contains(&bits)||coeff.iter().any(|&v|!(-32768..=32767).contains(&v)){return Err("Unsupported HEVC transform domain".into());}
 let m:[[i64;4];4]=[[64,64,64,64],[83,36,-36,-83],[64,-64,-64,64],[36,-83,83,-36]];
 let mut tmp=[0i64;16];let mut out=[0i32;16];
 for x in 0..4{for y in 0..4{
  let sum=(0..4).map(|k|m[k][y]*i64::from(coeff[k*4+x])).sum::<i64>();
  tmp[y*4+x]=((sum+64)>>7).clamp(-32768,32767);
 }}
 let shift=20-bits;
 for y in 0..4{for x in 0..4{
  let sum=(0..4).map(|k|m[k][x]*tmp[y*4+k]).sum::<i64>();
  out[y*4+x]=((sum+(1i64<<(shift-1)))>>shift).clamp(-32768,32767)as i32;
 }}Ok(out)
}
/// Bounded decoded-picture reference storage. The slice parser must resolve
/// reference marking, POC wrap, RPS/MMCO and output order before using this API.
pub struct References<T>{entries:Vec<(i64,usize,T)>,bytes:usize,limit:usize,max_frames:usize}
impl<T> References<T>{
 pub fn new(max_frames:usize,limit:usize)->Result<Self>{
  if !(1..=16).contains(&max_frames)||limit==0||limit>512*1024*1024{return Err("Invalid reference budget".into());}
  Ok(Self{entries:Vec::new(),bytes:0,limit,max_frames})
 }
 pub fn insert(&mut self,poc:i64,bytes:usize,frame:T)->Result<()>{
  if bytes==0||self.entries.len()>=self.max_frames||self.entries.iter().any(|e|e.0==poc)||self.bytes.checked_add(bytes).is_none_or(|n|n>self.limit){return Err("Reference identity or budget".into());}
  self.entries.push((poc,bytes,frame));self.bytes+=bytes;Ok(())
 }
 pub fn get(&self,poc:i64)->Option<&T>{self.entries.iter().find(|e|e.0==poc).map(|e|&e.2)}
 pub fn retain(&mut self,pocs:&[i64]){self.entries.retain(|e|pocs.contains(&e.0));self.bytes=self.entries.iter().map(|e|e.1).sum();}
 pub fn bytes(&self)->usize{self.bytes}
}
#[test]fn hevc_transform_and_reference_budget(){
 let mut c=[0;16];c[0]=128;assert_eq!(hevc_inverse4x4(c,8).unwrap(),[1;16]);assert_eq!(hevc_inverse4x4(c,10).unwrap(),[4;16]);
 let mut r=References::new(2,8).unwrap();r.insert(0,4,7).unwrap();r.insert(2,4,9).unwrap();assert!(r.insert(3,1,1).is_err());r.retain(&[2]);assert_eq!(r.bytes(),4);assert_eq!(r.get(2),Some(&9));
}

/// CAVLC trailing-one signs and adaptive level suffix decoding, in reverse
/// scan order. Caller supplies TotalCoeff/TrailingOnes from coeff_token.
/// coeff_token, total_zeros and run_before VLC tables remain separate.
pub fn cavlc_levels(bits:&mut Bits<'_>,total:u8,trailing:u8)->Result<Vec<i32>>{
 if total>16||trailing>3||trailing>total{return Err("Invalid CAVLC coefficient counts".into());}
 let mut levels=Vec::with_capacity(total as usize);
 for _ in 0..trailing{levels.push(if bits.read(1)?==0{1}else{-1});}
 let mut suffix=if total>10&&trailing<3{1u8}else{0};
 for i in trailing..total{
  let mut prefix=0u8;
  while bits.read(1)?==0{prefix+=1;if prefix>28{return Err("CAVLC level prefix budget".into());}}
  let size=if prefix==14&&suffix==0{4}else if prefix>=15{prefix-3}else{suffix};
  let mut code=(i64::from(prefix.min(15))<<suffix)+i64::from(bits.read(size)?);
  if prefix>=15&&suffix==0{code+=15;}
  if prefix>=16{code+=(1i64<<(prefix-3))-4096;}
  if i==trailing&&trailing<3{code+=2;}
  let level=if code%2==0{(code+2)/2}else{-(code+1)/2};
  levels.push(i32::try_from(level)?);
  if suffix==0{suffix=1;}
  if suffix<6&&level.abs()>(3i64<<(suffix-1)){suffix+=1;}
 }
 Ok(levels)
}
#[test]fn cavlc_level_vectors(){
 assert_eq!(cavlc_levels(&mut Bits::new(&[0b0100_0000]),2,2).unwrap(),vec![1,-1]);
 assert_eq!(cavlc_levels(&mut Bits::new(&[0x80]),1,0).unwrap(),vec![2]);
 assert_eq!(cavlc_levels(&mut Bits::new(&[0x40]),1,0).unwrap(),vec![-2]);
 assert!(cavlc_levels(&mut Bits::new(&[]),17,0).is_err());
}

/// Integer HEVC DCT-II matrix represented by a quarter-wave table. Reuses
/// coefficients across all normative transform sizes; no floating-point cosine.
fn hevc_matrix(n:usize,k:usize,x:usize)->i64{
 if k==0{return 64;}
 const Q:[i64;33]=[90,90,90,90,89,88,87,85,83,82,80,78,75,73,70,67,64,61,57,54,50,46,43,38,36,31,25,22,18,13,9,4,0];
 let mut a=((2*x+1)*k*(32/n))%128;
 if a>64{a=128-a;}
 if a>32{-Q[64-a]}else{Q[a]}
}
/// HEVC Main/Main10 inverse DCT-II, pre-scaled coefficients, 4/8/16/32.
/// Separable reference implementation with reusable caller-provided workspace.
pub fn hevc_inverse_dct(coeff:&[i32],out:&mut[i32],scratch:&mut[i32],n:usize,bits:u8)->Result<()>{
 if !matches!(n,4|8|16|32)||!matches!(bits,8|10)||coeff.len()!=n*n||out.len()!=n*n||scratch.len()<n*n||coeff.iter().any(|v|!(-32768..=32767).contains(v)){return Err("Unsupported HEVC transform domain".into());}
 for x in 0..n{for y in 0..n{
  let s=(0..n).map(|k|hevc_matrix(n,k,y)*i64::from(coeff[k*n+x])).sum::<i64>();
  scratch[y*n+x]=((s+64)>>7).clamp(-32768,32767)as i32;
 }}
 let shift=20-bits;
 for y in 0..n{for x in 0..n{
  let s=(0..n).map(|k|hevc_matrix(n,k,x)*i64::from(scratch[y*n+k])).sum::<i64>();
  out[y*n+x]=((s+(1i64<<(shift-1)))>>shift).clamp(-32768,32767)as i32;
 }}Ok(())
}
#[test]fn hevc_all_transform_sizes(){
 for n in [4,8,16,32]{
  let mut c=vec![0;n*n];c[0]=128;
  let mut o=vec![0;n*n];let mut s=o.clone();
  hevc_inverse_dct(&c,&mut o,&mut s,n,10).unwrap();assert!(o.iter().all(|v|*v==4));
 }
 let c=std::array::from_fn(|i|(i as i32-8)*31);let mut o=[0;16];let mut s=[0;16];
 hevc_inverse_dct(&c,&mut o,&mut s,4,8).unwrap();assert_eq!(o,hevc_inverse4x4(c,8).unwrap());
 assert_eq!((0..8).map(|x|hevc_matrix(8,1,x)).collect::<Vec<_>>(),vec![89,75,50,18,-18,-50,-75,-89]);
}

/// HEVC initialization uses the normative packed initValue and clipped SliceQpY.
/// Caller supplies the syntax-specific initValue; no generic context defaults.
impl Context{
 pub fn hevc_init(init_value:u8,slice_qp:i32)->Result<Self>{
  let m=5*i32::from(init_value>>4)-45;
  let n=8*i32::from(init_value&15)-16;
  Self::avc_init(m as i8,n as i8,slice_qp.clamp(0,51)as u8)
 }
}
impl Arithmetic<'_>{
 /// Decode fixed-length bypass binarization with a bounded width.
 pub fn bypass_bits(&mut self,n:u8)->Result<u32>{
  if n>32||self.terminated||self.failed{return Err("Invalid bypass request".into());}
  let mut value=0u32;for _ in 0..n{value=(value<<1)|u32::from(self.bypass()?);}Ok(value)
 }
 /// Context-selected truncated unary. Caller supplies the normative sequence
 /// of context indices. The final provided context is reused for further bins.
 pub fn truncated_unary(&mut self,contexts:&mut[Context],indices:&[usize],max:u32)->Result<u32>{
  if indices.is_empty()||indices.iter().any(|&i|i>=contexts.len())||max>4096||self.terminated||self.failed{return Err("Invalid CABAC unary request".into());}
  for n in 0..max{
   let i=indices[(n as usize).min(indices.len()-1)];
   if !self.regular(&mut contexts[i])?{return Ok(n);}
  }Ok(max)
 }
}
#[test]fn cabac_init_and_binarizations(){
 assert_eq!(Context::hevc_init(154,26).unwrap().state(),(0,true));
 let mut a=Arithmetic::new(&[0;8]).unwrap();
 assert_eq!(a.bypass_bits(8).unwrap(),0);
 let mut c=[Context::avc_init(0,63,26).unwrap()];
 assert_eq!(a.truncated_unary(&mut c,&[0],5).unwrap(),0);
 assert!(a.truncated_unary(&mut c,&[1],5).is_err());
}

impl Arithmetic<'_>{
 fn next_bit(&mut self)->Result<u32>{
  match self.bits.read(1){Ok(v)=>Ok(v),Err(e)=>{self.failed=true;Err(e)}}
 }
 pub fn is_terminated(&self)->bool{self.terminated}
 pub fn is_failed(&self)->bool{self.failed}
}
#[test]fn cabac_truncation_is_terminal(){
 let mut a=Arithmetic::new(&[0,0]).unwrap();
 assert_eq!(a.bypass_bits(7).unwrap(),0);
 assert!(a.bypass().is_err());assert!(a.is_failed());
 let mut c=Context::avc_init(0,63,26).unwrap();
 assert!(a.regular(&mut c).is_err());assert!(a.terminate().is_err());
 let mut z=Arithmetic::new(&[0xfe,0x80]).unwrap(); // 509
 assert!(z.terminate().unwrap());assert!(z.is_terminated());assert!(z.bypass().is_err());
}

/// AVC quarter-luma prediction, using the normative six-tap half-pel
/// kernel and rounded averages. Coordinates are in quarter samples.
pub fn avc_qpel(p:&[u16],w:usize,h:usize,x4:i64,y4:i64,bits:u8)->Result<u16>{
 let x=x4.div_euclid(2);let y=y4.div_euclid(2);
 let get=|a,b|avc_halfpel(p,w,h,a,b,bits);
 let avg=|a:u16,b:u16|((u32::from(a)+u32::from(b)+1)>>1)as u16;
 match(x4.rem_euclid(2),y4.rem_euclid(2)){
  (0,0)=>get(x,y),
  (1,0)=>Ok(avg(get(x,y)?,get(x+1,y)?)),
  (0,1)=>Ok(avg(get(x,y)?,get(x,y+1)?)),
  _=>{
   let hx=x4.div_euclid(4)*2+1;let hy=y4.div_euclid(4)*2+1;
   let ix=x4.div_euclid(4)*2+if x4.rem_euclid(4)==3{2}else{0};
   let iy=y4.div_euclid(4)*2+if y4.rem_euclid(4)==3{2}else{0};
   Ok(avg(get(hx,iy)?,get(ix,hy)?))
  }
 }
}
/// AVC 4:2:0 chroma prediction. Coordinates in eighth chroma samples.
pub fn avc_chroma_eighth(p:&[u16],w:usize,h:usize,x8:i64,y8:i64,bits:u8)->Result<u16>{
 let max=peak(bits)?;
 if w==0||h==0||w>16384||h>16384||w.checked_mul(h)!=Some(p.len()){return Err("Invalid chroma plane".into());}
 let x=x8.div_euclid(8);let y=y8.div_euclid(8);
 let fx=x8.rem_euclid(8);let fy=y8.rem_euclid(8);
 let get=|a:i64,b:i64|->Result<i64>{let v=p[b.clamp(0,h as i64-1)as usize*w+a.clamp(0,w as i64-1)as usize];if v>max{return Err("Invalid chroma sample".into());}Ok(i64::from(v))};
 Ok((((8-fx)*(8-fy)*get(x,y)?+fx*(8-fy)*get(x+1,y)?+(8-fx)*fy*get(x,y+1)?+fx*fy*get(x+1,y+1)?+32)>>6)as u16)
}
// H.265 inter-prediction filter coefficients, all phases sum to 64.
const HEVC_LUMA:[[i64;8];4]=[
 [0,0,0,64,0,0,0,0],[-1,4,-10,58,17,-5,1,0],
 [-1,4,-11,40,40,-11,4,-1],[0,1,-5,17,58,-10,4,-1]];
const HEVC_CHROMA:[[i64;4];8]=[
 [0,64,0,0],[-2,58,10,-2],[-4,54,16,-2],[-6,46,28,-4],
 [-4,36,36,-4],[-4,28,46,-6],[-2,16,54,-4],[-2,10,58,-2]];
/// HEVC unweighted single-reference prediction, Main/Main10.
/// Coordinates in quarter luma or eighth chroma samples. Internal precision
/// is retained between passes. Weighted/bi-prediction is not covered.
pub fn hevc_fractional(p:&[u16],w:usize,h:usize,x:i64,y:i64,bits:u8,chroma:bool)->Result<u16>{
 if !matches!(bits,8|10)||w==0||h==0||w>16384||h>16384||w.checked_mul(h)!=Some(p.len()){return Err("Invalid HEVC interpolation domain".into());}
 let max=peak(bits)?;let phase=if chroma{8}else{4};let (ix,iy)=(x.div_euclid(phase),y.div_euclid(phase));
 let (fx,fy)=(x.rem_euclid(phase)as usize,y.rem_euclid(phase)as usize);
 let (kx,ky,origin):(&[i64],&[i64],i64)=if chroma{(&HEVC_CHROMA[fx],&HEVC_CHROMA[fy],-1)}else{(&HEVC_LUMA[fx],&HEVC_LUMA[fy],-3)};
 let shift=bits-8;let final_shift=12-shift;
 let mut sum=0i64;
 for(j,&wy)in ky.iter().enumerate(){if wy==0{continue;}let row=(iy+j as i64+origin).clamp(0,h as i64-1)as usize;let mut v=0i64;
  for(i,&wx)in kx.iter().enumerate(){if wx==0{continue;}let col=(ix+i as i64+origin).clamp(0,w as i64-1)as usize;let z=p[row*w+col];if z>max{return Err("Invalid HEVC reference sample".into());}v+=wx*i64::from(z);}
  sum+=wy*(v>>shift);
 }
 Ok(((sum+(1i64<<(final_shift-1)))>>final_shift).clamp(0,i64::from(max))as u16)
}
#[test]fn native_fractional_prediction_vectors(){
 let flat=[511;16];for y in -8..20{for x in -8..20{
 assert_eq!(avc_qpel(&flat,4,4,x,y,10).unwrap(),511);
 assert_eq!(hevc_fractional(&flat,4,4,x,y,10,false).unwrap(),511);
 assert_eq!(hevc_fractional(&flat,4,4,x,y,10,true).unwrap(),511);
 }}
 let p=[0,64,128,192];assert_eq!(avc_chroma_eighth(&p,2,2,4,4,8).unwrap(),96);
 let ramp:Vec<u16>=(0..16).flat_map(|_|(0..16).map(|x|x*16)).collect();
 for f in 0..4{assert_eq!(hevc_fractional(&ramp,16,16,28+f,28,8,false).unwrap(),(112+4*f)as u16);}
 assert!(hevc_fractional(&[1024],1,1,0,0,10,false).is_err());
}

/// AVC High 8x8 integer inverse transform, inverse-scaled coefficients.
fn avc_pass8(d:[i64;8])->[i64;8]{
 let a0=d[0]+d[4];let a2=d[0]-d[4];let a4=(d[2]>>1)-d[6];let a6=d[2]+(d[6]>>1);
 let a1=-d[3]+d[5]-d[7]-(d[7]>>1);let a3=d[1]+d[7]-d[3]-(d[3]>>1);
 let a5=-d[1]+d[7]+d[5]+(d[5]>>1);let a7=d[3]+d[5]+d[1]+(d[1]>>1);
 let b0=a0+a6;let b2=a2+a4;let b4=a2-a4;let b6=a0-a6;
 let b1=a1+(a7>>2);let b3=a3+(a5>>2);let b5=(a3>>2)-a5;let b7=a7-(a1>>2);
 [b0+b7,b2+b5,b4+b3,b6+b1,b6-b1,b4-b3,b2-b5,b0-b7]
}
pub fn avc_inverse8x8(coeff:[i32;64])->Result<[i32;64]>{
 let mut tmp=[0i64;64];let mut out=[0i32;64];
 for y in 0..8{tmp[y*8..y*8+8].copy_from_slice(&avc_pass8(std::array::from_fn(|x|i64::from(coeff[y*8+x]))));}
 for x in 0..8{let v=avc_pass8(std::array::from_fn(|y|tmp[y*8+x]));for y in 0..8{out[y*8+x]=i32::try_from((v[y]+32)>>6)?;}}
 Ok(out)
}
/// HEVC intra-luma 4x4 inverse DST, Main/Main10. Already inverse-scaled.
pub fn hevc_inverse_dst4(coeff:[i32;16],bits:u8)->Result<[i32;16]>{
 if !matches!(bits,8|10)||coeff.iter().any(|v|!(-32768..=32767).contains(v)){return Err("Unsupported DST domain".into());}
 let m=[[29i64,55,74,84],[74,74,0,-74],[84,-29,-74,55],[55,-84,74,-29]];
 let mut tmp=[0i64;16];let mut out=[0i32;16];
 for x in 0..4{for y in 0..4{let sum=(0..4).map(|k|m[k][y]*i64::from(coeff[k*4+x])).sum::<i64>();tmp[y*4+x]=((sum+64)>>7).clamp(-32768,32767);}}
 let shift=20-bits;
 for y in 0..4{for x in 0..4{let sum=(0..4).map(|k|m[k][x]*tmp[y*4+k]).sum::<i64>();out[y*4+x]=((sum+(1i64<<(shift-1)))>>shift).clamp(-32768,32767)as i32;}}
 Ok(out)
}
/// Reconstruct a rectangular block directly in the destination plane.
pub fn reconstruct_block(plane:&mut[u16],stride:usize,x:usize,y:usize,w:usize,h:usize,pred:&[u16],res:&[i32],bits:u8)->Result<()>{
 let max=peak(bits)?;
 if stride==0||!plane.len().is_multiple_of(stride)||w==0||h==0||w>64||h>64||x.checked_add(w).is_none_or(|z|z>stride)||y.checked_add(h).is_none_or(|z|z>plane.len()/stride)||pred.len()!=w*h||res.len()!=w*h||pred.iter().any(|&v|v>max){return Err("Invalid reconstruction block".into());}
 for j in 0..h{for i in 0..w{let k=j*w+i;plane[(y+j)*stride+x+i]=(i64::from(pred[k])+i64::from(res[k])).clamp(0,i64::from(max))as u16;}}
 Ok(())
}
#[test]fn native_additional_transforms(){
 let mut c=[0;64];c[0]=64;assert_eq!(avc_inverse8x8(c).unwrap(),[1;64]);
 let mut c=[0;16];c[0]=128;let d=hevc_inverse_dst4(c,10).unwrap();
 assert_eq!(d,[1,2,2,2,2,3,4,5,2,4,5,6,2,5,6,7]);
 let mut p=[0;16];reconstruct_block(&mut p,4,1,1,2,2,&[100;4],&[-101,0,20,999],8).unwrap();assert_eq!(p,[0,0,0,0,0,0,100,0,0,120,255,0,0,0,0,0]);
}

/// Strong AVC luma deblocking for bS=4. Caller supplies normative thresholds
/// and determines edge eligibility, including slice boundary restrictions.
pub fn avc_deblock_strong(edge:[u16;8],bits:u8,alpha:u16,beta:u16)->Result<[u16;8]>{
 let max=peak(bits)?;if edge.iter().any(|&v|v>max){return Err("Invalid edge sample".into());}
 let [p3,p2,p1,p0,q0,q1,q2,q3]=edge.map(i32::from);
 let a=i32::from(alpha);let b=i32::from(beta);
 if (p0-q0).abs()>=a||(p1-p0).abs()>=b||(q1-q0).abs()>=b{return Ok(edge);}
 let smooth=(p0-q0).abs()<((a>>2)+2);
 let sp=smooth&&(p2-p0).abs()<b;let sq=smooth&&(q2-q0).abs()<b;
 let mut out=edge;
 out[3]=if sp{((p2+2*p1+2*p0+2*q0+q1+4)>>3)as u16}else{((2*p1+p0+q1+2)>>2)as u16};
 out[4]=if sq{((q2+2*q1+2*q0+2*p0+p1+4)>>3)as u16}else{((2*q1+q0+p1+2)>>2)as u16};
 if sp{out[1]=((2*p3+3*p2+p1+p0+q0+4)>>3)as u16;out[2]=((p2+p1+p0+q0+2)>>2)as u16;}
 if sq{out[6]=((2*q3+3*q2+q1+q0+p0+4)>>3)as u16;out[5]=((q2+q1+q0+p0+2)>>2)as u16;}
 Ok(out)
}
/// HEVC normal luma edge filter for a caller-admitted edge. The enclosing
/// decoder must derive beta/tC, boundary strength, segment decision and
/// side eligibility from the actual coding syntax.
pub fn hevc_deblock_normal(edge:[u16;6],bits:u8,tc:u16,second_p:bool,second_q:bool)->Result<[u16;6]>{
 let max=peak(bits)?;if edge.iter().any(|&v|v>max){return Err("Invalid edge sample".into());}
 let [p2,p1,p0,q0,q1,q2]=edge.map(i32::from);let tc=i32::from(tc);
 let d=(9*(q0-p0)-3*(q1-p1)+8)>>4;
 if d.abs()>=10*tc{return Ok(edge);}
 let d=d.clamp(-tc,tc);let t=tc>>1;let clip=|v:i32|v.clamp(0,i32::from(max))as u16;
 let dp=((((p2+p0+1)>>1)-p1+d)>>1).clamp(-t,t);
 let dq=((((q2+q0+1)>>1)-q1-d)>>1).clamp(-t,t);
 Ok([edge[0],clip(p1+if second_p{dp}else{0}),clip(p0+d),clip(q0-d),clip(q1+if second_q{dq}else{0}),edge[5]])
}
#[test]fn native_deblock_strong_normal(){
 let flat=[512;8];assert_eq!(avc_deblock_strong(flat,10,40,20).unwrap(),flat);
 let edge=[100,100,100,100,104,104,104,104];let out=avc_deblock_strong(edge,8,40,20).unwrap();assert_eq!(out,[100,101,101,102,103,103,104,104]);
 let e=[100,100,100,104,104,104];assert_eq!(hevc_deblock_normal(e,8,4,true,true).unwrap(),[100,101,102,102,103,104]);
}

/// Flat scaling matrix AVC ordinary 4x4 residual. QP is QP' (including
/// bit-depth offset). Intra16 DC, chroma DC and custom scaling lists require
/// their own normative paths and must not be routed through this function.
pub fn avc_flat_dequant4(scan:[i32;16],qp_prime:u8)->Result<[i32;16]>{
 if qp_prime>75{return Err("Invalid AVC QP prime".into());}
 const ZIG:[usize;16]=[0,1,4,8,5,2,3,6,9,12,13,10,7,11,14,15];
 const V:[[i64;3];6]=[[10,13,16],[11,14,18],[13,16,20],[14,18,23],[16,20,25],[18,23,29]];
 let mut out=[0;16];let q=usize::from(qp_prime/6);let row=V[usize::from(qp_prime%6)];
 for (i,&v) in scan.iter().enumerate(){
  let k=ZIG[i];let category=(k%4)%2+(k/4)%2;
  let scaled=i64::from(v)*row[category]*(1i64<<q);
  out[k]=i32::try_from(scaled)?;
 }Ok(out)
}
/// Ordinary 4x4 CAVLC residual -> inverse scaling -> inverse transform ->
/// reconstructed block. Caller supplies the resolved prediction and flat
/// scaling-matrix admission. No slice type or transform flags are inferred.
pub fn reconstruct_cavlc4(bits:&mut Bits<'_>,nc:i8,qp_prime:u8,prediction:[u16;16],depth:u8)->Result<([u16;16],u8)>{
 if !(0..=16).contains(&nc)||!matches!(depth,8|10)||qp_prime>51+6*(depth-8){return Err("Unsupported CAVLC reconstruction domain".into());}
 let (scan,total)=crate::native_cavlc::residual(bits,nc,16)?;
 let residual=avc_inverse4x4(avc_flat_dequant4(scan,qp_prime)?)?;
 Ok((reconstruct4(prediction,residual,depth)?,total))
}
#[test]fn native_cavlc_reconstruction_chain(){
 let mut b=Bits::new(&[0b01010000]); // one trailing +1, total_zeros=0
 let (p,n)=reconstruct_cavlc4(&mut b,0,18,[100;16],8).unwrap();
 assert_eq!(n,1);assert_eq!(p,[101;16]);
 let mut b=Bits::new(&[128]);assert_eq!(reconstruct_cavlc4(&mut b,0,18,[100;16],8).unwrap(),([100;16],0));
}

/// Progressive AVC type-0 POC MSB derivation. Caller supplies the previous
/// reference picture state after applying MMCO5/IDR resets. No state is
/// implicitly advanced for non-reference pictures.
pub fn avc_poc_type0(prev_msb:i64,prev_lsb:u32,lsb:u32,width:u8,idr:bool)->Result<i64>{
 if !(4..=16).contains(&width){return Err("Invalid POC width".into());}
 let max=1u32<<width;if lsb>=max||prev_lsb>=max{return Err("Invalid POC LSB".into());}
 let msb=if idr{0}else if lsb<prev_lsb&&prev_lsb-lsb>=max/2{
  prev_msb.checked_add(i64::from(max)).ok_or("POC overflow")?
 }else if lsb>prev_lsb&&lsb-prev_lsb>max/2{
  prev_msb.checked_sub(i64::from(max)).ok_or("POC overflow")?
 }else{prev_msb};
 msb.checked_add(i64::from(lsb)).ok_or_else(||"POC overflow".into())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ShortReference{pub poc:i64,pub frame_num:u32}
/// Default AVC progressive short-term reference lists, before any slice-list
/// modifications. Long-term references, fields and adaptive marking remain
/// separate. Output values are POCs, to be resolved by the reference store.
pub fn avc_short_lists(refs:&[ShortReference],frame_num:u32,max_frame_num:u32,current_poc:i64,b_slice:bool)->Result<(Vec<i64>,Vec<i64>)>{
 if refs.len()>16||!(16..=65536).contains(&max_frame_num)||!max_frame_num.is_power_of_two()||frame_num>=max_frame_num{return Err("Invalid reference-list domain".into());}
 for (i,r) in refs.iter().enumerate(){if r.frame_num>=max_frame_num||refs[..i].iter().any(|p|p.poc==r.poc||p.frame_num==r.frame_num)||(b_slice&&r.poc==current_poc){return Err("Invalid short-term reference identity".into());}}
 let mut a=refs.to_vec();
 if !b_slice{
  a.sort_by_key(|r|std::cmp::Reverse(i64::from(r.frame_num)-if r.frame_num>frame_num{i64::from(max_frame_num)}else{0}));
  return Ok((a.iter().map(|r|r.poc).collect(),Vec::new()));
 }
 let mut before:Vec<i64>=a.iter().filter(|r|r.poc<current_poc).map(|r|r.poc).collect();
 let mut after:Vec<i64>=a.iter().filter(|r|r.poc>current_poc).map(|r|r.poc).collect();
 before.sort_unstable_by(|a,b|b.cmp(a));after.sort_unstable();
 let l0:Vec<i64>=before.iter().chain(&after).copied().collect();
 let mut l1:Vec<i64>=after.iter().chain(&before).copied().collect();
 if l1==l0&&l1.len()>1{l1.swap(0,1);}
 Ok((l0,l1))
}
/// AVC 4x4 vertical/horizontal prediction from an available boundary.
pub fn avc_intra_axis4(edge:[u16;4],vertical:bool,bits:u8)->Result<[u16;16]>{
 let max=peak(bits)?;if edge.iter().any(|&n|n>max){return Err("Invalid intra reference".into());}
 Ok(std::array::from_fn(|i|edge[if vertical{i%4}else{i/4}]))
}
#[test]fn native_poc_and_reference_lists(){
 assert_eq!(avc_poc_type0(0,14,1,4,false).unwrap(),17);
 assert_eq!(avc_poc_type0(16,1,14,4,false).unwrap(),14);
 let refs=[ShortReference{poc:0,frame_num:14},ShortReference{poc:4,frame_num:15},ShortReference{poc:8,frame_num:0}];
 assert_eq!(avc_short_lists(&refs,1,16,6,false).unwrap().0,vec![8,4,0]);
 assert_eq!(avc_short_lists(&refs,1,16,6,true).unwrap(),(vec![4,0,8],vec![8,4,0]));
 assert_eq!(avc_short_lists(&refs[..2],1,16,6,true).unwrap(),(vec![4,0],vec![0,4]));
 assert_eq!(avc_intra_axis4([1,2,3,4],false,8).unwrap(),[1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4]);
}
