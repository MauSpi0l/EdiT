//! Trusted local child session. Single outstanding request; mapped bytes borrowed only
//! until callback returns. Full source identity remains checked; no filesystem lease assumed.
use douno_core::Result;
use std::{fs::{self,OpenOptions},io::{Read,Write},path::{Path,PathBuf},process::{Child,ChildStdin,Command,Stdio},sync::{mpsc::{self,Receiver},atomic::{AtomicU64,Ordering,fence}},thread,time::{Duration,Instant}};
use crate::{craft_channel::{self,Batch,BatchView},vfr::Index};
const MAX:usize=64*1024*1024+24+8*8;
static SERIAL:AtomicU64=AtomicU64::new(0);
struct Region{dir:PathBuf,map:Option<memmap2::Mmap>}
impl Region{
 fn new()->Result<Self>{
  let base=std::env::temp_dir();
  let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
  let dir=base.join(format!("edit-craft-{}-{stamp}-{}",std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed)));
  let mut builder=fs::DirBuilder::new();
  #[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
  builder.create(&dir)?;
  let mut r=Self{dir,map:None};
  let mut options=OpenOptions::new();options.read(true).write(true).create_new(true);
  #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
  let file=options.open(r.path())?;file.set_len(MAX as u64)?;
  // SAFETY: fixed-size private file, never resized after mapping. Trusted child writes
  // only after request; sole reader borrows only after response, before next request.
  r.map=Some(unsafe{memmap2::MmapOptions::new().len(MAX).map(&file)?});Ok(r)
 }
 fn path(&self)->PathBuf{self.dir.join("frames.map")}
}
impl Drop for Region{fn drop(&mut self){drop(self.map.take());let _=fs::remove_file(self.path());let _=fs::remove_dir(&self.dir);}}
struct Reply{id:u64,opens:u32,packets:u64,len:usize,data:Vec<u8>}
pub struct Session{child:Child,input:Option<ChildStdin>,rx:Receiver<std::result::Result<Reply,String>>,region:Option<Region>,lease:Option<crate::verified_lease::VerifiedMediaLease>,path:PathBuf,sha:String,index:Index,id:u64,opens:u32,packets:u64,failed:bool}
#[derive(Debug,Clone,Copy)]pub struct Stats{pub decoder_opens:u32,pub packets_decoded:u64,pub request_id:u64,pub ipc_us:u64,pub pipe_payload_bytes:usize,pub mapped_payload_bytes:usize}
#[derive(Debug)]pub struct Receipt{pub batch:Batch,pub decoder_opens:u32,pub packets_decoded:u64,pub request_id:u64}
fn reply(r:&mut impl Read,mapped:bool)->std::io::Result<Reply>{
 let mut h=[0u8;32];r.read_exact(&mut h)?;
 let bad=||std::io::Error::new(std::io::ErrorKind::InvalidData,"invalid persistent reply");
 if &h[..8]!=if mapped{b"EDMS0001"}else{b"EDPS0001"}{return Err(bad())}
 let id=u64::from_le_bytes(h[8..16].try_into().unwrap());let len=u32::from_le_bytes(h[16..20].try_into().unwrap())as usize;
 let opens=u32::from_le_bytes(h[20..24].try_into().unwrap());let packets=u64::from_le_bytes(h[24..32].try_into().unwrap());
 if !(24..=MAX).contains(&len)||id==0||opens==0{return Err(bad())}
 let mut data=Vec::new();if !mapped{data.resize(len,0);r.read_exact(&mut data)?;}
 Ok(Reply{id,opens,packets,len,data})
}
impl Session{
 pub fn open(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{Self::open_mode(path,sha,false,false,cancel)}
 pub fn open_shared(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{Self::open_mode(path,sha,true,false,cancel)}
 /// Opt-in read lease: Windows sharing denial + identity checks, strict hash elsewhere.
 pub fn open_leased(path:&Path,sha:&str,mapped:bool,cancel:&dyn Fn()->bool)->Result<Self>{Self::open_mode(path,sha,mapped,true,cancel)}
 fn open_mode(path:&Path,sha:&str,mapped:bool,leased:bool,cancel:&dyn Fn()->bool)->Result<Self>{
  let path=path.canonicalize()?;
  let lease=if leased{Some(crate::verified_lease::VerifiedMediaLease::open(&path,sha,cancel)?)}else{None};
  let check=||->Result<()>{if let Some(l)=&lease{l.verify(cancel)}else if cancel()||crate::hash(&path)?!=sha{Err("invalid or cancelled source identity".into())}else{Ok(())}};
  check()?;
  let index=crate::temporal_index::inspect(&path,sha,cancel)?;index.validate()?;
  check()?;
  let bin=std::env::var_os("DOUNO_CRAFT_MEDIA").ok_or("DOUNO_CRAFT_MEDIA is required")?;
  if !Path::new(&bin).is_absolute(){return Err("Craft provider path must be absolute".into())}
  let region=if mapped{Some(Region::new()?)}else{None};
  let mut cmd=Command::new(bin);cmd.arg(if mapped{"serve-video-mapped"}else{"serve-video"}).arg(&path);
  if let Some(r)=&region{cmd.arg(r.path());}
  let mut child=cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
  let Some(input)=child.stdin.take()else{let _=child.kill();let _=child.wait();return Err("missing session stdin".into())};
  let Some(mut stdout)=child.stdout.take()else{let _=child.kill();let _=child.wait();return Err("missing session stdout".into())};
  let(tx,rx)=mpsc::sync_channel(1);
  thread::spawn(move||loop{match reply(&mut stdout,mapped){Ok(r)=>{if tx.send(Ok(r)).is_err(){break}},Err(e)=>{let _=tx.send(Err(e.to_string()));break}}});
  Ok(Self{child,input:Some(input),rx,region,lease,path,sha:sha.into(),index,id:0,opens:0,packets:0,failed:false})
 }
 pub fn index(&self)->&Index{&self.index}
 pub fn is_shared(&self)->bool{self.region.is_some()}
 fn stop(&mut self){self.failed=true;drop(self.input.take());let _=self.child.kill();let _=self.child.wait();drop(self.region.take());drop(self.lease.take());}
 fn verify_source(&self,cancel:&dyn Fn()->bool)->Result<()>{if let Some(l)=&self.lease{l.verify(cancel)}else if cancel()||crate::hash(&self.path)?!=self.sha{Err("stale or cancelled source".into())}else{Ok(())}}
 fn request(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<(Reply,Stats)>{
  if self.failed{return Err("session closed".into())}
  if !(1..=8).contains(&count)||start.checked_add(count).is_none_or(|n|n>self.index.pts.len()){return Err("invalid persistent frame request".into())}
  self.verify_source(cancel)?;
  let began=Instant::now();self.id=self.id.checked_add(1).ok_or("request id overflow")?;
  let mut req=[0u8;16];req[..8].copy_from_slice(&self.id.to_le_bytes());req[8..12].copy_from_slice(&u32::try_from(start)?.to_le_bytes());req[12..].copy_from_slice(&u32::try_from(count)?.to_le_bytes());
  self.input.as_mut().ok_or("session input closed")?.write_all(&req)?;
  let r=loop{
   if cancel()||began.elapsed()>Duration::from_secs(30){return Err("persistent request cancelled or timed out".into())}
   match self.rx.recv_timeout(Duration::from_millis(20)){Ok(Ok(r))=>break r,Ok(Err(e))=>return Err(e.into()),Err(mpsc::RecvTimeoutError::Disconnected)=>return Err("session disconnected".into()),Err(mpsc::RecvTimeoutError::Timeout)=>{}}
  };
  if r.id!=self.id||r.opens<self.opens||r.packets<self.packets{return Err("persistent reply identity/counter mismatch".into())}
  fence(Ordering::Acquire);
  self.opens=r.opens;self.packets=r.packets;
  let stats=Stats{decoder_opens:r.opens,packets_decoded:r.packets,request_id:r.id,ipc_us:began.elapsed().as_micros().min(u64::MAX as u128)as u64,pipe_payload_bytes:if self.region.is_none(){r.len}else{0},mapped_payload_bytes:if self.region.is_some(){r.len}else{0}};
  Ok((r,stats))
 }
 fn with_inner<T>(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool,consume:impl for<'a> FnOnce(BatchView<'a>,Stats)->Result<T>)->Result<T>{
  let (r,stats)=self.request(start,count,cancel)?;
  let data=if let Some(region)=&self.region{region.map.as_ref().ok_or("mapping closed")?.get(..r.len).ok_or("shared payload out of bounds")?}else{&r.data};
  let view=craft_channel::parse_video_view_validated(data,&self.index,start,count)?;
  // The higher-ranked callback cannot return a borrowed view; no next request
  // is possible through this &mut session while the consumer holds the region.
  let value=consume(view,stats)?;
  self.verify_source(cancel)?;
  Ok(value)
 }
 pub fn with_batch<T>(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool,consume:impl for<'a> FnOnce(BatchView<'a>,Stats)->Result<T>)->Result<T>{
  let r=self.with_inner(start,count,cancel,consume);if r.is_err(){self.stop()}r
 }
 pub fn batch(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<Receipt>{
  self.with_batch(start,count,cancel,|view,s|{let mut batch=view.to_owned();batch.ipc_us=s.ipc_us;Ok(Receipt{batch,decoder_opens:s.decoder_opens,packets_decoded:s.packets_decoded,request_id:s.request_id})})
 }
}
impl Drop for Session{fn drop(&mut self){self.stop()}}
#[cfg(test)]mod tests{use super::*;
 #[test]fn malformed_reply_rejected_before_payload(){let mut h=[0u8;32];h[..8].copy_from_slice(b"EDPS0001");h[8..16].copy_from_slice(&1u64.to_le_bytes());h[16..20].copy_from_slice(&u32::MAX.to_le_bytes());h[20..24].copy_from_slice(&1u32.to_le_bytes());assert!(reply(&mut &h[..],false).is_err());assert!(reply(&mut &h[..],true).is_err());}
 #[test]fn mapped_reply_has_no_pixel_pipe_payload(){let mut h=[0u8;32];h[..8].copy_from_slice(b"EDMS0001");h[8..16].copy_from_slice(&1u64.to_le_bytes());h[16..20].copy_from_slice(&4096u32.to_le_bytes());h[20..24].copy_from_slice(&1u32.to_le_bytes());let r=reply(&mut &h[..],true).unwrap();assert_eq!(r.len,4096);assert!(r.data.is_empty());assert!(reply(&mut &h[..],false).is_err());}
 #[test]fn region_lifetime_cleanup(){let r=Region::new().unwrap();let p=r.dir.clone();assert_eq!(r.map.as_ref().unwrap().len(),MAX);drop(r);assert!(!p.exists());}
}
