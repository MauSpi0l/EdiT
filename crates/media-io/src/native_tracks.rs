//! Original ISO BMFF track metadata parser. Unfragmented files, bounded metadata.
//! Sample ordinals are decode order, not presentation order; no edit-list mapping.
use douno_core::Result;
use std::{io::{Read,Seek,SeekFrom},path::Path};
const LIMIT:usize=16*1024*1024;
type Atom<'a>=([u8;4],&'a [u8]);
fn u32at(x:&[u8],p:usize)->Result<u32>{Ok(u32::from_be_bytes(x.get(p..p+4).ok_or("Short field")?.try_into()?))}
fn u16at(x:&[u8],p:usize)->Result<u16>{Ok(u16::from_be_bytes(x.get(p..p+2).ok_or("Short field")?.try_into()?))}
fn boxes(mut x:&[u8])->Result<Vec<Atom<'_>>>{
 let mut v=Vec::new();
 while !x.is_empty(){
  if x.len()<8||v.len()>=65536{return Err("Invalid box list".into());}
  let k=x[4..8].try_into()?;let s=u32at(x,0)?;let (n,h)=match s{0=>(x.len(),8),1=>(usize::try_from(u64::from_be_bytes(x.get(8..16).ok_or("Short extended box")?.try_into()?))?,16),_=>(s as usize,8)};
  if n<h||n>x.len(){return Err("Invalid box extent".into());}
  v.push((k,&x[h..n]));x=&x[n..];
 }Ok(v)
}
fn one<'a>(v:&[Atom<'a>],k:&[u8;4])->Result<&'a [u8]>{
 let mut it=v.iter().filter(|(t,_)|t==k);let x=it.next().ok_or("Missing box")?.1;
 if it.next().is_some(){return Err("Duplicate box".into());}Ok(x)
}
#[derive(Debug,PartialEq,Eq)]
pub struct Color{pub primaries:u16,pub transfer:u16,pub matrix:u16,pub full_range:Option<bool>}
#[derive(Debug)]
pub struct Track{
 pub handler:[u8;4],pub codec:[u8;4],pub timescale:u32,pub duration:u64,
 pub width:Option<u16>,pub height:Option<u16>,pub channels:Option<u16>,pub sample_rate:Option<u32>,pub sample_bits:Option<u16>,
 pub color:Option<Color>,pub mastering_display:Option<[u8;24]>,pub content_light:Option<[u8;4]>,
 pub codec_config:Option<Vec<u8>>,pub decode_runs:Vec<(u32,u32)>,pub composition_runs:Vec<(u32,i64)>,pub sync_samples:Option<Vec<u32>>,pub samples:u64,pub has_edit_list:bool,
}
fn table(x:&[u8],stride:usize)->Result<usize>{
 let n=u32at(x,4)? as usize;
 if n>1_000_000||x.len()!=8+n*stride{return Err("Invalid sample table".into());}Ok(n)
}
fn parse(x:&[u8])->Result<Track>{
 let t=boxes(x)?;let m=boxes(one(&t,b"mdia")?)?;let d=one(&m,b"mdhd")?;
 let (timescale,duration)=match d.first(){Some(0)=>(u32at(d,12)?,u32at(d,16)? as u64),Some(1)=>(u32at(d,20)?,u64::from_be_bytes(d.get(24..32).ok_or("Short duration")?.try_into()?)),_=>return Err("Unknown mdhd version".into())};
 if timescale==0{return Err("Zero timescale".into());}
 let handler:[u8;4]=one(&m,b"hdlr")?.get(8..12).ok_or("Short handler")?.try_into()?;
 let minf=boxes(one(&m,b"minf")?)?;let st=boxes(one(&minf,b"stbl")?)?;
 let sd=one(&st,b"stsd")?;if u32at(sd,4)?!=1{return Err("Multiple sample descriptions unsupported".into());}
 let entries=boxes(sd.get(8..).ok_or("Short stsd")?)?;if entries.len()!=1{return Err("Sample description mismatch".into());}
 let (codec,e)=entries[0];
 let (mut width,mut height,mut channels,mut sample_rate,mut sample_bits)=(None,None,None,None,None);
 let children=if &handler==b"vide"{width=Some(u16at(e,24)?);height=Some(u16at(e,26)?);boxes(e.get(78..).ok_or("Short visual entry")?)?}
 else if &handler==b"soun"{if u16at(e,8)?!=0{return Err("Extended audio sample entry unsupported".into());}channels=Some(u16at(e,16)?);sample_bits=Some(u16at(e,18)?);sample_rate=Some(u32at(e,24)?>>16);boxes(e.get(28..).ok_or("Short audio entry")?)?}
 else{Vec::new()};
 let(mut color,mut mastering_display,mut content_light,mut codec_config)=(None,None,None,None);
 for (k,b) in children{
  match &k{
   b"colr" if b.starts_with(b"nclx")||b.starts_with(b"nclc")=>{color=Some(Color{primaries:u16at(b,4)?,transfer:u16at(b,6)?,matrix:u16at(b,8)?,full_range:if b.starts_with(b"nclx"){Some(*b.get(10).ok_or("Short nclx")?&128!=0)}else{None}});}
   b"mdcv"=>{mastering_display=Some(b.try_into()?);}
   b"clli"=>{content_light=Some(b.try_into()?);}
   b"avcC"|b"hvcC"|b"esds"|b"dOps"=>{if b.len()>65536||codec_config.is_some(){return Err("Invalid codec configuration".into());}codec_config=Some(b.to_vec());}
   _=>{}
  }
 }
 let a=one(&st,b"stts")?;let mut decode_runs=Vec::new();let mut samples=0u64;
 for i in 0..table(a,8)?{let n=u32at(a,8+8*i)?;let d=u32at(a,12+8*i)?;if n==0||d==0{return Err("Zero timing run".into());}samples+=u64::from(n);decode_runs.push((n,d));}
 let mut composition_runs=Vec::new();if st.iter().any(|(k,_)|k==b"ctts"){
  let a=one(&st,b"ctts")?;let version=*a.first().ok_or("Short ctts")?;if version>1{return Err("Unknown ctts version".into());}
  let mut count=0u64;for i in 0..table(a,8)?{let n=u32at(a,8+8*i)?;let d=u32at(a,12+8*i)?;if n==0{return Err("Zero composition run".into());}count+=u64::from(n);composition_runs.push((n,if version==1{d as i32 as i64}else{d as i64}));}
  if count!=samples{return Err("Composition count mismatch".into());}
 }
 let sync_samples=if st.iter().any(|(k,_)|k==b"stss"){let a=one(&st,b"stss")?;let mut v=Vec::new();for i in 0..table(a,4)?{let n=u32at(a,8+4*i)?;if n==0||u64::from(n)>samples||v.last().is_some_and(|p|*p>=n){return Err("Invalid sync ordinal".into());}v.push(n);}Some(v)}else{None};
 Ok(Track{handler,codec,timescale,duration,width,height,channels,sample_rate,sample_bits,color,mastering_display,content_light,codec_config,decode_runs,composition_runs,sync_samples,samples,has_edit_list:t.iter().any(|(k,_)|k==b"edts")})
}
pub fn inspect(path:&Path)->Result<Vec<Track>>{
 let mut f=std::fs::File::open(path)?;let end=f.metadata()?.len();let mut p=0;let mut movie=None;let mut count=0;
 while p<end{
  count+=1;if count>65536||end-p<8{return Err("Top-level box budget".into());}
  f.seek(SeekFrom::Start(p))?;let mut h=[0;8];f.read_exact(&mut h)?;
  let s=u32at(&h,0)?;let(n,head)=match s{0=>(end-p,8),1=>{let mut e=[0;8];f.read_exact(&mut e)?;(u64::from_be_bytes(e),16)},_=>(u64::from(s),8)};
  if n<head||n>end-p{return Err("Invalid top-level extent".into());}
  if &h[4..]==b"moof"{return Err("Fragmented movie unsupported".into());}
  if &h[4..]==b"moov"{if movie.is_some()||n-head>LIMIT as u64{return Err("Movie metadata budget".into());}let mut m=vec![0;(n-head)as usize];f.read_exact(&mut m)?;movie=Some(m);}
  p+=n;
 }
 let movie=movie.ok_or("Missing movie metadata")?;let atoms=boxes(&movie)?;
 if atoms.iter().any(|(k,_)|k==b"mvex"){return Err("Fragmented movie unsupported".into());}
 let mut tracks=Vec::new();for (_,b) in atoms.iter().filter(|(k,_)|k==b"trak"){if tracks.len()==32{return Err("Track budget".into());}tracks.push(parse(b)?);}
 if tracks.is_empty(){return Err("No tracks".into());}Ok(tracks)
}
#[cfg(test)]mod tests{use super::*;#[test]fn rejects_bad_boxes(){assert!(boxes(&[0,0,0,4,b'm',b'o',b'o',b'v']).is_err());assert!(table(&[0;8],8).is_ok());assert!(table(&[0,0,0,0,0,0,0,1],8).is_err());}}

/// Timestamp in the track's own timescale. Ordinal is zero-based decode order.
#[derive(Debug,PartialEq,Eq)]
pub struct SampleTime{pub dts:u64,pub pts:i128,pub duration:u32,pub sync:bool}
impl Track{
 pub fn sample_time(&self,ordinal:u64)->Result<SampleTime>{
  if ordinal>=self.samples{return Err("Sample outside track".into());}
  let(mut left,mut dts)=(ordinal,0u64);let mut duration=None;
  for &(n,d) in &self.decode_runs{
   let take=left.min(u64::from(n));
   dts=dts.checked_add(take.checked_mul(u64::from(d)).ok_or("DTS overflow")?).ok_or("DTS overflow")?;
   if left<u64::from(n){duration=Some(d);break;}left-=u64::from(n);
  }
  let duration=duration.ok_or("Incomplete decode table")?;
  let mut offset=0i64;let mut left=ordinal;
  for &(n,d) in &self.composition_runs{if left<u64::from(n){offset=d;break;}left-=u64::from(n);}
  let sync=match &self.sync_samples{None=>true,Some(v)=>u32::try_from(ordinal+1).ok().is_some_and(|n|v.binary_search(&n).is_ok())};
  Ok(SampleTime{dts,pts:i128::from(dts)+i128::from(offset),duration,sync})
 }
 pub fn decoder_config(&self)->Result<Option<crate::native_nal::Config<'_>>>{
  use crate::native_nal::{Codec,configuration};
  let codec=match &self.codec{b"avc1"|b"avc3"=>Codec::Avc,b"hvc1"|b"hev1"=>Codec::Hevc,_=>return Ok(None)};
  self.codec_config.as_ref().map(|x|configuration(codec,x)).transpose()
 }
}
