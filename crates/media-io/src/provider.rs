//! Provider contract for exact indexed frames. No process or network in NativeY4m.
//! Progressive limited-range Rec.709 explicitly assumed; base
//! 8-bit centered 4:2:0 plus the declared extended profile
//! (4:2:2 / 10-bit) conformed to canonical frames by
//! `native::Y4m` — this reader only ever sees canonical planes.
use crate::{native::{PerfilY4m,Y4m},vfr::Index};
use douno_core::Result;
use std::{path::Path,fs::File,io::{BufRead,BufReader}};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Kind{External,NativeY4m}
impl Kind{pub fn label(self)->&'static str{match self{Self::External=>"ffmpeg",Self::NativeY4m=>"native_y4m_709_v1"}}}
/// Strict subset: a declared native profile (base or extended)
/// and explicit agreement to the SDR assumption.
pub fn native_header(path:&Path)->Result<()>{
 let mut r=BufReader::new(File::open(path)?);let mut b=Vec::new();
 use std::io::Read;
 (&mut r).take(1024).read_until(b'\n',&mut b)?;
 if !b.ends_with(b"\n"){return Err("Invalid Y4M header".into())}
 let h=std::str::from_utf8(&b)?;
 if !h.starts_with("YUV4MPEG2 ")||!h.split_whitespace().any(|t|PerfilY4m::TODOS_ENTRADA.iter().any(|p|p.etiqueta()==t)||t=="C420"){return Err("Native decode requires a declared Y4M profile (C420/C422/C444/mono, 8/10/12/14/16-bit)".into())}
 // Do not reinterpret full range, unknown color extensions or other chroma siting.
 let mut tags=std::collections::BTreeSet::new();
 for t in h.split_whitespace().skip(1){
  let k=t.as_bytes()[0];if !matches!(k,b'W'|b'H'|b'F'|b'I'|b'A'|b'C'|b'X')||!tags.insert(k){return Err("Unsupported or repeated Y4M header tag".into())}
  if t.starts_with('X')&&!matches!(t,"XCOLORRANGE=LIMITED"|"XCOLORRANGE=FULL"){return Err(format!("Unsupported Y4M extension {t}").into())}
  if t.starts_with('C')&&t!="C420"&&!PerfilY4m::TODOS_ENTRADA.iter().any(|p|p.etiqueta()==t){return Err("Conflicting Y4M chroma".into())}
 }
 Ok(())
}
pub fn inspect(path:&Path)->Result<(Index,usize,usize)>{
 native_header(path)?;let v=Y4m::open_strict(path)?;
 let num:u32=v.fps_den.try_into()?;let den:u32=v.fps_num.try_into()?;
 let n=v.frame_count();if n>216000{return Err("Native presentation index frame limit".into())}
 let idx=Index{version:1,source:String::new(),width:2,height:2,num,den,pts:(0..n as i64).collect(),key_ordinals:(0..n).collect(),end:n as i64,rgb_hash:String::new(),transfer:"bt709".into(),primaries:"bt709".into(),matrix:"bt709".into(),range:"tv".into()};
 idx.validate()?;Ok((idx,v.width,v.height))
}
pub struct NativeReader{video:Y4m,planes:Vec<u8>}
impl NativeReader{
 pub fn open(path:&Path)->Result<Self>{native_header(path)?;Ok(Self{video:Y4m::open_strict(path)?,planes:Vec::new()})}
 pub fn read(&mut self,ordinal:usize,w:usize,h:usize,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{
  let (sw,sh)=(self.video.width,self.video.height);
  if w==0||h==0||w>sw||h>sh{return Err("Invalid native output geometry".into())}
  if cancel(){return Err("Native decode cancelled".into())}self.video.read_ordinal(ordinal,&mut self.planes)?;
  let n=sw*sh;let (y,uv)=self.planes.split_at(n);let(u,v)=uv.split_at(n/4);
  let sample=|p:&[u8],pw:usize,ph:usize,x:f64,y:f64|{
   let x=x.clamp(0.,(pw-1)as f64);let y=y.clamp(0.,(ph-1)as f64);
   let a=x.floor()as usize;let b=y.floor()as usize;let c=(a+1).min(pw-1);let d=(b+1).min(ph-1);
   let fx=x-a as f64;let fy=y-b as f64;
   (p[b*pw+a]as f64*(1.-fx)+p[b*pw+c]as f64*fx)*(1.-fy)+(p[d*pw+a]as f64*(1.-fx)+p[d*pw+c]as f64*fx)*fy
  };
  out.resize(w.checked_mul(h).and_then(|n|n.checked_mul(8)).ok_or("Native geometry overflow")?,0);
  for row in 0..h{if cancel(){return Err("Native decode cancelled".into())}let sy=(row as f64+0.5)*sh as f64/h as f64-0.5;
   for col in 0..w{let sx=(col as f64+0.5)*sw as f64/w as f64-0.5;
    let l=(sample(y,sw,sh,sx,sy)-16.)/219.;
    let cb=(sample(u,sw/2,sh/2,sx*0.5-0.25,sy*0.5-0.25)-128.)/224.;
    let cr=(sample(v,sw/2,sh/2,sx*0.5-0.25,sy*0.5-0.25)-128.)/224.;
    let rgb=[l+1.5748*cr,l-0.187324*cb-0.468124*cr,l+1.8556*cb];
    let i=(row*w+col)*8;
    for (c,val) in rgb.into_iter().chain(std::iter::once(1.)).enumerate(){out[i+2*c..i+2*c+2].copy_from_slice(&((val.clamp(0.,1.)*65535.).round()as u16).to_le_bytes());}
   }
  }Ok(())
 }
}
pub fn sample_ordinal(index:&Index,sample:u64)->Result<usize>{index.ordinal(sample)}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn exact_frames_and_color(){
  let p=std::env::temp_dir().join(format!("native-provider-{}-{}.y4m",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  let mut b=b"YUV4MPEG2 W2 H2 F30000:1001 Ip A1:1 C420jpeg XCOLORRANGE=LIMITED\nFRAME\n".to_vec();
  b.extend([16,16,16,16,128,128]);b.extend(b"FRAME\n");b.extend([235,235,235,235,128,128]);
  std::fs::write(&p,b).unwrap();let(i,w,h)=inspect(&p).unwrap();assert_eq!((w,h,i.num,i.den),(2,2,1001,30000));assert_eq!(i.ordinal(1601).unwrap(),0);assert_eq!(i.ordinal(1602).unwrap(),1);
  let mut reader=NativeReader::open(&p).unwrap();let mut raw=vec![];reader.read(1,2,2,&mut raw,&||false).unwrap();assert!(raw.iter().all(|x|*x==255));reader.read(0,1,1,&mut raw,&||false).unwrap();assert_eq!(raw,[0,0,0,0,0,0,255,255]);assert!(reader.read(2,2,2,&mut raw,&||false).is_err());assert!(reader.read(0,2,2,&mut raw,&||true).is_err());drop(reader);std::fs::remove_file(p).unwrap();
 }
}
