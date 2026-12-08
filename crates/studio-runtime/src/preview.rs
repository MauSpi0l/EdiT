//! One persistent worker, one pending request, one completed frame. No temporary images.
use super::*;
use douno_linear_render::{self as linear, compositor::Style};
use std::{sync::{Mutex,Condvar},time::Instant};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Mode{Fast,Proof,GpuPreview}
#[derive(Clone,PartialEq,Eq)]struct SequenceKey{journal:PathBuf,revision:u64,hash:String,proxies:Option<Arc<luma_proxy::Set>>}
struct Request{p:Arc<Project>,sequence:Option<SequenceKey>,shot:usize,frame:u64,mode:Mode,generation:u64,epoch:u64}
struct State{pending:Option<Request>,result:Option<Result<Frame>>,clear:bool,stop:bool,epoch:u64}
struct Shared{state:Mutex<State>,wake:Condvar,ready:Condvar,generation:AtomicU64}
pub struct Frame{pub width:usize,pub height:usize,pub rgb:Vec<u8>,pub frame:u64,pub shot:usize,pub mode:Mode,pub elapsed_ms:u128,pub decoder_opens:u64,pub backend:String}
pub struct Session{shared:Arc<Shared>}
impl Default for Session{fn default()->Self{Self::new()}}
impl Session{
 pub fn new()->Self{let shared=Arc::new(Shared{state:Mutex::new(State{pending:None,result:None,clear:false,stop:false,epoch:0}),wake:Condvar::new(),ready:Condvar::new(),generation:AtomicU64::new(0)});let worker=shared.clone();std::thread::spawn(move||run(worker));Self{shared}}
 pub fn request(&self,p:Arc<Project>,shot:usize,frame:u64,mode:Mode){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{p,sequence:None,shot,frame,mode,generation,epoch:s.epoch});s.result=None;s.clear=false;self.shared.wake.notify_one();self.shared.ready.notify_all();}
 pub fn request_sequence(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode){self.request_sequence_proxy(journal,revision,hash,frame,mode,None);}
 pub(crate) fn request_sequence_proxy(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode,proxies:Option<Arc<luma_proxy::Set>>)->u64{let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{p:Arc::new(Project::default()),sequence:Some(SequenceKey{journal,revision,hash,proxies}),shot:0,frame,mode,generation,epoch:s.epoch});s.result=None;s.clear=false;self.shared.wake.notify_one();self.shared.ready.notify_all();generation}
 pub fn take(&self)->Option<Result<Frame>>{self.shared.state.lock().unwrap().result.take()}
 /// Wait for exactly this generation, without periodic polling or consuming a
 /// result belonging to a newer request. Mutex is released while waiting.
 pub(crate) fn wait_take(&self,generation:u64,timeout:Duration)->Result<Frame>{
  let q=self.shared.state.lock().unwrap();
  let (mut q,_)=self.shared.ready.wait_timeout_while(q,timeout,|s|!s.stop&&s.result.is_none()&&self.shared.generation.load(Ordering::Acquire)==generation).unwrap();
  if q.stop||self.shared.generation.load(Ordering::Acquire)!=generation{return Err(err("Preview request superseded or stopped"))}
  q.result.take().unwrap_or_else(||Err(err("Preview worker deadline")))
 }
 pub fn clear(&self){let mut s=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);s.pending=None;s.result=None;s.epoch=s.epoch.wrapping_add(1);s.clear=true;self.shared.wake.notify_one();self.shared.ready.notify_all();}
}
impl Drop for Session{fn drop(&mut self){let mut s=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);s.stop=true;s.pending=None;s.result=None;self.shared.wake.notify_one();self.shared.ready.notify_all();}}
fn next(s:&Shared)->Option<Request>{let mut q=s.state.lock().unwrap();while !q.stop&&!q.clear&&q.pending.is_none(){q=s.wake.wait(q).unwrap();}if q.stop{return None}q.clear=false;q.pending.take()}
fn stopped(s:&Shared)->bool{s.state.lock().unwrap().stop}
fn publish(s:&Shared,g:u64,v:Result<Frame>){let mut q=s.state.lock().unwrap();if !q.stop&&s.generation.load(Ordering::Acquire)==g{q.result=Some(v);s.ready.notify_all();}}
fn same(a:&Request,b:&Request)->bool{a.epoch==b.epoch&&a.mode==b.mode&&match (&a.sequence,&b.sequence){(Some(x),Some(y))=>x==y,(None,None)=>Arc::ptr_eq(&a.p,&b.p)&&a.shot==b.shot,_=>false}}
fn prepare(r:&Request)->Result<(douno_core::Project,Style,bool)>{if let Some(k)=&r.sequence{let(mut t,mut style,assume)=sequence::prepare_preview(&k.journal,k.revision,&k.hash)?;if let Some(proxies)=&k.proxies{if r.mode!=Mode::Fast{return Err(err("Compressed proxies are fast-preview only"))}proxies.apply(&mut t)?;}if r.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){return Err(err("Compile with gpu feature"))}style.render.provider=linear::tiles::Provider::Auto;}return Ok((t,style,assume))}validate(&r.p)?;if r.p.video_backend!=VideoBackend::Native{return Err(err("Select Rust / PTS compositor"))}let shot=r.p.shots.get(r.shot).ok_or_else(||err("Invalid shot"))?;let(w,h)=dimensions(&r.p.profile)?;let(t,mut style)=connector::prepare(&r.p,shot,w,h)?;if r.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){return Err(err("Compile with gpu feature"))}style.render.provider=linear::tiles::Provider::Auto;}Ok((t,style,r.p.assume_sdr))}
enum Render<'a>{Fast(linear::Engine<'a>),Proof(linear::proof::Reference<'a>)}
impl<'a> Render<'a>{fn new(p:&'a douno_core::Project,st:&'a Style,mode:Mode,assume:bool)->Result<Self>{let b=linear::budget_default();Ok(match mode{Mode::Proof=>Self::Proof(linear::proof::Reference::new(p,st,480,b,assume)?),Mode::Fast=>Self::Fast(linear::Engine::new(p,st,Some(480),b,assume)?),Mode::GpuPreview=>Self::Fast(linear::Engine::new_tiled(p,st,Some(480),b,assume)?)})}
 fn frame(&mut self,r:&Request,shared:&Shared)->Result<Frame>{let t=Instant::now();let cancel=||shared.generation.load(Ordering::Acquire)!=r.generation;let mut rgb=vec![];let(w,h,opens,backend)=match self{Self::Fast(e)=>{e.frame_bytes(r.frame,true,&mut rgb,&cancel)?;(e.width,e.height,e.opens,e.report(1,t,8,"none").provider.to_owned())},Self::Proof(e)=>{e.frame(r.frame,&mut rgb,&cancel)?;(e.width,e.height,e.decoder_opens(),"reference_cpu".into())}};Ok(Frame{width:w as usize,height:h as usize,rgb,frame:r.frame,shot:r.shot,mode:r.mode,elapsed_ms:t.elapsed().as_millis(),decoder_opens:opens,backend})}
 fn reset(&mut self){match self{Self::Fast(e)=>e.reset_decoders(),Self::Proof(e)=>e.reset_decoders()}}
}
fn run(s:Arc<Shared>){let mut pending=None;while !stopped(&s){let Some(first)=pending.take().or_else(||next(&s))else{continue};let(t,style,assume)=match prepare(&first){Ok(v)=>v,Err(e)=>{publish(&s,first.generation,Err(e));continue}};let mut engine=match Render::new(&t,&style,first.mode,assume).and_then(|mut engine|{if first.sequence.as_ref().and_then(|k|k.proxies.as_ref()).is_some_and(|p|p.hardware()){match &mut engine{Render::Fast(e)=>e.enable_d3d11_preview()?,_=>return Err(err("Hardware proxy requires Fast preview"))}}Ok(engine)}){Ok(v)=>v,Err(e)=>{publish(&s,first.generation,Err(e));continue}};let mut req=first;loop{let result=engine.frame(&req,&s);if result.is_err(){engine.reset();}publish(&s,req.generation,result);let Some(r)=next(&s)else{break};if !same(&req,&r){pending=Some(r);break}req=r;}}}

#[cfg(test)]mod epoch_tests{use super::*;#[test]fn clear_epoch_forces_engine_replacement(){let p=Arc::new(Project::default());let request=|epoch|Request{p:p.clone(),sequence:None,shot:0,frame:0,mode:Mode::Fast,generation:1,epoch};assert!(same(&request(0),&request(0)));assert!(!same(&request(0),&request(1)));}}

#[cfg(test)]
mod wait_tests{
 use super::*;
 fn isolated()->Session{Session{shared:Arc::new(Shared{state:Mutex::new(State{pending:None,result:None,clear:false,stop:false,epoch:0}),wake:Condvar::new(),ready:Condvar::new(),generation:AtomicU64::new(1)})}}
 fn frame(n:u64)->Frame{Frame{width:1,height:1,rgb:vec![1,2,3],frame:n,shot:0,mode:Mode::Fast,elapsed_ms:0,decoder_opens:0,backend:"test".into()}}
 #[test]fn result_before_wait_is_not_lost(){let s=isolated();publish(&s.shared,1,Ok(frame(9)));assert_eq!(s.wait_take(1,Duration::ZERO).unwrap().frame,9);assert!(s.wait_take(1,Duration::ZERO).is_err());}
 #[test]fn publication_wakes_waiter(){let s=isolated();std::thread::scope(|scope|{let shared=s.shared.clone();scope.spawn(move||publish(&shared,1,Ok(frame(7))));assert_eq!(s.wait_take(1,Duration::from_secs(2)).unwrap().frame,7);});}
 #[test]fn stale_wait_cannot_steal_new_result(){let s=isolated();s.clear();publish(&s.shared,1,Ok(frame(1)));publish(&s.shared,2,Ok(frame(2)));assert!(s.wait_take(1,Duration::ZERO).is_err());assert_eq!(s.wait_take(2,Duration::ZERO).unwrap().frame,2);}
 #[test]fn worker_error_is_propagated(){let s=isolated();publish(&s.shared,1,Err(err("test error")));assert_eq!(s.wait_take(1,Duration::ZERO).err().unwrap().to_string(),"test error");}
 #[test]fn clear_cancels_wait(){let s=isolated();std::thread::scope(|scope|{scope.spawn(||s.clear());assert!(s.wait_take(1,Duration::from_secs(2)).err().unwrap().to_string().contains("superseded"));});}
}
