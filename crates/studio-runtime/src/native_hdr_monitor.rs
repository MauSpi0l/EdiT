//! Native HDR presentation lane. Video pixels never enter the Studio HTTP response.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::VecDeque,process::Child,sync::mpsc,time::Instant};
const WINDOW_BYTES:usize=32*1024*1024;
const CACHE_BYTES:usize=2*WINDOW_BYTES;
type FramePacket=(u64,Arc<Vec<u8>>,mpsc::SyncSender<Result<()>>);
// Installed distributions bind both executables to the same build receipt.
// Development trees without INSTALL-CONFIG retain the explicit local helper contract.
fn verified_helper(p:&Path)->Result<()>{
 let dir=p.parent().ok_or("HDR helper directory")?;let config=dir.join("INSTALL-CONFIG.json");
 if !config.exists(){return Ok(())}
 let md=fs::symlink_metadata(&config)?;if !md.is_file()||md.file_type().is_symlink()||md.len()>65536{return Err(err("HDR installation config invalid"))}
 let bytes=fs::read(config)?;let v:Value=serde_json::from_slice(bytes.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&bytes))?;
 let expected=v["presenter_sha256"].as_str().ok_or("HDR presenter hash missing")?;
 if expected.len()!=64||!expected.bytes().all(|v|v.is_ascii_hexdigit())||!hash(p)?.eq_ignore_ascii_case(expected){return Err(err("HDR presenter hash mismatch"))}
 Ok(())
}
fn helper()->Option<PathBuf>{
 if !cfg!(windows){return None}
 let p=std::env::current_exe().ok()?.parent()?.join("edit-hdr-presenter.exe");
 (p.is_file()&&verified_helper(&p).is_ok()).then_some(p)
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
pub(crate) struct Monitor{restarts:u32,worker:Option<preview::Session>,key:Option<(u64,String)>,presenter:Option<Presenter>,resident:Option<resident_hdr::Session>,cache:VecDeque<Entry>,bytes:usize,w:usize,h:usize,last_prepare:Option<Value>,last_present:Option<Value>,scene:Option<chromium_layers::Configured>}
// Reproduce the normal resident LRU protection policy. Recovery never retains
// a GPU slot identifier from the dead device, only verified editorial frames.
fn recovery_frames(mut old:Vec<u64>,start:u64,count:u32,capacity:usize)->Result<Vec<u64>>{
 let end=start.checked_add(u64::from(count)).ok_or("HDR recovery interval overflow")?;
 if capacity==0||old.len()>capacity||count as usize>capacity{return Err(err("HDR recovery capacity"))}
 for f in start..end{
  if let Some(i)=old.iter().position(|&x|x==f){old.remove(i);}
  else if old.len()==capacity{let i=old.iter().position(|&x|x<start||x>=end).ok_or("HDR recovery protected slots")?;old.remove(i);}
  old.push(f);
 }Ok(old)
}
impl Monitor{
 fn recover_resident(&mut self,j:&Path,rev:u64,digest:&str,frames:&[u64])->Result<()>{
  if self.restarts!=0{return Err(err("HDR device recovery budget exhausted"))}
  self.restarts=1;self.resident=None;
  let total=luma_preview::verified(j,rev,digest)?;
  if frames.iter().any(|&f|f>=total){return Err(err("HDR recovery frame outside revision"))}
  let mut fresh=resident_hdr::Session::new_compatible(&helper().ok_or("Native HDR presenter not installed")?,j,rev,digest,self.w,self.h,self.scene.clone())?;
  for &f in frames{fresh.prepare(f,1)?;}
  if luma_preview::verified(j,rev,digest)?!=total{return Err(err("HDR recovery source or revision changed"))}
  self.resident=Some(fresh);Ok(())
 }
 pub(crate) fn set_scene(&mut self,scene:Option<chromium_layers::Configured>){if self.scene.as_ref().map(|s|&s.scene_sha)!=scene.as_ref().map(|s|&s.scene_sha){self.clear();self.scene=scene;}}
 pub(crate) fn clear(&mut self){if let Some(worker)=self.worker.take(){worker.clear();}self.key=None;self.cache.clear();self.bytes=0;self.presenter=None;self.resident=None;self.w=0;self.h=0;self.last_prepare=None;self.last_present=None;self.restarts=0;}
 pub(crate) fn batch_limit(w:usize,h:usize)->usize{w.checked_mul(h).and_then(|n|n.checked_mul(4)).filter(|n|*n>0&&*n<=WINDOW_BYTES).map_or(0,|n|(WINDOW_BYTES/n).min(8))}
 fn checked(j:&Path,rev:u64,digest:&str)->Result<()>{
  let s=commands::status(j)?;if s.revision!=rev||s.document_sha256!=digest{return Err(err("Stale HDR presentation"))}Ok(())
 }
 fn prepare_inner(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,total:u64,w:usize,h:usize)->Result<Value>{
  let timer=Instant::now();
  let _route=resident_hdr::HdrRoute::configured()?;
  let cap=Self::batch_limit(w,h);
  if count==0||count as usize>cap||start.checked_add(count as u64).is_none_or(|z|z>total){return Err(err("HDR presenter or frame-window budget unavailable"))}
  if self.key.as_ref().is_none_or(|(r,d)|*r!=rev||d!=digest)||self.w!=w||self.h!=h{
   self.clear();self.key=Some((rev,digest.into()));self.w=w;self.h=h;
  }
  if resident_hdr::requested(){
   if self.resident.is_none(){
    match resident_hdr::Session::new(&helper().ok_or("Native HDR presenter not installed")?,j,rev,digest,w,h,self.scene.clone()){
     Ok(s)=>self.resident=Some(s),Err(e) if resident_hdr::device_lost(e.as_ref())=>self.recover_resident(j,rev,digest,&[])?,Err(e)=>return Err(e)
    }
   }
   let old=self.resident.as_ref().unwrap().cached_frames();
   let result=self.resident.as_mut().unwrap().prepare(start,count);
   match result{
    Ok(mut v)=>{v["device_restarts"]=json!(self.restarts);return Ok(v)},
    Err(e) if resident_hdr::device_lost(e.as_ref())=>{
     let capacity=(CACHE_BYTES/(w*h*4)).min(16);
     let frames=recovery_frames(old,start,count,capacity)?;
     self.recover_resident(j,rev,digest,&frames)?;
     let mut v=self.resident.as_mut().unwrap().prepare(start,count)?;
     v["device_restarts"]=json!(self.restarts);v["recovered_frames"]=json!(frames.len());v["recovery_provider"]=json!("compatible_resident");v["prepare_ms"]=json!(timer.elapsed().as_millis());return Ok(v)
    },
    Err(e)=>return Err(e)
   }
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
  Ok(json!({"format":"pq10_rec2020","start":start,"count":count,"width":w,"height":h,"cache_bytes":self.bytes,"cache_hits":hits,"decoder_opens":opens,"prepare_ms":timer.elapsed().as_millis(),"active_route":"cpu_pq10_pipe","scope":"native frame ready; no physical measurement"}))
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
   if let Some(resident)=&mut self.resident{
    let frames=resident.cached_frames();
    match resident.show(frame){
     Ok(mut v)=>{v["active_route"]=json!(resident.provider());v["revision"]=json!(rev);v["document_sha256"]=json!(digest);return Ok(v)},
     Err(e) if resident_hdr::device_lost(e.as_ref())=>{
      // Do not replay an uncertain Present. Rebuild other published frames
      // on a fresh device, and explicitly mark this ticket skipped.
      self.recover_resident(j,rev,digest,&frames)?;
      return Ok(json!({"frame":frame,"skipped":true,"reason":"device_lost","active_route":"d3d11_resident_texture","device_restarts":self.restarts,"recovered_frames":frames.len(),"scope":"no replay of uncertain Present; physical NOT_MEASURED"}))
     },
     Err(e)=>return Err(e)
    }
   }
   let bytes=self.cache.iter().find(|e|e.frame==frame).ok_or("HDR frame not prepared")?.bytes.clone();
   let t=Instant::now();self.presenter.as_mut().ok_or("HDR presenter not open")?.present(frame,bytes)?;
   Ok(json!({"frame":frame,"present_ack_ms":t.elapsed().as_millis(),"active_route":"cpu_pq10_pipe","scope":"DXGI Present returned S_OK; not actual displayed event"}))
  })();match &result{Ok(v)=>self.last_present=Some(v.clone()),Err(_)=>self.clear()}result
 }
 /// Explicit provisional HDR presentation, never aliases the committed frame cache.
 pub(crate) fn present_graphic_draft(&mut self,j:&Path,rev:u64,digest:&str,frame:u64,edit:commands::Edit,cancel:&dyn Fn()->bool)->Result<Value>{
  let result=(||->Result<Value>{if cancel(){return Err(err("HDR draft superseded"))}Self::checked(j,rev,digest)?;if !resident_hdr::requested(){return Err(err("Enable resident HDR surface explicitly"))}let v=commands::view(j)?;let(w,h)=(v.document.sequence.profile.width as usize,v.document.sequence.profile.height as usize);if frame>=v.document.sequence.frames as u64||Self::batch_limit(w,h)==0{return Err(err("Draft outside HDR monitor budget"))}
   if self.key.as_ref().is_none_or(|(r,d)|*r!=rev||d!=digest)||self.w!=w||self.h!=h{self.clear();self.key=Some((rev,digest.into()));self.w=w;self.h=h;}
   if self.resident.is_none(){self.resident=Some(resident_hdr::Session::new(&helper().ok_or("Native HDR presenter not installed")?,j,rev,digest,w,h,self.scene.clone())?);}
   let session=self.resident.as_mut().unwrap();let prepared=session.prepare_graphic_draft(frame,edit)?;if cancel(){return Err(err("HDR draft superseded before presentation"))}Self::checked(j,rev,digest)?;if cancel(){return Err(err("HDR draft superseded before presentation"))}let presented=session.show_graphic_draft(frame)?;Ok(json!({"draft":true,"revision":rev,"document_sha256":digest,"frame":frame,"prepared":prepared,"presented":presented,"physical_certified":false}))
  })();if result.is_err()&&!cancel(){self.clear()}result
 }
 pub(crate) fn stats(&self)->Value{json!({"provider":if let Some(s)=&self.resident{s.provider()}else if self.presenter.is_some(){"cpu_pq10_pipe"}else{"closed"},"device_restarts":self.restarts,"last_prepare":self.last_prepare,"last_present":self.last_present,"physical_certified":false})}
}
#[cfg(test)]mod tests{use super::*;#[test]fn bounded_windows(){assert_eq!(Monitor::batch_limit(1920,1080),4);assert_eq!(Monitor::batch_limit(3840,2160),1);assert_eq!(Monitor::batch_limit(0,0),0);assert_eq!(Monitor::batch_limit(320,180),8);}}

#[cfg(test)]mod recovery_tests{
 use super::*;
 #[test]fn recovery_preserves_protected_window(){
  assert_eq!(recovery_frames(vec![1,2,3,4],4,2,4).unwrap(),[2,3,4,5]);
  assert_eq!(recovery_frames(vec![3,2,1],1,2,3).unwrap(),[3,1,2]);
  assert_eq!(recovery_frames(vec![],7,2,2).unwrap(),[7,8]);
  assert!(recovery_frames(vec![1,2],0,3,2).is_err());
  assert!(recovery_frames(vec![],u64::MAX,1,2).is_err());
 }
}

#[cfg(test)]mod e13_helper_tests{use super::*;#[test]fn installed_helper_hash_contract(){let root=Temp::new(&std::env::temp_dir()).unwrap();let p=root.0.join("edit-hdr-presenter.exe");fs::write(&p,b"presenter").unwrap();assert!(verified_helper(&p).is_ok());let config=root.0.join("INSTALL-CONFIG.json");fs::write(&config,serde_json::to_vec(&json!({"presenter_sha256":hash(&p).unwrap()})).unwrap()).unwrap();assert!(verified_helper(&p).is_ok());fs::write(&p,b"tampered").unwrap();assert!(verified_helper(&p).is_err());}}
