//! Original parameter-set prefix parser. Not a full conformance validator.
//! Syntax reference: ITU-T H.264 (08/2024), H.265 (01/2026), section 7.
use crate::native_nal::{self,Bits,Codec};
use douno_core::Result;
#[derive(Debug,PartialEq,Eq)]pub struct Sequence{
 pub id:u32,pub vps:Option<u8>,pub profile:u8,pub level:u8,pub chroma:u32,
 pub luma_bits:u32,pub chroma_bits:u32,pub coded_width:u32,pub coded_height:u32,
 pub width:u32,pub height:u32,pub progressive_only:Option<bool>,
}
fn bound(n:u32,max:u32)->Result<u32>{if n>max{return Err("Parameter outside supported domain".into());}Ok(n)}
fn crop(w:u32,h:u32,sub_x:u32,sub_y:u32,b:&mut Bits<'_>)->Result<(u32,u32)>{
 if b.read(1)?==0{return Ok((w,h));}
 let l=b.ue()?;let r=b.ue()?;let t=b.ue()?;let d=b.ue()?;
 let x=(u64::from(l)+u64::from(r))*u64::from(sub_x);
 let y=(u64::from(t)+u64::from(d))*u64::from(sub_y);
 if x>=u64::from(w)||y>=u64::from(h){return Err("Invalid crop".into());}
 Ok((w-x as u32,h-y as u32))
}
fn scaling_list(b:&mut Bits<'_>,n:usize)->Result<()>{
 let(mut last,mut next)=(8i64,8i64);
 for _ in 0..n{if next!=0{next=(last+i64::from(b.se()?)).rem_euclid(256);}if next!=0{last=next;}}
 Ok(())
}
pub fn avc_sequence(nal:&[u8])->Result<Sequence>{
 if native_nal::nal(Codec::Avc,nal)?.kind!=7{return Err("Expected AVC SPS".into());}
 let x=native_nal::rbsp(&nal[1..])?;let mut b=Bits::new(&x);
 let profile=b.read(8)? as u8;let _constraints=b.read(8)?;let level=b.read(8)? as u8;let id=bound(b.ue()?,31)?;
 let(mut chroma,mut separate,mut luma_bits,mut chroma_bits)=(1, false,8,8);
 if matches!(profile,100|110|122|244|44|83|86|118|128|138|139|134|135){
  chroma=bound(b.ue()?,3)?;if chroma==3{separate=b.read(1)?!=0;}
  luma_bits=8+bound(b.ue()?,6)?;chroma_bits=8+bound(b.ue()?,6)?;b.read(1)?;
  if b.read(1)?!=0{for i in 0..if chroma==3{12}else{8}{if b.read(1)?!=0{scaling_list(&mut b,if i<6{16}else{64})?;}}}
 }else if !matches!(profile,66|77|88){return Err("Unsupported AVC profile prefix".into());}
 bound(b.ue()?,12)?;
 match bound(b.ue()?,2)?{0=>{bound(b.ue()?,12)?;},1=>{b.read(1)?;b.se()?;b.se()?;for _ in 0..bound(b.ue()?,255)?{b.se()?;}},_=>{}}
 bound(b.ue()?,16)?;b.read(1)?;
 let w=(bound(b.ue()?,1023)?+1)*16;let mh=bound(b.ue()?,1023)?+1;
 let frame_only=b.read(1)?!=0;if !frame_only{b.read(1)?;}
 let factor=if frame_only{1}else{2};let h=mh*16*factor;b.read(1)?;
 let cat=if separate{0}else{chroma};
 let (sx,sy)=match cat{1=>(2,2),2=>(2,1),_=>(1,1)};
 let(width,height)=crop(w,h,sx,sy*factor,&mut b)?;
 Ok(Sequence{id,vps:None,profile,level,chroma,luma_bits,chroma_bits,coded_width:w,coded_height:h,width,height,progressive_only:Some(frame_only)})
}
fn skip(b:&mut Bits<'_>,mut n:u32)->Result<()>{while n>0{let k=n.min(32);b.read(k as u8)?;n-=k;}Ok(())}
fn ptl(b:&mut Bits<'_>,sub:u32)->Result<(u8,u8)>{
 b.read(2)?;b.read(1)?;let profile=b.read(5)? as u8;skip(b,80)?; // 32 compatibility + 48 constraints
 let level=b.read(8)? as u8;
 let mut flags=Vec::new();for _ in 0..sub{flags.push((b.read(1)?!=0,b.read(1)?!=0));}
 if sub>0{for _ in sub..8{if b.read(2)?!=0{return Err("Reserved sublayer bits".into());}}}
 for (p,l) in flags{if p{skip(b,88)?;}if l{b.read(8)?;}}
 Ok((profile,level))
}
pub fn hevc_sequence(nal:&[u8])->Result<Sequence>{
 if native_nal::nal(Codec::Hevc,nal)?.kind!=33{return Err("Expected HEVC SPS".into());}
 let x=native_nal::rbsp(&nal[2..])?;let mut b=Bits::new(&x);
 let vps=b.read(4)? as u8;let sub=bound(b.read(3)?,6)?;b.read(1)?;
 let(profile,level)=ptl(&mut b,sub)?;let id=bound(b.ue()?,15)?;let chroma=bound(b.ue()?,3)?;
 let separate=chroma==3&&b.read(1)?!=0;
 let w=bound(b.ue()?,16384)?;let h=bound(b.ue()?,16384)?;if w==0||h==0{return Err("Empty picture".into());}
 let(sx,sy)=if separate{(1,1)}else{match chroma{1=>(2,2),2=>(2,1),_=>(1,1)}};
 let(width,height)=crop(w,h,sx,sy,&mut b)?;
 let luma_bits=8+bound(b.ue()?,8)?;let chroma_bits=8+bound(b.ue()?,8)?;
 Ok(Sequence{id,vps:Some(vps),profile,level,chroma,luma_bits,chroma_bits,coded_width:w,coded_height:h,width,height,progressive_only:None})
}
#[derive(Debug,PartialEq,Eq)]pub struct Picture{pub id:u32,pub sps:u32,pub cabac:bool}
pub fn picture(codec:Codec,nal:&[u8])->Result<Picture>{
 let kind=native_nal::nal(codec,nal)?.kind;
 if (codec==Codec::Avc&&kind!=8)||(codec==Codec::Hevc&&kind!=34){return Err("Expected PPS".into());}
 let x=native_nal::rbsp(&nal[if codec==Codec::Avc{1}else{2}..])?;let mut b=Bits::new(&x);
 let(id,sps,cabac)=if codec==Codec::Avc{(bound(b.ue()?,255)?,bound(b.ue()?,31)?,b.read(1)?!=0)}else{(bound(b.ue()?,63)?,bound(b.ue()?,15)?,true)};
 Ok(Picture{id,sps,cabac})
}
pub fn hevc_vps_identity(nal:&[u8])->Result<(u8,u32)>{
 if native_nal::nal(Codec::Hevc,nal)?.kind!=32{return Err("Expected HEVC VPS".into());}
 let x=native_nal::rbsp(&nal[2..])?;let mut b=Bits::new(&x);let id=b.read(4)? as u8;
 b.read(2)?;b.read(6)?;let sub=bound(b.read(3)?,6)?;Ok((id,sub+1))
}
#[test]fn pps_prefix(){assert_eq!(picture(Codec::Avc,&[0x68,0xe0]).unwrap(),Picture{id:0,sps:0,cabac:true});assert!(picture(Codec::Avc,&[0x67,0xe0]).is_err());}
