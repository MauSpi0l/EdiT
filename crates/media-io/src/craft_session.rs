//! Persistent local process, independent Rust toolchain and checked wire protocol.
//! Strict source hashing before and after each batch; no OS file lease is claimed.
use douno_core::Result;
use std::{io::{Read,Write},path::{Path,PathBuf},process::{Child,ChildStdin,Command,Stdio},sync::mpsc::{self,Receiver},thread,time::{Duration,Instant}};
use crate::{craft_channel::{self,Batch},vfr::Index};
const MAX:usize=64*1024*1024+24+8*8;
struct Reply{id:u64,opens:u32,packets:u64,data:Vec<u8>}
pub struct Session{child:Child,input:Option<ChildStdin>,rx:Receiver<std::result::Result<Reply,String>>,path:PathBuf,sha:String,index:Index,id:u64,opens:u32,packets:u64,failed:bool}
#[derive(Debug)]pub struct Receipt{pub batch:Batch,pub decoder_opens:u32,pub packets_decoded:u64,pub request_id:u64}
fn reply(r:&mut impl Read)->std::io::Result<Reply>{
 let mut h=[0u8;32];r.read_exact(&mut h)?;
 let bad=||std::io::Error::new(std::io::ErrorKind::InvalidData,"invalid persistent reply");
 if &h[..8]!=b"EDPS0001"{return Err(bad())}
 let id=u64::from_le_bytes(h[8..16].try_into().unwrap());let n=u32::from_le_bytes(h[16..20].try_into().unwrap())as usize;
 let opens=u32::from_le_bytes(h[20..24].try_into().unwrap());let packets=u64::from_le_bytes(h[24..32].try_into().unwrap());
 if !(24..=MAX).contains(&n)||id==0||opens==0{return Err(bad())}
 let mut data=vec![0;n];r.read_exact(&mut data)?;Ok(Reply{id,opens,packets,data})
}
impl Session{
 pub fn open(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{
  let path=path.canonicalize()?;
  if cancel()||crate::hash(&path)?!=sha{return Err("invalid or cancelled source identity".into())}
  let index=crate::vfr::inspect(&path)?;index.validate()?;
  if cancel()||crate::hash(&path)?!=sha{return Err("source changed during index preparation".into())}
  let bin=std::env::var_os("DOUNO_CRAFT_MEDIA").ok_or("DOUNO_CRAFT_MEDIA is required")?;
  if !Path::new(&bin).is_absolute(){return Err("Craft provider path must be absolute".into())}
  let mut child=Command::new(bin).arg("serve-video").arg(&path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
  let Some(input)=child.stdin.take()else{let _=child.kill();let _=child.wait();return Err("missing session stdin".into())};
  let Some(mut stdout)=child.stdout.take()else{let _=child.kill();let _=child.wait();return Err("missing session stdout".into())};
  let(tx,rx)=mpsc::sync_channel(1);
  thread::spawn(move||loop{match reply(&mut stdout){Ok(r)=>{if tx.send(Ok(r)).is_err(){break}},Err(e)=>{let _=tx.send(Err(e.to_string()));break}}});
  Ok(Self{child,input:Some(input),rx,path,sha:sha.into(),index,id:0,opens:0,packets:0,failed:false})
 }
 pub fn index(&self)->&Index{&self.index}
 fn stop(&mut self){self.failed=true;drop(self.input.take());let _=self.child.kill();let _=self.child.wait();}
 fn batch_inner(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<Receipt>{
  if self.failed{return Err("session closed".into())}
  if !(1..=8).contains(&count)||start.checked_add(count).is_none_or(|n|n>self.index.pts.len()){return Err("invalid persistent frame request".into())}
  if cancel()||crate::hash(&self.path)?!=self.sha{return Err("stale or cancelled session".into())}
  let began=Instant::now();self.id=self.id.checked_add(1).ok_or("request id overflow")?;
  let mut req=[0u8;16];req[..8].copy_from_slice(&self.id.to_le_bytes());req[8..12].copy_from_slice(&u32::try_from(start)?.to_le_bytes());req[12..].copy_from_slice(&u32::try_from(count)?.to_le_bytes());
  self.input.as_mut().ok_or("session input closed")?.write_all(&req)?;
  let r=loop{
   if cancel()||began.elapsed()>Duration::from_secs(30){return Err("persistent request cancelled or timed out".into())}
   match self.rx.recv_timeout(Duration::from_millis(20)){Ok(Ok(r))=>break r,Ok(Err(e))=>return Err(e.into()),Err(mpsc::RecvTimeoutError::Disconnected)=>return Err("session disconnected".into()),Err(mpsc::RecvTimeoutError::Timeout)=>{}}
  };
  if r.id!=self.id||r.opens<self.opens||r.packets<self.packets{return Err("persistent reply identity/counter mismatch".into())}
  let mut batch=craft_channel::parse_video(&r.data,&self.index,start,count)?;
  if cancel()||crate::hash(&self.path)?!=self.sha{return Err("source changed during persistent request".into())}
  batch.ipc_us=began.elapsed().as_micros().min(u64::MAX as u128)as u64;
  self.opens=r.opens;self.packets=r.packets;
  Ok(Receipt{batch,decoder_opens:r.opens,packets_decoded:r.packets,request_id:r.id})
 }
 /// Any failed request invalidates the session; no stale result can be reused.
 pub fn batch(&mut self,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<Receipt>{
  let r=self.batch_inner(start,count,cancel);if r.is_err(){self.stop()}r
 }
}
impl Drop for Session{fn drop(&mut self){self.stop()}}
#[cfg(test)]mod tests{use super::*;
 #[test]fn malformed_reply_rejected_before_payload(){let mut h=[0u8;32];h[..8].copy_from_slice(b"EDPS0001");h[8..16].copy_from_slice(&1u64.to_le_bytes());h[16..20].copy_from_slice(&u32::MAX.to_le_bytes());h[20..24].copy_from_slice(&1u32.to_le_bytes());assert!(reply(&mut &h[..]).is_err());}
}
