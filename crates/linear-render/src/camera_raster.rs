//! Explicit high-depth camera raster adapters. No codec guessing or SDR clamp.
use douno_core::Result;
use douno_color::{craft_full::{ColorSpace,Range,Gamut,spaces::{inverse,mul,to_f32},transform::decode_channel},filmcraft_signal::{Matrix,ycbcr_to_rgb}};
use serde::{Deserialize,Serialize};
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Bayer{Rggb,Bggr,Grbg,Gbrg}
impl Bayer{fn channel(self,x:usize,y:usize)->usize{let i=(y%2)*2+x%2;match self{Self::Rggb=>[0,1,1,2][i],Self::Bggr=>[2,1,1,0][i],Self::Grbg=>[1,0,2,1][i],Self::Gbrg=>[1,2,0,1][i]}}}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSpec{pub pattern:Bayer,pub black:[f64;3],pub white:[f64;3],pub gain:[f64;3],pub camera_to_xyz_d65:[[f64;3];3]}
impl RawSpec{
 pub fn matrix(&self)->Result<[[f32;3];3]>{
  if (0..3).any(|i|!self.black[i].is_finite()||!self.white[i].is_finite()||self.black[i]<0.||self.white[i]>65535.||self.white[i]<=self.black[i]||!self.gain[i].is_finite()||!(0.01..=64.).contains(&self.gain[i]))||self.camera_to_xyz_d65.iter().flatten().any(|v|!v.is_finite()||v.abs()>64.){return Err("Invalid calibrated Bayer metadata".into())}
  let m=self.camera_to_xyz_d65;let d=m[0][0]*(m[1][1]*m[2][2]-m[1][2]*m[2][1])-m[0][1]*(m[1][0]*m[2][2]-m[1][2]*m[2][0])+m[0][2]*(m[1][0]*m[2][1]-m[1][1]*m[2][0]);
  if d.abs()<1e-8{return Err("Singular camera matrix".into())}Ok(to_f32(&mul(&inverse(&Gamut::Bt2020.to_xyz()),&m)))
 }
 pub fn format(&self)->&'static str{match self.pattern{Bayer::Rggb=>"bayer_rggb16le",Bayer::Bggr=>"bayer_bggr16le",Bayer::Grbg=>"bayer_grbg16le",Bayer::Gbrg=>"bayer_gbrg16le"}}
}
#[derive(Clone,Debug)]
pub enum NativeCamera{Yuv{space:ColorSpace,bits:u32,sx:usize,sy:usize,full:bool,matrix:Matrix,left:bool,top:bool,format:String},Raw(RawSpec)}
impl NativeCamera{
 pub fn format(&self)->&str{match self{Self::Yuv{format,..}=>format,Self::Raw(s)=>s.format()}}
 pub fn wire_bytes(&self,w:usize,h:usize)->usize{match self{Self::Raw(_)=>w*h*2,Self::Yuv{sx,sy,..}=>(w*h+2*w.div_ceil(*sx)*h.div_ceil(*sy))*2}}
 pub fn from_yuv(space:ColorSpace,v:&serde_json::Value)->Result<Self>{
  let f=v["pix_fmt"].as_str().ok_or("Missing YUV format")?;
  let (sx,sy,bits)=match f{"yuv420p10le"=>(2,2,10),"yuv420p12le"=>(2,2,12),"yuv420p16le"=>(2,2,16),"yuv422p10le"=>(2,1,10),"yuv422p12le"=>(2,1,12),"yuv422p16le"=>(2,1,16),"yuv444p10le"=>(1,1,10),"yuv444p12le"=>(1,1,12),"yuv444p16le"=>(1,1,16),_=>return Err("Unsupported native camera YUV format".into())};
  let full=match v["color_range"].as_str(){Some("pc")=>true,Some("tv")=>false,_=>return Err("Explicit YUV range required".into())};
  let matrix=match v["color_space"].as_str(){Some("bt709")=>Matrix::Bt709,Some("bt2020nc")=>Matrix::Bt2020Ncl,Some("smpte170m"|"bt470bg")=>Matrix::Bt601,_=>return Err("Explicit nonconstant luminance YUV matrix required".into())};
  let(left,top)=if sx==1{(true,true)}else{match v["chroma_location"].as_str(){Some("left")=>(true,false),Some("center")=>(false,false),Some("topleft")=>(true,true),_=>return Err("Explicit supported chroma siting required".into())}};
  if !space.is_log(){return Err("Camera Log interpretation required".into())}Ok(Self::Yuv{space,bits,sx,sy,full,matrix,left,top,format:f.into()})
 }
 /// Write straight linear camera RGB + opaque alpha; matrix applied once
 /// by the compositor before geometry interpolation. No 16-bit RGB requantization.
 pub fn decode(&self,wire:&[u8],w:usize,h:usize,out:&mut Vec<u8>)->Result<()>{
  if w<2||h<2||w>7680||h>7680||wire.len()!=self.wire_bytes(w,h){return Err("Camera frame geometry mismatch".into())}
  let read=|i:usize|u16::from_le_bytes([wire[2*i],wire[2*i+1]])as f64;
  out.clear();out.try_reserve_exact(w*h*16).map_err(|_|"Camera float raster allocation")?;
  for y in 0..h{for x in 0..w{
   let rgb=match self{
    Self::Yuv{space,bits,sx,sy,full,matrix,left,top,..}=>{
     let max=((1u32<<bits)-1)as f64;let k=(1u32<<(bits-8))as f64;let cw=w.div_ceil(*sx);let ch=h.div_ceil(*sy);
     let read_checked=|i|->Result<f64>{let v=read(i);if v>max{return Err("YUV code exceeds bit depth".into())}Ok(v)};
     let cx=((x as f64-if *left{0.}else{(*sx as f64-1.)/2.})/ *sx as f64).clamp(0.,(cw-1)as f64);
     let cy=((y as f64-if *top{0.}else{(*sy as f64-1.)/2.})/ *sy as f64).clamp(0.,(ch-1)as f64);
     let(ix,iy)=(cx.floor()as usize,cy.floor()as usize);let (u,v)=(cx-ix as f64,cy-iy as f64);
     let sample=|offset:usize|->Result<f64>{let at=|x,y|read_checked(offset+y*cw+x);let nx=(ix+1).min(cw-1);let ny=(iy+1).min(ch-1);Ok((at(ix,iy)?*(1.-u)+at(nx,iy)?*u)*(1.-v)+(at(ix,ny)?*(1.-u)+at(nx,ny)?*u)*v)};
     let yy=read_checked(y*w+x)?;let cb=sample(w*h)?;let cr=sample(w*h+cw*ch)?;
     let(y,c1,c2)=if *full{(yy/max,(cb-128.*k)/max,(cr-128.*k)/max)}else{((yy-16.*k)/(219.*k),(cb-128.*k)/(224.*k),(cr-128.*k)/(224.*k))};
     ycbcr_to_rgb(y as f32,c1 as f32,c2 as f32,*matrix).map(|v|decode_channel(v as f64,space.curve(),if *full{Range::Full}else{Range::Limited})as f32)
    },
    Self::Raw(s)=>{
     let mut sum=[0f64;3];let mut count=[0usize;3];let own=s.pattern.channel(x,y);
     for j in y.saturating_sub(1)..=(y+1).min(h-1){for i in x.saturating_sub(1)..=(x+1).min(w-1){let c=s.pattern.channel(i,j);if c==own&&(i!=x||j!=y){continue}sum[c]+=(read(j*w+i)-s.black[c])/(s.white[c]-s.black[c])*s.gain[c];count[c]+=1;}}
     if count.contains(&0){return Err("Bayer neighborhood incomplete".into())}std::array::from_fn(|i|(sum[i]/count[i]as f64)as f32)
    }
   };
   if rgb.iter().any(|v|!v.is_finite()){return Err("Camera decode overflow".into())}
   for v in rgb.into_iter().chain([1.]){out.extend(v.to_le_bytes())}
  }}Ok(())
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn yuv_superwhite_and_negative(){let s=NativeCamera::from_yuv(ColorSpace::SLog3SGamut3,&serde_json::json!({"pix_fmt":"yuv444p10le","color_range":"tv","color_space":"bt709"})).unwrap();let mut wire=vec![];for v in [0u16,420,940,1023,512,512,512,512,512,512,512,512]{wire.extend(v.to_le_bytes())}let mut out=vec![];s.decode(&wire,2,2,&mut out).unwrap();let at=|i:usize|f32::from_le_bytes(out[i*16..i*16+4].try_into().unwrap());assert!(at(0)<0.&&at(3)>1.);assert!(at(3)>at(2));}
 #[test]fn bayer_preserves_under_over(){let s=RawSpec{pattern:Bayer::Rggb,black:[100.;3],white:[1000.;3],gain:[1.;3],camera_to_xyz_d65:Gamut::Bt2020.to_xyz()};s.matrix().unwrap();let mut wire=vec![];for v in [50u16,500,500,1500]{wire.extend(v.to_le_bytes())}let mut out=vec![];NativeCamera::Raw(s).decode(&wire,2,2,&mut out).unwrap();let f=|i:usize|f32::from_le_bytes(out[i*4..i*4+4].try_into().unwrap());assert!(f(0)<0.&&f(2)>1.);}
}
