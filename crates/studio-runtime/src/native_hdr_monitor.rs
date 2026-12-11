//! Native HDR presentation lane. Video pixels never enter the Studio HTTP response.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::VecDeque,process::Child,sync::mpsc,time::Instant};
const WINDOW_BYTES:usize=32*1024*1024;
const CACHE_BYTES:usize=2*WINDOW_BYTES;
type FramePacket=(u64,Arc<Vec<u8>>,mpsc::SyncSender<Result<()>>);
fn helper()->Option<PathBuf>{
 if !cfg!(windows){return None}
 let p=std::env::current_exe().ok()?.parent()?.join("edit-hdr-presenter.exe");
 p.is_file().then_some(p)
}
pub(crate) fn available()->bool{helper().is_some()}
pub(crate) fn primary_hdr_candidate()->bool{
 let Some(exe)=helper()else{return false};let mut cmd=Command::new(exe);cmd.arg("--probe").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
 #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
 let Ok(mut child)=cmd.spawn()else{return false};let deadline=Instant::now()+Duration::from_secs(3);
 loop{match child.try_wait(){Ok(Some(s))=>return s.success(),Ok(None) if Instant::now()<deadline=>std::thread::sleep(Duration::from_millis(20)),_=>{let _=child.kill();let _=child.wait();return false}}}
}
fn ack(input:&mut impl Read,expected:&[u8;4])->Result<()>{
 let mut b=[0;4];input.read_exact(&mut b)?;if &b!=expected{return Err(err("Native HDR presenter protocol mismatch"))}Ok(())
}
struct Presenter{child:Child,tx:Option<mpsc::SyncSender<FramePacket>>,thread:Option<std::thread::JoinHandle<()>>,w:usize,h:usize}
impl Presenter{
 fn new(w:usize,h:usize)->Result<Self>{
  if w<2||h<2||w>3840||h>2160{return Err(err("Native HDR monitor geometry outside budget"))}
  let exe=helper().ok_or("Native HDR presenter not installed")?;
  let mut cmd=Command::new(exe);cmd.arg(w.to_string()).arg(h.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
  #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
  let mut child=cmd.spawn()?;
  let mut stdin=child.stdin.take().ok_or("Missing presenter input")?;
  let mut stdout=child.stdout.take().ok_or("Missing presenter output")?;
  let(tx,rx)=mpsc::sync_channel::<FramePacket>(1);
  let(ready,init)=mpsc::sync_channel(1);
  let thread=std::thread::spawn(move||{
   let result=ack(&mut stdout,b"OKAY");let ok=result.is_ok();let _=ready.send(result);if !ok{return}
   while let Ok((frame,bytes,reply))=rx.recv(){
    let result=(||->Result<()>{stdin.write_all(b"PQ10")?;stdin.write_all(&(bytes.len() as u32).to_le_bytes())?;stdin.write_all(&frame.to_le_bytes())?;stdin.write_all(&bytes)?;stdin.flush()?;ack(&mut stdout,b"DONE")?;let mut id=[0u8;8];stdout.read_exact(&mut id)?;if u64::from_le_bytes(id)!=frame{return Err(err("Native HDR frame acknowledgement mismatch"))}Ok(())})();
    let ok=result.is_ok();let _=reply.send(result);if !ok{break}
   }
  });
  let presenter=Self{child,tx:Some(tx),thread:Some(thread),w,h};
  init.recv_timeout(Duration::from_secs(10)).map_err(|_|err("Native HDR startup timeout"))??;
  Ok(presenter)
 }
 fn present(&mut self,frame:u64,bytes:Arc<Vec<u8>>)->Result<()>{
  if bytes.len()!=self.w*self.h*4{return Err(err("Invalid PQ10 frame length"))}
  let(tx,rx)=mpsc::sync_channel(1);
  self.tx.as_ref().ok_or("Presenter closed")?.try_send((frame,bytes,tx)).map_err(|_|err("Presenter queue unavailable"))?;
  rx.recv_timeout(Duration::from_secs(4)).map_err(|_|err("Native HDR presentation timeout"))?
 }
}
impl Drop for Presenter{fn drop(&mut self){let _=self.child.kill();let _=self.child.wait();drop(self.tx.take());if let Some(t)=self.thread.take(){let _=t.join();}}}
struct Entry{frame:u64,bytes:Arc<Vec<u8>>}
#[derive(Default)]
pub(crate) struct Monitor{worker:Option<preview::Session>,key:Option<(u64,String)>,presenter:Option<Presenter>,resident:Option<resident_hdr::Session>,cache:VecDeque<Entry>,bytes:usize,w:usize,h:usize,last_prepare:Option<Value>,last_present:Option<Value>,scene:Option<chromium_layers::Configured>}
impl Monitor{
 pub(crate) fn set_scene(&mut self,scene:Option<chromium_layers::Configured>){if self.scene.as_ref().map(|s|&s.scene_sha)!=scene.as_ref().map(|s|&s.scene_sha){self.clear();self.scene=scene;}}
 pub(crate) fn clear(&mut self){if let Some(worker)=self.worker.take(){worker.clear();}self.key=None;self.cache.clear();self.bytes=0;self.presenter=None;self.resident=None;self.w=0;self.h=0;self.last_prepare=None;self.last_present=None;}
 pub(crate) fn batch_limit(w:usize,h:usize)->usize{w.checked_mul(h).and_then(|n|n.checked_mul(4)).filter(|n|*n>0&&*n<=WINDOW_BYTES).map_or(0,|n|(WINDOW_BYTES/n).min(8))}
 fn checked(j:&Path,rev:u64,digest:&str)->Result<()>{
  let s=commands::status(j)?;if s.revision!=rev||s.document_sha256!=digest{return Err(err("Stale HDR presentation"))}Ok(())
 }
 fn prepare_inner(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,total:u64,w:usize,h:usize)->Result<Value>{
  let timer=Instant::now();
  let cap=Self::batch_limit(w,h);
  if !available()||count==0||count as usize>cap||start.checked_add(count as u64).is_none_or(|z|z>total){return Err(err("HDR presenter or frame-window budget unavailable"))}
  if self.key.as_ref().is_none_or(|(r,d)|*r!=rev||d!=digest)||self.w!=w||self.h!=h{
   self.clear();self.key=Some((rev,digest.into()));self.w=w;self.h=h;
  }
  if resident_hdr::requested(){
   if self.resident.is_none(){self.resident=Some(resident_hdr::Session::new(&helper().ok_or("Native HDR presenter not installed")?,j,rev,digest,w,h,self.scene.clone())?);}
   return self.resident.as_mut().unwrap().prepare(start,count);
  }
  // Negotiate actual HDR before spending time on decode/render.
  if self.presenter.is_none(){self.presenter=Some(Presenter::new(w,h)?);}
  // Reserve room for all misses before staging. Protect the requested
  // interval when evicting so peak cached + staged pixels stay bounded.
  let frame_bytes=w*h*4;let missing=(start..start+count as u64).filter(|f|!self.cache.iter().any(|e|e.frame==*f)).count();
  while self.bytes+missing*frame_bytes>CACHE_BYTES{
   let i=self.cache.iter().position(|e|e.frame<start||e.frame>=start+count as u64).ok_or("HDR staging budget exhausted")?;
   self.bytes-=self.cache.remove(i).unwrap().bytes.len();
  }
  let worker=self.worker.get_or_insert_with(preview::Session::new);
  let mut staged=Vec::with_capacity(count as usize);
  let deadline=Instant::now()+Duration::from_secs(90);
  let mut opens=0;let mut hits=0;
  for frame in start..start+count as u64{
   if let Some(e)=self.cache.iter().find(|e|e.frame==frame){hits+=1;staged.push(Entry{frame,bytes:e.bytes.clone()});continue}
   worker.request_sequence(j.to_path_buf(),rev,digest.into(),frame,preview::Mode::HdrPq10);
   let f=worker.wait_until(deadline)?;
   if f.frame!=frame||f.mode!=preview::Mode::HdrPq10||f.width!=w||f.height!=h||f.rgb.len()!=w*h*4{return Err(err("HDR compositor frame identity mismatch"))}
   opens=f.decoder_opens;staged.push(Entry{frame,bytes:Arc::new(f.rgb)});
  }
  for e in staged{
   if let Some(i)=self.cache.iter().position(|x|x.frame==e.frame){self.bytes-=self.cache.remove(i).unwrap().bytes.len();}
   while self.bytes+e.bytes.len()>CACHE_BYTES||self.cache.len()>=16{if let Some(old)=self.cache.pop_front(){self.bytes-=old.bytes.len()}else{break}}
   self.bytes+=e.bytes.len();self.cache.push_back(e);
  }
  Ok(json!({"format":"pq10_rec2020","start":start,"count":count,"width":w,"height":h,"cache_bytes":self.bytes,"cache_hits":hits,"decoder_opens":opens,"prepare_ms":timer.elapsed().as_millis(),"scope":"native frame ready; no physical measurement"}))
 }
 pub(crate) fn prepare_verified(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,total:u64,w:usize,h:usize)->Result<Value>{
  let result=self.prepare_inner(j,rev,digest,start,count,total,w,h);match &result{Ok(v)=>self.last_prepare=Some(v.clone()),Err(_)=>self.clear()}result
 }
 pub(crate) fn prepare(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32)->Result<Value>{
  let result=(||->Result<Value>{
   let(total,doc)=luma_preview::verified_state(j,rev,digest)?;
   let result=self.prepare_verified(j,rev,digest,start,count,total,doc.sequence.profile.width as usize,doc.sequence.profile.height as usize)?;
   if luma_preview::verified(j,rev,digest)?!=total{return Err(err("HDR source or revision changed"))}
   Ok(result)
  })();if result.is_err(){self.clear()}result
 }
 pub(crate) fn present(&mut self,j:&Path,rev:u64,digest:&str,frame:u64)->Result<Value>{
  let result=(||->Result<Value>{
   Self::checked(j,rev,digest)?;
   if self.key.as_ref().is_none_or(|(r,d)|*r!=rev||d!=digest){return Err(err("Stale native HDR window"))}
   if let Some(resident)=&mut self.resident{return resident.show(frame)}
   let bytes=self.cache.iter().find(|e|e.frame==frame).ok_or("HDR frame not prepared")?.bytes.clone();
   let t=Instant::now();self.presenter.as_mut().ok_or("HDR presenter not open")?.present(frame,bytes)?;
   Ok(json!({"frame":frame,"present_ack_ms":t.elapsed().as_millis(),"scope":"DXGI Present returned S_OK; not actual displayed event"}))
  })();match &result{Ok(v)=>self.last_present=Some(v.clone()),Err(_)=>self.clear()}result
 }
 pub(crate) fn stats(&self)->Value{json!({"provider":if self.resident.is_some(){"d3d11_resident_texture"}else if self.presenter.is_some(){"cpu_pq10_pipe"}else{"closed"},"last_prepare":self.last_prepare,"last_present":self.last_present,"physical_certified":false})}
}
#[cfg(test)]mod tests{use super::*;#[test]fn bounded_windows(){assert_eq!(Monitor::batch_limit(1920,1080),4);assert_eq!(Monitor::batch_limit(3840,2160),1);assert_eq!(Monitor::batch_limit(0,0),0);assert_eq!(Monitor::batch_limit(320,180),8);}}
