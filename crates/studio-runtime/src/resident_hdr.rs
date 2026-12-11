//! Opt-in same-device D3D11 HDR compositor/presenter. CPU prepares existing
//! geometry/color tiles, GPU blends and maps into resident PQ10 textures.
#![forbid(unsafe_code)]
use super::*;
use douno_linear_render::{self as linear,tiles::{HdrSurfaceSink,Region},compositor::Pixel};
use std::{collections::VecDeque,process::{Child,ChildStdin,ChildStdout},sync::mpsc,time::Instant};
const CACHE_BYTES:usize=64*1024*1024;
pub(crate) fn requested()->bool{env::var("EDIT_HDR_SURFACE").as_deref()==Ok("resident")}
fn slots(w:usize,h:usize)->usize{w.checked_mul(h).and_then(|n|n.checked_mul(4)).filter(|n|*n>0).map_or(0,|n|(CACHE_BYTES/n).min(16))}
fn header(tag:&[u8;4],frame:u64,len:usize)->Result<[u8;16]>{
 let mut h=[0;16];h[..4].copy_from_slice(tag);h[4..8].copy_from_slice(&u32::try_from(len)?.to_le_bytes());h[8..].copy_from_slice(&frame.to_le_bytes());Ok(h)
}
fn response(input:&mut impl Read,tag:&[u8;4],frame:Option<u64>)->Result<()>{
 let mut h=[0;4];input.read_exact(&mut h)?;if &h!=tag{return Err(err("Resident GPU acknowledgement mismatch"))}
 if let Some(frame)=frame{let mut f=[0;8];input.read_exact(&mut f)?;if u64::from_le_bytes(f)!=frame{return Err(err("Resident GPU frame acknowledgement mismatch"))}}
 Ok(())
}
struct Pipe{out:ChildStdin,input:ChildStdout,frame:u64,raw:Vec<u8>,uploads:u64,layers:u64,uniform:u64}
impl Pipe{
 fn packet(&mut self,tag:&[u8;4],data:&[u8])->Result<()>{self.out.write_all(&header(tag,self.frame,data.len())?)?;self.out.write_all(data)?;Ok(())}
 fn prepare(&mut self,e:&mut linear::Engine<'_>,frame:u64,slot:u32,cfg:&linear::hdr_delivery::Settings,cancel:&AtomicBool,bands:Option<(&[(usize,&[u8])],&linear::hdr_pipeline::BrowserTransform)>)->Result<Value>{
  let t=Instant::now();self.frame=frame;self.uploads=0;self.layers=0;self.uniform=0;
  let mut p=[0;12];p[..4].copy_from_slice(&slot.to_le_bytes());p[4..8].copy_from_slice(&(cfg.knee_nits as f32).to_le_bytes());p[8..].copy_from_slice(&(cfg.peak_nits as f32).to_le_bytes());
  self.packet(b"GBEG",&p)?;if let Some((bands,transform))=bands{e.hdr_surface_bands(frame,bands,transform,self,&||cancel.load(Ordering::Acquire))?}else{e.hdr_surface(frame,self,&||cancel.load(Ordering::Acquire))?}
  self.packet(b"GEND",&[])?;self.out.flush()?;response(&mut self.input,b"RDY8",Some(frame))?;
  Ok(json!({"frame":frame,"slot":slot,"source_tile_upload_bytes":self.uploads,"layer_dispatches":self.layers,"uniform_tile_layers":self.uniform,"compositor_gpu_readback_bytes":0,"packed_frame_pipe_bytes":0,"decoder_opens":e.opens,"prepare_ms":t.elapsed().as_millis(),"scope":"GPU texture ready, not physical presentation"}))
 }
 fn show(&mut self,frame:u64,slot:u32)->Result<Value>{let t=Instant::now();self.frame=frame;self.packet(b"SHOW",&slot.to_le_bytes())?;self.out.flush()?;response(&mut self.input,b"DONE",Some(frame))?;Ok(json!({"frame":frame,"present_ack_ms":t.elapsed().as_millis(),"packed_frame_pipe_bytes":0,"scope":"same-device GPU CopyResource then DXGI Present S_OK; not actual display event"}))}
}
impl HdrSurfaceSink for Pipe{
 fn begin_tile(&mut self,r:Region)->Result<()>{let mut p=[0;16];for(i,v)in [r.x,r.y,r.w,r.h].into_iter().enumerate(){p[i*4..i*4+4].copy_from_slice(&u32::try_from(v)?.to_le_bytes())}self.packet(b"TILE",&p)}
 fn layer(&mut self,pixels:&[Pixel])->Result<()>{
  if let Some(first)=pixels.first(){
   let values=[first.rgb[0],first.rgb[1],first.rgb[2],first.a];let bits=values.map(f32::to_bits);
   if values.iter().all(|v|v.is_finite())&&pixels.iter().all(|p|[p.rgb[0],p.rgb[1],p.rgb[2],p.a].map(f32::to_bits)==bits){
    let mut raw=[0;16];for(i,v)in values.into_iter().enumerate(){raw[i*4..i*4+4].copy_from_slice(&v.to_le_bytes())}self.packet(b"SOLI",&raw)?;self.uploads+=16;self.layers+=1;self.uniform+=1;return Ok(())
   }
  }
  self.raw.clear();
  for p in pixels{for v in [p.rgb[0],p.rgb[1],p.rgb[2],p.a]{if !v.is_finite(){return Err(err("Nonfinite HDR tile"))}self.raw.extend(v.to_le_bytes())}}
  self.out.write_all(&header(b"LAYR",self.frame,self.raw.len())?)?;self.out.write_all(&self.raw)?;
  self.uploads+=self.raw.len()as u64;self.layers+=1;Ok(())
 }
 fn end_tile(&mut self)->Result<()>{self.packet(b"TEND",&[])}
}
enum Work{Render{frame:u64,slot:u32,reply:mpsc::SyncSender<Result<Value>>},Show{frame:u64,slot:u32,reply:mpsc::SyncSender<Result<Value>>}}
pub(crate) struct Session{child:Child,tx:Option<mpsc::SyncSender<Work>>,thread:Option<std::thread::JoinHandle<()>>,cancel:Arc<AtomicBool>,lru:VecDeque<(u64,u32)>,capacity:usize,frame_bytes:usize}
impl Session{
 pub(crate) fn new(exe:&Path,j:&Path,rev:u64,digest:&str,w:usize,h:usize,scene:Option<chromium_layers::Configured>)->Result<Self>{
  let capacity=slots(w,h);if capacity==0||w>3840||h>2160{return Err(err("GPU resident surface outside budget"))}
  let mut cmd=Command::new(exe);cmd.arg(w.to_string()).arg(h.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
  #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
  let mut child=cmd.spawn()?;let out=child.stdin.take().ok_or("Missing resident input")?;let input=child.stdout.take().ok_or("Missing resident output")?;
  let(tx,rx)=mpsc::sync_channel::<Work>(1);let(ready,init)=mpsc::sync_channel::<Result<()>>(1);let cancel=Arc::new(AtomicBool::new(false));let stop=cancel.clone();let journal=j.to_path_buf();let hash=digest.to_owned();
  let thread=std::thread::spawn(move||{
   let mut pipe=Pipe{out,input,frame:0,raw:vec![],uploads:0,layers:0,uniform:0};
   let cfg=linear::hdr_delivery::Settings::default();
   let prepared=(||->Result<_>{response(&mut pipe.input,b"OKAY",None)?;let(t,mut style,_)=sequence::prepare_hdr_monitor(&journal,rev,&hash)?;style.render.provider=linear::tiles::Provider::Cpu;style.render.tile_size=style.render.tile_size.min(512);Ok((t,style))})();
   let(t,style)=match prepared{Ok(v)=>v,Err(e)=>{let _=ready.send(Err(e));return}};
   let mut engine=match linear::Engine::new_hdr_monitor(&t,&style,linear::budget_default(),&cfg){Ok(e)=>e,Err(e)=>{let _=ready.send(Err(e));return}};
   if engine.width as usize!=w||engine.height as usize!=h{let _=ready.send(Err(err("Resident monitor geometry changed")));return}
   let mut browser=match scene.as_ref().map(chromium_layers::DeliveryWindows::interactive).transpose(){Ok(v)=>v,Err(e)=>{let _=ready.send(Err(e));return}};
   let transform=match linear::hdr_pipeline::BrowserTransform::new(cfg.white_nits){Ok(v)=>v,Err(e)=>{let _=ready.send(Err(e));return}};
   let runner=Runner{cancel:stop.clone()};
   if ready.send(Ok(())).is_err(){return}
   while !stop.load(Ordering::Acquire){let Ok(work)=rx.recv()else{break};let(reply,result)=match work{
    Work::Render{frame,slot,reply}=>(reply,(||->Result<Value>{
     if let (Some(browser),Some(scene))=(&mut browser,&scene){
      let t=Instant::now();let raw=browser.frame(frame,&runner)?;
      let bands:Vec<_>=scene.anchors.iter().map(|(anchor,index)|(*anchor,raw[*index].as_slice())).collect();
      let capture_ms=t.elapsed().as_millis();
      let mut v=pipe.prepare(&mut engine,frame,slot,&cfg,&stop,Some((&bands,&transform)))?;
      v["chromium"]=browser.receipt();v["chromium"]["scene_sha256"]=json!(scene.scene_sha);v["chromium"]["capture_ms"]=json!(capture_ms);Ok(v)
     }else{pipe.prepare(&mut engine,frame,slot,&cfg,&stop,None)}
    })()),
    Work::Show{frame,slot,reply}=>(reply,pipe.show(frame,slot))
   };let ok=result.is_ok();if reply.send(result).is_err()||!ok{break}}
  });
  let s=Self{child,tx:Some(tx),thread:Some(thread),cancel,lru:VecDeque::new(),capacity,frame_bytes:w*h*4};init.recv_timeout(Duration::from_secs(90)).map_err(|_|err("Resident GPU startup timeout"))??;Ok(s)
 }
 fn call(&self,work:impl FnOnce(mpsc::SyncSender<Result<Value>>)->Work,timeout:Duration)->Result<Value>{
  let(tx,rx)=mpsc::sync_channel(1);self.tx.as_ref().ok_or("Resident GPU closed")?.try_send(work(tx)).map_err(|_|err("Resident GPU queue unavailable"))?;rx.recv_timeout(timeout).map_err(|_|err("Resident GPU deadline"))?
 }
 pub(crate) fn prepare(&mut self,start:u64,count:u32)->Result<Value>{
  let t=Instant::now();if count as usize>self.capacity{return Err(err("Resident window exceeds slots"))}
  let end=start.checked_add(count as u64).ok_or("Resident interval overflow")?;let mut hits=0;let mut records=vec![];
  for frame in start..end{
   if let Some(i)=self.lru.iter().position(|e|e.0==frame){let entry=self.lru.remove(i).unwrap();self.lru.push_back(entry);hits+=1;continue}
   let slot=if self.lru.len()<self.capacity{(0..self.capacity as u32).find(|s|!self.lru.iter().any(|x|x.1==*s)).ok_or("Missing free slot")?}else{
    let i=self.lru.iter().position(|e|e.0<start||e.0>=end).ok_or("Resident protected window full")?;self.lru.remove(i).unwrap().1
   };
   let receipt=self.call(|reply|Work::Render{frame,slot,reply},Duration::from_secs(90))?;self.lru.push_back((frame,slot));records.push(receipt);
  }
  Ok(json!({"format":"pq10_rec2020","surface":"d3d11_resident_texture","start":start,"count":count,"cache_bytes":self.lru.len()*self.frame_bytes,"cache_hits":hits,"prepare_ms":t.elapsed().as_millis(),"frames":records,"scope":"GPU surface prepared; physical display not measured"}))
 }
 pub(crate) fn show(&mut self,frame:u64)->Result<Value>{let slot=self.lru.iter().find(|e|e.0==frame).ok_or("Resident frame not prepared")?.1;self.call(|reply|Work::Show{frame,slot,reply},Duration::from_secs(4))}
}
impl Drop for Session{fn drop(&mut self){self.cancel.store(true,Ordering::Release);let _=self.child.kill();let _=self.child.wait();drop(self.tx.take());if let Some(t)=self.thread.take(){if t.is_finished(){let _=t.join();}}}}
#[cfg(test)]mod tests{use super::*;#[test]fn wire_and_budget(){assert_eq!(slots(3840,2160),2);assert_eq!(slots(1920,1080),8);assert_eq!(slots(320,180),16);let h=header(b"TILE",27,16).unwrap();assert_eq!(&h[..4],b"TILE");assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()),16);assert_eq!(u64::from_le_bytes(h[8..].try_into().unwrap()),27);assert!(response(&mut &b"DONE\x1b\0\0\0\0\0\0\0"[..],b"DONE",Some(28)).is_err());}}
