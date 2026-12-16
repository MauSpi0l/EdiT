//! Original ISO BMFF track metadata parser. Unfragmented files, bounded metadata.
//! Sample ordinals are decode order, not presentation order; unit-rate edit-list mapping.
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
 pub physical:PhysicalIndex,pub movie_timescale:u32,pub edits:Vec<EditSegment>,
}
fn table(x:&[u8],stride:usize)->Result<usize>{
 let n=u32at(x,4)? as usize;
 if n>1_000_000||x.len()!=8+n*stride{return Err("Invalid sample table".into());}Ok(n)
}
fn parse(x:&[u8],movie_timescale:u32,mdat:&[(u64,u64)])->Result<Track>{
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
 let physical=physical_index(&st,samples,mdat)?;
 let edits=edit_list(&t)?;
 // Only self-contained media references are admitted.
 let dinf=boxes(one(&minf,b"dinf")?)?;let dref=one(&dinf,b"dref")?;
 let refs=boxes(dref.get(8..).ok_or("Short dref")?)?;
 let reference=u16at(e,6)? as usize;
 if reference==0||u32at(dref,4)? as usize!=refs.len(){return Err("Invalid data reference".into());}
 let (kind,data)=refs.get(reference-1).ok_or("Missing data reference")?;
 if kind!=b"url "||u32at(data,0)?!=1{return Err("External media reference unsupported".into());}
 Ok(Track{handler,codec,timescale,duration,width,height,channels,sample_rate,sample_bits,color,mastering_display,content_light,codec_config,decode_runs,composition_runs,sync_samples,samples,has_edit_list:t.iter().any(|(k,_)|k==b"edts"),physical,movie_timescale,edits})
}
pub fn inspect(path:&Path)->Result<Vec<Track>>{
 let mut f=std::fs::File::open(path)?;let end=f.metadata()?.len();let mut p=0;let mut movie=None;let mut count=0;let mut mdat=Vec::new();
 while p<end{
  count+=1;if count>65536||end-p<8{return Err("Top-level box budget".into());}
  f.seek(SeekFrom::Start(p))?;let mut h=[0;8];f.read_exact(&mut h)?;
  let s=u32at(&h,0)?;let(n,head)=match s{0=>(end-p,8),1=>{let mut e=[0;8];f.read_exact(&mut e)?;(u64::from_be_bytes(e),16)},_=>(u64::from(s),8)};
  if n<head||n>end-p{return Err("Invalid top-level extent".into());}
  if &h[4..]==b"moof"{return Err("Fragmented movie unsupported".into());}
  if &h[4..]==b"mdat"{mdat.push((p+head,p+n));}
  if &h[4..]==b"moov"{if movie.is_some()||n-head>LIMIT as u64{return Err("Movie metadata budget".into());}let mut m=vec![0;(n-head)as usize];f.read_exact(&mut m)?;movie=Some(m);}
  p+=n;
 }
 let movie=movie.ok_or("Missing movie metadata")?;let atoms=boxes(&movie)?;
 if atoms.iter().any(|(k,_)|k==b"mvex"){return Err("Fragmented movie unsupported".into());}
 let mvhd=one(&atoms,b"mvhd")?;
 let movie_timescale=match mvhd.first(){Some(0)=>u32at(mvhd,12)?,Some(1)=>u32at(mvhd,20)?,_=>return Err("Unknown mvhd version".into())};
 if movie_timescale==0||mdat.is_empty(){return Err("Missing movie timescale or media data".into());}
 let mut tracks=Vec::new();for (_,b) in atoms.iter().filter(|(k,_)|k==b"trak"){if tracks.len()==32{return Err("Track budget".into());}tracks.push(parse(b,movie_timescale,&mdat)?);}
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

#[derive(Debug)]pub struct Chunk{pub first_sample:u64,pub count:u32,pub offset:u64}
#[derive(Debug)]pub struct PhysicalIndex{pub chunks:Vec<Chunk>,pub fixed_size:u32,pub sizes:Vec<u32>}
impl PhysicalIndex{
 pub fn sample(&self,ordinal:u64)->Result<(u64,u32)>{
  let i=self.chunks.partition_point(|c|c.first_sample<=ordinal).checked_sub(1).ok_or("Missing chunk")?;
  let c=&self.chunks[i];let local=ordinal-c.first_sample;
  if local>=u64::from(c.count){return Err("Sample outside chunk".into());}
  let (delta,size)=if self.fixed_size!=0{(local*u64::from(self.fixed_size),self.fixed_size)}else{
   let a=usize::try_from(c.first_sample)?;let b=usize::try_from(ordinal)?;
   (self.sizes.get(a..b).ok_or("Missing sample sizes")?.iter().map(|v|u64::from(*v)).sum::<u64>(),*self.sizes.get(b).ok_or("Missing sample size")?)
  };
  Ok((c.offset.checked_add(delta).ok_or("Sample offset overflow")?,size))
 }
}
fn physical_index(st:&[Atom<'_>],samples:u64,mdat:&[(u64,u64)])->Result<PhysicalIndex>{
 let z=one(st,b"stsz")?;let fixed_size=u32at(z,4)?;let count=u32at(z,8)? as usize;
 if count as u64!=samples||count>4_000_000||count==0{return Err("Sample size count mismatch or budget".into());}
 let mut sizes=Vec::new();
 if fixed_size==0{
  if z.len()!=12+4*count{return Err("Invalid stsz".into());}
  for i in 0..count{sizes.push(u32at(z,12+4*i)?);}
 }else if z.len()!=12{return Err("Invalid constant stsz".into());}
 let wide=st.iter().any(|(k,_)|k==b"co64");
 if wide&&st.iter().any(|(k,_)|k==b"stco"){return Err("Conflicting offset tables".into());}
 let offsets=one(st,if wide{b"co64"}else{b"stco"})?;
 let stride=if wide{8}else{4};let n=table(offsets,stride)?;
 let sc=one(st,b"stsc")?;let mut runs=Vec::new();
 for i in 0..table(sc,12)?{
  let first=u32at(sc,8+12*i)?;let per=u32at(sc,12+12*i)?;
  if first==0||first as usize>n||per==0||u32at(sc,16+12*i)?!=1||runs.last().is_some_and(|(p,_)|*p>=first){return Err("Invalid chunk run".into());}
  runs.push((first,per));
 }
 if runs.first().map(|r|r.0)!=Some(1){return Err("Missing first chunk".into());}
 let mut chunks=Vec::with_capacity(n);let mut ordinal=0u64;let mut run=0;
 for i in 0..n{
  if run+1<runs.len()&&runs[run+1].0 as usize==i+1{run+=1;}
  let per=runs[run].1;let next=ordinal.checked_add(u64::from(per)).ok_or("Chunk count overflow")?;
  if next>samples{return Err("Chunk exceeds sample count".into());}
  let offset=if wide{u64::from_be_bytes(offsets[8+i*8..16+i*8].try_into()?)}else{u64::from(u32at(offsets,8+i*4)?)};
  let bytes=if fixed_size!=0{u64::from(fixed_size)*u64::from(per)}else{sizes[ordinal as usize..next as usize].iter().map(|v|u64::from(*v)).sum()};
  let end=offset.checked_add(bytes).ok_or("Chunk extent overflow")?;
  if bytes==0||!mdat.get(mdat.partition_point(|&(a,_)|a<=offset).saturating_sub(1)).is_some_and(|&(a,b)|offset>=a&&end<=b){return Err("Chunk outside local media data".into());}
  chunks.push(Chunk{first_sample:ordinal,count:per,offset});ordinal=next;
 }
 if ordinal!=samples{return Err("Incomplete sample coverage".into());}
 Ok(PhysicalIndex{chunks,fixed_size,sizes})
}
#[derive(Debug,PartialEq,Eq)]pub struct EditSegment{pub movie_duration:u64,pub media_start:Option<i64>}
fn edit_list(t:&[Atom<'_>])->Result<Vec<EditSegment>>{
 if !t.iter().any(|(k,_)|k==b"edts"){return Ok(Vec::new());}
 let e=boxes(one(t,b"edts")?)?;let a=one(&e,b"elst")?;
 let version=*a.first().ok_or("Short edit list")?;let stride=match version{0=>12,1=>20,_=>return Err("Unknown edit list version".into())};
 let n=table(a,stride)?;if n==0||n>4096{return Err("Edit list budget".into());}
 let mut out=Vec::with_capacity(n);
 for i in 0..n{
  let p=8+i*stride;
  let (duration,start,rate)=if version==0{(u64::from(u32at(a,p)?),i64::from(u32at(a,p+4)? as i32),u32at(a,p+8)?)}else{(u64::from_be_bytes(a[p..p+8].try_into()?),i64::from_be_bytes(a[p+8..p+16].try_into()?),u32at(a,p+16)?)};
  if duration==0||start< -1||rate!=0x00010000{return Err("Unsupported non-unit or invalid edit".into());}
  out.push(EditSegment{movie_duration:duration,media_start:if start==-1{None}else{Some(start)}});
 }Ok(out)
}
/// Map integer movie ticks to exact rational media ticks. None is a declared empty edit.
/// Outside the edited timeline is an error, not a fabricated frame.
pub fn map_edit(edits:&[EditSegment],movie_scale:u32,media_scale:u32,tick:u64)->Result<Option<(i128,u32)>>{
 if movie_scale==0||media_scale==0{return Err("Invalid edit timescale".into());}
 let mut left=tick;
 if edits.is_empty(){return Ok(Some((i128::from(tick)*i128::from(media_scale),movie_scale)));}
 for e in edits{
  if left<e.movie_duration{return Ok(e.media_start.map(|s|(i128::from(s)*i128::from(movie_scale)+i128::from(left)*i128::from(media_scale),movie_scale)));}
  left-=e.movie_duration;
 }
 Err("Outside edited timeline".into())
}
impl Track{
 pub fn movie_to_media(&self,tick:u64)->Result<Option<(i128,u32)>>{
  let mapped=map_edit(&self.edits,self.movie_timescale,self.timescale,tick)?;
  if let Some((n,d))=mapped{if n<0||n>=i128::from(self.duration)*i128::from(d){return Err("Outside media duration".into());}}
  Ok(mapped)
 }
}
#[test]fn physical_and_edit_contract(){
 let idx=PhysicalIndex{chunks:vec![Chunk{first_sample:0,count:2,offset:100},Chunk{first_sample:2,count:1,offset:1000}],fixed_size:0,sizes:vec![10,20,30]};
 assert_eq!(idx.sample(1).unwrap(),(110,20));assert_eq!(idx.sample(2).unwrap(),(1000,30));assert!(idx.sample(3).is_err());
 let e=[EditSegment{movie_duration:100,media_start:None},EditSegment{movie_duration:900,media_start:Some(2400)}];
 assert_eq!(map_edit(&e,1000,48000,99).unwrap(),None);
 assert_eq!(map_edit(&e,1000,48000,101).unwrap(),Some((2448000,1000)));
 assert!(map_edit(&e,1000,48000,1000).is_err());
}

/// Persistent compressed sample session. Keeps the existing lease and parsed
/// index instead of re-opening and parsing the container for every picture.
pub struct AccessSession{
 path:std::path::PathBuf,lease:crate::verified_lease::VerifiedMediaLease,
 file:std::fs::File,tracks:Vec<Track>,
}
impl AccessSession{
 pub fn open(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{
  let path=path.canonicalize()?;
  let lease=crate::verified_lease::VerifiedMediaLease::open(&path,sha,cancel)?;
  let tracks=inspect(&path)?;let file=std::fs::File::open(&path)?;
  lease.verify(cancel)?;Ok(Self{path,lease,file,tracks})
 }
 pub fn read(&mut self,track:usize,ordinal:u64,cancel:&dyn Fn()->bool)->Result<Vec<u8>>{
  let t=self.tracks.get(track).ok_or("Invalid track index")?;
  let(offset,size)=t.physical.sample(ordinal)?;
  if size==0||size>64*1024*1024||cancel(){return Err("Access unit outside budget or cancelled".into());}
  // Non-Windows or unprotected sources retain strict content verification.
  self.lease.verify(cancel)?;
  self.file.seek(SeekFrom::Start(offset))?;
  let mut data=vec![0;size as usize];
  for part in data.chunks_mut(65536){if cancel(){return Err("Access unit cancelled".into());}self.file.read_exact(part)?;}
  if let Some(config)=t.decoder_config()?{
   let codec=if matches!(&t.codec,b"avc1"|b"avc3"){crate::native_nal::Codec::Avc}else{crate::native_nal::Codec::Hevc};
   crate::native_nal::length_prefixed(codec,&data,config.length_width)?;
  }
  self.lease.verify(cancel)?;Ok(data)
 }
 pub fn path(&self)->&Path{&self.path}
 pub fn tracks(&self)->&[Track]{&self.tracks}
}
pub fn read_access_unit(path:&Path,sha:&str,track:usize,ordinal:u64,cancel:&dyn Fn()->bool)->Result<Vec<u8>>{
 AccessSession::open(path,sha,cancel)?.read(track,ordinal,cancel)
}

/// Interpretation of admitted track configuration; never substitute defaults
/// for an unsupported configuration or missing codec parameter.
impl Track{
 pub fn parameter_bank(&self)->Result<Option<crate::native_parameters::ParameterBank>>{
  let codec=match &self.codec{b"avc1"|b"avc3"=>crate::native_nal::Codec::Avc,b"hvc1"|b"hev1"=>crate::native_nal::Codec::Hevc,_=>return Ok(None)};
  let config=self.decoder_config()?.ok_or("Missing video decoder configuration")?;
  Ok(Some(crate::native_parameters::ParameterBank::from_config(codec,&config)?))
 }
 pub fn aac_configuration(&self)->Result<Option<crate::native_parameters::AacConfig>>{
  if &self.codec!=b"mp4a"{return Ok(None);}
  let x=self.codec_config.as_ref().ok_or("Missing AAC ES descriptor")?;
  Ok(Some(crate::native_parameters::aac_esds(x)?))
 }
 pub fn mastering_metadata(&self)->Result<Option<crate::native_parameters::MasteringDisplay>>{
  self.mastering_display.as_ref().map(crate::native_parameters::mastering_display).transpose()
 }
}
