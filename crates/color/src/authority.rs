//! Shared color authority v1. One prepared transform per signal/working-space pair.
//! A browser layer is SDR only; HDR media never passes through a browser capture.
use serde::{Serialize,Deserialize};
use crate::{Transfer,craft_bridge::ColorBridge,craft_full::{ColorPipeline,ColorSpace,Range as CraftRange},filmcraft_signal as yuv};
pub type Result<T>=std::result::Result<T,String>;
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Matrix{Rgb,Bt601,Bt709,Bt2020Ncl}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Range{Full,Limited}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Alpha{Opaque,Straight,Premultiplied}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Layout{Rgb,Yuv444,Yuv422,Yuv420}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Chroma{CoSited,Center}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Route{NativeHighDepth,ChromiumSdrLayer}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Intent{Legacy709Scene,Srgb,Linear709,Managed(ColorSpace)}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]pub struct Signal{pub matrix:Matrix,pub range:Range,pub layout:Layout,pub bits:u8,pub alpha:Alpha,pub intent:Intent,pub chroma:Option<Chroma>,pub peak_nits:Option<f64>,pub route:Route}
impl Signal{
 pub fn validate(self)->Result<()>{
  if !matches!(self.bits,8|10|12|16){return Err("Unsupported signal bit depth".into())}
  if (self.matrix==Matrix::Rgb)!=(self.layout==Layout::Rgb)||self.layout==Layout::Rgb&&self.chroma.is_some()||matches!(self.layout,Layout::Yuv420|Layout::Yuv422)&&self.chroma.is_none(){return Err("Matrix/layout/chroma conflict".into())}
  if self.layout!=Layout::Rgb&&self.alpha==Alpha::Premultiplied{return Err("Premultiplied encoded YUV is ambiguous".into())}
  if self.alpha==Alpha::Premultiplied{return Err("Unpremultiply in the declared encoded domain first".into())}
  if self.peak_nits.is_some_and(|v|!v.is_finite()||!(1.0..=10000.).contains(&v)){return Err("Invalid mastering peak".into())}
  if self.route==Route::ChromiumSdrLayer&&(self.intent!=Intent::Srgb||self.matrix!=Matrix::Rgb||self.range!=Range::Full||self.bits!=8){return Err("Browser layer must be full-range SDR sRGB8; HDR remains native".into())}
  Ok(())
 }
}
/// Metadata on the actual admitted legacy raster. Original source tags are recorded
/// separately by the provider. No claim that an 8-bit source gains information.
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize)]
#[serde(rename_all="snake_case")]pub enum RasterDomain{Legacy709Scene,Srgb,Linear709,Linear2020Relative,Pq2020,Hlg2020,CameraLogRgb,CameraLogYuv,CameraRawBayer}
impl RasterDomain{
 pub fn legacy(t:Transfer)->Self{match t{Transfer::Bt709=>Self::Legacy709Scene,Transfer::Srgb=>Self::Srgb,Transfer::Linear=>Self::Linear709}}
 pub fn sdr_transfer(self)->Option<Transfer>{match self{Self::Legacy709Scene=>Some(Transfer::Bt709),Self::Srgb=>Some(Transfer::Srgb),Self::Linear709=>Some(Transfer::Linear),_=>None}}
}
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]
#[serde(rename_all="snake_case")]pub enum Units{RelativeLinear,Absolute10000Nits}
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]pub struct Vector{pub rgb:[f32;3],pub alpha:f32,pub units:Units,pub gamut:crate::craft_full::Gamut}
enum Kernel{Legacy(Transfer),Managed(ColorBridge)}
/// Prepared sandwich: code normalization -> existing transfer/gamut -> one
/// premultiplication. Grade/composition/display are separate consumers of Vector.
pub struct Sandwich{signal:Signal,kernel:Kernel,units:Units,gamut:crate::craft_full::Gamut,managed_hdr:bool}
impl Sandwich{
 /// Explicit camera-log adapter for decoded RGB only. The caller must supply
 /// the camera gamut/curve and actual raster range; never infer from a generic
 /// BT.709 container tag. Native source admission remains a separate gate.
 pub fn camera_log_rgb(space:ColorSpace,bits:u8,range:Range)->Result<Self>{
  if !space.is_log()||!matches!(bits,10|12|16){return Err("Explicit high-depth camera log space required".into())}
  let signal=Signal{matrix:Matrix::Rgb,range,layout:Layout::Rgb,bits,alpha:Alpha::Opaque,intent:Intent::Managed(space),chroma:None,peak_nits:None,route:Route::NativeHighDepth};
  let pipe=ColorPipeline{working:crate::craft_full::WorkingSpace::Rec2100Pq,auto_tone_map:false,..ColorPipeline::REC709};
  Self::prepare(signal,pipe,ColorSpace::Rec2100Pq,203.)
 }
 pub fn prepare(signal:Signal,pipe:ColorPipeline,target:ColorSpace,reference_white_nits:f32)->Result<Self>{
  signal.validate()?;
  if !reference_white_nits.is_finite()||!(80.0..=300.).contains(&reference_white_nits){return Err("Invalid reference white".into())}
  let hdr=pipe.working.is_hdr();
  // Existing Craft bridge uses 203 nits per working unit. Do not pretend
  // a different HDR reference white is honored by that implementation.
  if hdr&&reference_white_nits!=203.{return Err("Managed HDR v1 requires 203 nit reference white".into())}
  if pipe.wide_gamut&&hdr{return Err("HDR wide-gamut override not qualified".into())}
  let units=if hdr{Units::Absolute10000Nits}else{Units::RelativeLinear};
  let (kernel,managed_hdr)=match signal.intent{
   Intent::Legacy709Scene|Intent::Linear709|Intent::Srgb if !hdr&&!pipe.wide_gamut=>{
    let t=match signal.intent{Intent::Legacy709Scene=>Transfer::Bt709,Intent::Srgb=>Transfer::Srgb,_=>Transfer::Linear};
    (Kernel::Legacy(t),false)
   },
   Intent::Srgb|Intent::Linear709|Intent::Managed(_)=>{
    let src=match signal.intent{Intent::Srgb=>ColorSpace::Srgb,Intent::Linear709=>ColorSpace::Linear709,Intent::Managed(s)=>s,_=>unreachable!()};
    // YUV normalization produces full-range RGB; never apply limited range twice.
    let range=CraftRange::Full;
    let b=ColorBridge::new(src,range,pipe,target,signal.peak_nits).ok_or("Invalid managed transform")?;
    (Kernel::Managed(b),hdr)
   },
   _=>return Err("Legacy scene 709 to wide/HDR needs explicit scene/display mapping".into())
  };
  Ok(Self{signal,kernel,units,gamut:pipe.working_gamut(),managed_hdr})
 }
 fn vector(&self,mut encoded:[f32;3],a:f32)->Result<Vector>{
  if encoded.iter().any(|v|!v.is_finite())||!a.is_finite()||!(0.0..=1.).contains(&a)||self.signal.alpha==Alpha::Opaque&&a!=1.{return Err("Invalid alpha or signal".into())}
  if self.signal.layout==Layout::Rgb&&self.signal.range==Range::Limited{let k=(1u32<<(self.signal.bits-8))as f32;let max=((1u32<<self.signal.bits)-1)as f32;encoded=encoded.map(|v|(v*max-16.*k)/(219.*k));}
  let x=match &self.kernel{
   Kernel::Legacy(t)=>{
    encoded.map(|v|t.decode(v))
   },
   Kernel::Managed(b)=>{let w=b.working_rgb(encoded).ok_or("Invalid managed RGB")?;if self.managed_hdr{b.to_edit_hdr(w).ok_or("HDR unit mismatch")?}else{w}}
  };
  let rgb=x.map(|v|v*a);if rgb.iter().any(|v|!v.is_finite()){return Err("Nonfinite working vector".into())}
  Ok(Vector{rgb,alpha:a,units:self.units,gamut:self.gamut})
 }
 pub fn rgb(&self,encoded:[f32;3],alpha:f32)->Result<Vector>{
  if self.signal.layout!=Layout::Rgb{return Err("Expected encoded RGB".into())}self.vector(encoded,alpha)
 }
 pub fn ycbcr(&self,codes:[u32;3],alpha:f32)->Result<Vector>{
  let matrix=match self.signal.matrix{Matrix::Bt601=>yuv::Matrix::Bt601,Matrix::Bt709=>yuv::Matrix::Bt709,Matrix::Bt2020Ncl=>yuv::Matrix::Bt2020Ncl,_=>return Err("Expected YUV".into())};
  let range=if self.signal.range==Range::Full{yuv::Range::Full}else{yuv::Range::Limited};
  let x=yuv::decode_codes(codes[0],codes[1],codes[2],self.signal.bits.into(),range,matrix).ok_or("Code outside declared depth")?;
  self.vector(x,alpha)
 }
}
#[cfg(test)]mod tests{
 use super::*;
 fn signal()->Signal{Signal{matrix:Matrix::Bt709,range:Range::Limited,layout:Layout::Yuv444,bits:10,alpha:Alpha::Opaque,intent:Intent::Legacy709Scene,chroma:None,peak_nits:None,route:Route::NativeHighDepth}}
 #[test]fn code_boundaries_and_precision(){let s=Sandwich::prepare(signal(),ColorPipeline::REC709,ColorSpace::Rec709,203.).unwrap();assert_eq!(s.ycbcr([64,512,512],1.).unwrap().rgb,[0.;3]);let mut last=-1.;for y in 64..=940{let x=s.ycbcr([y,512,512],1.).unwrap().rgb[0];assert!(x>last);last=x;}assert!((last-1.).abs()<1e-6);assert!(s.ycbcr([1024,512,512],1.).is_err());}
 #[test]fn browser_hdr_isolation(){let mut s=signal();s.route=Route::ChromiumSdrLayer;assert!(s.validate().is_err());s.matrix=Matrix::Rgb;s.layout=Layout::Rgb;s.range=Range::Full;s.bits=8;s.intent=Intent::Srgb;s.alpha=Alpha::Straight;let p=Sandwich::prepare(s,ColorPipeline::REC709,ColorSpace::Rec709,203.).unwrap();let v=p.rgb([1.,0.,0.],0.5).unwrap();assert_eq!(v.rgb,[0.5,0.,0.]);assert_eq!(v.alpha,0.5);}
 #[test]fn all_matrices_and_depths(){for matrix in [Matrix::Bt601,Matrix::Bt709,Matrix::Bt2020Ncl]{for bits in [8,10,12,16]{let p=Sandwich::prepare(Signal{matrix,bits,..signal()},ColorPipeline::REC709,ColorSpace::Rec709,203.).unwrap();let k=1<<(bits-8);assert_eq!(p.ycbcr([16*k,128*k,128*k],1.).unwrap().rgb,[0.;3]);assert!((p.ycbcr([235*k,128*k,128*k],1.).unwrap().rgb[0]-1.).abs()<1e-6);}}}
 #[test]fn explicit_hdr_units(){let p=ColorPipeline{working:crate::craft_full::WorkingSpace::Rec2100Pq,..ColorPipeline::REC709};let s=Signal{matrix:Matrix::Rgb,layout:Layout::Rgb,range:Range::Full,intent:Intent::Managed(ColorSpace::Rec2100Pq),..signal()};let t=Sandwich::prepare(s,p,ColorSpace::Rec2100Pq,203.).unwrap();let v=t.rgb([0.5;3],1.).unwrap();assert_eq!(v.units,Units::Absolute10000Nits);assert!((v.rgb[0]-crate::advanced::pq_nits(0.5)/10000.).abs()<0.001);}
}

/// Legacy transfer table is shared with the existing raster compositor; exact
/// arithmetic preserved. No new per-pixel transform in the certified SDR path.
pub fn legacy_table(t:Transfer)->Vec<f32>{(0..=65535).map(|v|t.decode(v as f32/65535.)).collect()}
/// Borrowed planar reference. Chroma is reconstructed by explicit nearest
/// sample selection (ties toward lower coordinate). This is a diagnostic
/// kernel, not a production-quality chroma upsampler or a new decoder.
pub struct Plane<'a>{pub data:&'a [u16],pub stride:usize}
pub struct Planar<'a>{pub width:usize,pub height:usize,pub y:Plane<'a>,pub cb:Plane<'a>,pub cr:Plane<'a>}
impl Plane<'_>{
 fn valid(&self,w:usize,h:usize,max:u16)->bool{self.stride>=w&&h.checked_sub(1).and_then(|v|v.checked_mul(self.stride)).and_then(|v|v.checked_add(w)).is_some_and(|n|n<=self.data.len())&&(0..h).all(|y|self.data[y*self.stride..y*self.stride+w].iter().all(|v|*v<=max))}
 fn at(&self,x:usize,y:usize)->u32{u32::from(self.data[y*self.stride+x])}
}
impl Sandwich{
 /// No full-frame intermediate allocation. Destination must already have
 /// exact geometry. Validate all planes before touching the destination.
 pub fn planar(&self,p:Planar<'_>,out:&mut [Vector])->Result<()>{
  let(w,h)=(p.width,p.height);if w==0||h==0||w>7680||h>4320||w.checked_mul(h)!=Some(out.len())||self.signal.alpha!=Alpha::Opaque{return Err("Invalid opaque planar frame".into())}
  let(dx,dy)=match self.signal.layout{Layout::Yuv444=>(1,1),Layout::Yuv422=>(2,1),Layout::Yuv420=>(2,2),_=>return Err("Expected planar YUV".into())};
  // At 2x subsampling, nearest with lower tie is floor(x/2) for both
  // cosited and centered positions. Interpolated siting is a later gate.
  let(cw,ch)=(w.div_ceil(dx),h.div_ceil(dy));let max=((1u32<<self.signal.bits)-1)as u16;
  if !p.y.valid(w,h,max)||!p.cb.valid(cw,ch,max)||!p.cr.valid(cw,ch,max){return Err("Invalid planar stride, length or code".into())}
  for y in 0..h{for x in 0..w{out[y*w+x]=self.ycbcr([p.y.at(x,y),p.cb.at(x/dx,y/dy),p.cr.at(x/dx,y/dy)],1.)?;}}Ok(())
 }
}
#[cfg(test)]mod planar_tests{use super::*;
 #[test]fn odd_geometry_and_stride(){let s=Signal{matrix:Matrix::Bt709,range:Range::Limited,layout:Layout::Yuv420,bits:10,alpha:Alpha::Opaque,intent:Intent::Legacy709Scene,chroma:Some(Chroma::Center),peak_nits:None,route:Route::NativeHighDepth};let t=Sandwich::prepare(s,ColorPipeline::REC709,ColorSpace::Rec709,203.).unwrap();let black=t.ycbcr([64,512,512],1.).unwrap();let mut out=[black;9];let y=[64,940,64,65535,940,64,940,65535,64,940,64];let c=[512,512,65535,512,512];t.planar(Planar{width:3,height:3,y:Plane{data:&y,stride:4},cb:Plane{data:&c,stride:3},cr:Plane{data:&c,stride:3}},&mut out).unwrap();assert_eq!(out[0],black);assert!((out[1].rgb[0]-1.).abs()<1e-6);assert_eq!(out[8],black);let old=out;let bad=[1024;4];assert!(t.planar(Planar{width:3,height:3,y:Plane{data:&y,stride:4},cb:Plane{data:&bad,stride:2},cr:Plane{data:&c,stride:3}},&mut out).is_err());assert_eq!(out,old);}
}

#[cfg(test)]mod camera_log_tests{
 use super::*;
 #[test]fn explicit_log_spaces_are_finite_and_monotonic(){
  let mut count=0;
  for space in ColorSpace::ALL.into_iter().filter(|s|s.is_log()){
   count+=1;
   let t=Sandwich::camera_log_rgb(space,10,Range::Full).unwrap();
   let a=t.rgb([0.4;3],1.).unwrap();let b=t.rgb([0.6;3],1.).unwrap();
   assert_eq!(a.units,Units::Absolute10000Nits);
   assert!(a.rgb.iter().zip(b.rgb).all(|(x,y)|x.is_finite()&&y.is_finite()&&*x<y),"{:?}",space);
  }
  assert_eq!(count,12);
  assert!(Sandwich::camera_log_rgb(ColorSpace::Rec709,10,Range::Full).is_err());
  assert!(Sandwich::camera_log_rgb(ColorSpace::AppleLog,8,Range::Full).is_err());
 }
}

/// Explicit open-domain scene processing, opt-in CE2 contract.
pub mod scene;
