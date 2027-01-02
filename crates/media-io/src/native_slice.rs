//! Restricted, fail-closed AVC I_PCM slice decoder. No transform or inter
//! prediction is needed for I_PCM. Only progressive 4:2:0, CAVLC, 8/10-bit IDR.
use crate::{native_nal::{self,Bits},native_parameters::{self,Sequence,AvcPictureTools}};
use douno_core::Result;
#[derive(Debug)]pub struct PcmSlice{pub first_mb:u32,pub macroblocks:u32,pub y:Vec<u16>,pub u:Vec<u16>,pub v:Vec<u16>}
pub fn decode_idr_pcm(nal:&[u8],s:&Sequence,p:&AvcPictureTools,macroblocks:u32)->Result<PcmSlice>{
 if p.cabac||s.chroma!=1||!matches!(s.luma_bits,8|10)||s.luma_bits!=s.chroma_bits||s.avc_order.as_ref().is_none_or(|o|o.separate)||macroblocks==0||macroblocks>65536{return Err("Unsupported PCM slice domain".into());}
 let header=native_parameters::avc_idr_intra_header(nal,s,p)?;
 if header.deblock_idc!=Some(1){return Err("PCM slice requires disabled deblocking".into());}
 let total=(s.coded_width/16).checked_mul(s.coded_height/16).ok_or("Picture macroblock overflow")?;
 if header.identity.first_mb.checked_add(macroblocks).is_none_or(|n|n>total){return Err("PCM slice outside picture".into());}
 let data=native_nal::rbsp(&nal[1..])?;let mut b=Bits::new(&data);
 let mut skip=header.data_bit;while skip>0{let n=skip.min(32);b.read(n as u8)?;skip-=n;}
 let n=macroblocks as usize;
 let mut out=PcmSlice{first_mb:header.identity.first_mb,macroblocks,y:Vec::with_capacity(n*256),u:Vec::with_capacity(n*64),v:Vec::with_capacity(n*64)};
 for _ in 0..n{
  if b.ue()?!=25{return Err("Non-PCM macroblock not admitted".into());}
  while !b.position().is_multiple_of(8){if b.read(1)?!=0{return Err("Invalid I_PCM alignment".into());}}
  for _ in 0..256{out.y.push(b.read(s.luma_bits as u8)? as u16);}
  for _ in 0..64{out.u.push(b.read(s.chroma_bits as u8)? as u16);}
  for _ in 0..64{out.v.push(b.read(s.chroma_bits as u8)? as u16);}
 }
 b.trailing_bits()?;Ok(out)
}
#[cfg(test)]mod tests{
 use super::*;
 use crate::native_parameters::AvcOrder;
 #[test]fn pcm_slice_complete_and_truncated(){
  let s=Sequence{id:0,vps:None,profile:66,level:10,chroma:1,luma_bits:8,chroma_bits:8,coded_width:16,coded_height:16,width:16,height:16,progressive_only:Some(true),vui:None,avc_order:Some(AvcOrder{frame_num_bits:4,poc_type:2,poc_bits:None,delta_always_zero:false,max_refs:1,separate:false})};
  let p=AvcPictureTools{id:0,sps:0,cabac:false,bottom_poc:false,ref_l0:1,ref_l1:1,weighted_pred:false,weighted_bipred:0,init_qp_minus26:0,deblocking:true,redundant:false};
  // first_mb=0, I slice=2, PPS=0, frame_num=0, idr_id=0,
  // IDR reference flags=00, slice_qp_delta=0, disable_deblock_idc=1,
  // mb_type=25, zero alignment.
  let mut bits=String::from("1011100001001010");bits.push_str("000011010");while bits.len()%8!=0{bits.push('0');}
  let mut nal=vec![0x65];for i in (0..bits.len()).step_by(8){nal.push(u8::from_str_radix(&bits[i..i+8],2).unwrap());}
  nal.extend([64;256]);nal.extend([128;64]);nal.extend([129;64]);nal.push(128);
  let q=decode_idr_pcm(&nal,&s,&p,1).unwrap();assert_eq!(q.y,vec![64;256]);assert_eq!(q.u,vec![128;64]);assert_eq!(q.v,vec![129;64]);
  assert!(decode_idr_pcm(&nal[..nal.len()-1],&s,&p,1).is_err());
 }
}
