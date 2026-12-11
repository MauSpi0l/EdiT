//! One persistent worker, one pending request, one completed frame. No temporary images.
use super::*;
use douno_linear_render::{self as linear, compositor::Style};
use std::{sync::{Mutex,Condvar},time::Instant};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Mode{Fast,Proof,GpuPreview}
#[derive(Clone,PartialEq,Eq)]struct SequenceKey{journal:PathBuf,revision:u64,hash:String,proxies:Option<Arc<luma_proxy::Set>>}
struct Request{p:Arc<Project>,sequence:Option<SequenceKey>,shot:usize,frame:u64,mode:Mode,generation:u64,epoch:u64}
struct State{pending:Option<Request>,result:Option<Result<Frame>>,clear:bool,stop:bool,epoch:u64}
struct Shared{state:Mutex<State>,wake:Condvar,generation:AtomicU64}
pub struct Frame{pub width:usize,pub height:usize,pub rgb:Vec<u8>,pub frame:u64,pub shot:usize,pub mode:Mode,pub elapsed_ms:u128,pub decoder_opens:u64,pub backend:String,pub hardware_admission:Vec<douno_media_io::gpu_decode::Admission>}
pub struct Session{shared:Arc<Shared>}
impl Default for Session{fn default()->Self{Self::new()}}
impl Session{
 pub fn new()->Self{let shared=Arc::new(Shared{state:Mutex::new(State{pending:None,result:None,clear:false,stop:false,epoch:0}),wake:Condvar::new(),generation:AtomicU64::new(0)});let worker=shared.clone();std::thread::spawn(move||run(worker));Self{shared}}
 pub fn request(&self,p:Arc<Project>,shot:usize,frame:u64,mode:Mode){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{p,sequence:None,shot,frame,mode,generation,epoch:s.epoch});s.result=None;s.clear=false;self.shared.wake.notify_one();}
 pub fn request_sequence(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode){self.request_sequence_proxy(journal,revision,hash,frame,mode,None)}
 pub(crate) fn request_sequence_proxy(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode,proxies:Option<Arc<luma_proxy::Set>>){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{p:Arc::new(Project::default()),sequence:Some(SequenceKey{journal,revision,hash,proxies}),shot:0,frame,mode,generation,epoch:s.epoch});s.result=None;s.clear=false;self.shared.wake.notify_one();}
 pub fn take(&self)->Option<Result<Frame>>{self.shared.state.lock().unwrap().result.take()}
 /// Wait for the current generation without polling; never accept an obsolete result.
 pub(crate) fn wait_until(&self,deadline:Instant)->Result<Frame>{let mut q=self.shared.state.lock().map_err(|_|err("Preview worker state poisoned"))?;let generation=self.shared.generation.load(Ordering::Acquire);loop{if q.stop||self.shared.generation.load(Ordering::Acquire)!=generation{return Err(err("Preview request superseded"))}if let Some(v)=q.result.take(){return v}let left=deadline.saturating_duration_since(Instant::now());if left.is_zero(){return Err(err("Preview worker deadline"))}q=self.shared.wake.wait_timeout(q,left).map_err(|_|err("Preview worker state poisoned"))?.0;}}
 pub fn clear(&self){let mut s=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);s.pending=None;s.result=None;s.epoch=s.epoch.wrapping_add(1);s.clear=true;self.shared.wake.notify_all();}
}
impl Drop for Session{fn drop(&mut self){let mut s=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);s.stop=true;s.pending=None;self.shared.wake.notify_all();}}
fn next(s:&Shared)->Option<Request>{let mut q=s.state.lock().unwrap();while !q.stop&&!q.clear&&q.pending.is_none(){q=s.wake.wait(q).unwrap();}if q.stop{return None}q.clear=false;q.pending.take()}
fn stopped(s:&Shared)->bool{s.state.lock().unwrap().stop}
fn publish(s:&Shared,g:u64,v:Result<Frame>){let mut q=s.state.lock().unwrap();if !q.stop&&s.generation.load(Ordering::Acquire)==g{q.result=Some(v);s.wake.notify_all();}}
fn same(a:&Request,b:&Request)->bool{a.epoch==b.epoch&&a.mode==b.mode&&match (&a.sequence,&b.sequence){(Some(x),Some(y))=>x==y,(None,None)=>Arc::ptr_eq(&a.p,&b.p)&&a.shot==b.shot,_=>false}}
fn prepare(r:&Request)->Result<(douno_core::Project,Style,bool)>{if let Some(k)=&r.sequence{let(mut t,mut style,assume)=sequence::prepare_preview(&k.journal,k.revision,&k.hash)?;if let Some(proxies)=&k.proxies{if r.mode!=Mode::Fast{return Err(err("Compressed proxies are fast-preview only"))}proxies.apply(&mut t)?;}if r.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){return Err(err("Compile with gpu feature"))}style.render.provider=linear::tiles::Provider::Auto;}return Ok((t,style,assume))}validate(&r.p)?;if r.p.video_backend!=VideoBackend::Native{return Err(err("Select Rust / PTS compositor"))}let shot=r.p.shots.get(r.shot).ok_or_else(||err("Invalid shot"))?;let(w,h)=dimensions(&r.p.profile)?;let(t,mut style)=connector::prepare(&r.p,shot,w,h)?;if r.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){return Err(err("Compile with gpu feature"))}style.render.provider=linear::tiles::Provider::Auto;}Ok((t,style,r.p.assume_sdr))}
enum Render<'a>{Fast(linear::Engine<'a>),Proof(linear::proof::Reference<'a>)}
impl<'a> Render<'a>{fn new(p:&'a douno_core::Project,st:&'a Style,mode:Mode,assume:bool)->Result<Self>{let b=linear::budget_default();Ok(match mode{Mode::Proof=>Self::Proof(linear::proof::Reference::new(p,st,480,b,assume)?),Mode::Fast=>Self::Fast(linear::Engine::new(p,st,Some(480),b,assume)?),Mode::GpuPreview=>Self::Fast(linear::Engine::new_tiled(p,st,Some(480),b,assume)?)})}
 fn frame(&mut self,r:&Request,shared:&Shared)->Result<Frame>{let t=Instant::now();let cancel=||shared.generation.load(Ordering::Acquire)!=r.generation;let mut rgb=vec![];let(w,h,opens,backend,hardware_admission)=match self{Self::Fast(e)=>{e.frame_bytes(r.frame,true,&mut rgb,&cancel)?;(e.width,e.height,e.opens,e.report(1,t,8,"none").provider.to_owned(),e.hardware_admissions().to_vec())},Self::Proof(e)=>{e.frame(r.frame,&mut rgb,&cancel)?;(e.width,e.height,e.decoder_opens(),"reference_cpu".into(),Vec::new())}};Ok(Frame{width:w as usize,height:h as usize,rgb,frame:r.frame,shot:r.shot,mode:r.mode,elapsed_ms:t.elapsed().as_millis(),decoder_opens:opens,backend,hardware_admission})}
 fn reset(&mut self){match self{Self::Fast(e)=>e.reset_decoders(),Self::Proof(e)=>e.reset_decoders()}}
}
fn run(s:Arc<Shared>){let mut pending=None;while !stopped(&s){let Some(first)=pending.take().or_else(||next(&s))else{continue};let(t,style,assume)=match prepare(&first){Ok(v)=>v,Err(e)=>{publish(&s,first.generation,Err(e));continue}};let mut engine=match Render::new(&t,&style,first.mode,assume).and_then(|mut engine|{if first.mode==Mode::Fast&&first.sequence.as_ref().is_some_and(|k|k.proxies.is_none()){
 if let Ok(policy)=std::env::var("DOUNO_GPU_DECODE"){if policy=="auto"||policy=="strict"{if let Render::Fast(e)=&mut engine{e.enable_adaptive_d3d11(policy=="strict",&||s.generation.load(Ordering::Acquire)!=first.generation)?;}}else if policy!="off"{return Err(err("DOUNO_GPU_DECODE must be off, auto or strict"))}}
 }if first.mode==Mode::Fast&&first.sequence.as_ref().is_some_and(|k|k.proxies.is_none())&&std::env::var("DOUNO_CRAFT_TIMELINE").as_deref()==Ok("1"){
 if let Render::Fast(e)=&mut engine{e.enable_craft_timeline_preview()?;}
 }if first.sequence.as_ref().and_then(|k|k.proxies.as_ref()).is_some_and(|p|p.hardware()){match &mut engine{Render::Fast(e)=>e.enable_d3d11_preview()?,_=>return Err(err("Hardware proxy requires Fast preview"))}}Ok(engine)}){Ok(v)=>v,Err(e)=>{publish(&s,first.generation,Err(e));continue}};let mut req=first;loop{let result=engine.frame(&req,&s);if result.is_err(){engine.reset();}publish(&s,req.generation,result);let Some(r)=next(&s)else{break};if !same(&req,&r){pending=Some(r);break}req=r;}}}

#[cfg(test)]mod epoch_tests{use super::*;#[test]fn clear_epoch_forces_engine_replacement(){let p=Arc::new(Project::default());let request=|epoch|Request{p:p.clone(),sequence:None,shot:0,frame:0,mode:Mode::Fast,generation:1,epoch};assert!(same(&request(0),&request(0)));assert!(!same(&request(0),&request(1)));}}
