//! Bounded asynchronous HDR transport. One persistent video owner, one scoped
//! audio lane, at most two published windows. Present wins at frame boundaries.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::VecDeque,sync::{Mutex,Condvar},thread::{self,JoinHandle},time::Instant};
type Mix=sequence_audio::Mix;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]struct Window{start:u64,end:u64}
struct Job{window:Window,mix:Mix}
struct Ready{window:Window,pcm:Vec<u8>,loudness:Option<Vec<audio_loudness::LiveReading>>}
// Constant-size full-generation histogram. 100us bins through 1s;
// overflow quantiles conservatively use the observed maximum, never drop samples.
#[derive(Debug)]
struct DeadlineStats{bins:std::collections::BTreeMap<u16,u64>,count:u64,over:u64,max:u64,total:u128}
impl Default for DeadlineStats{fn default()->Self{Self{bins:std::collections::BTreeMap::new(),count:0,over:0,max:0,total:0}}}
impl DeadlineStats{
 fn observe(&mut self,us:u64,num:u32,den:u32,frames:u32){
  let bucket=(us.div_ceil(100)).min(10000)as u16;*self.bins.entry(bucket).or_default()+=1;
  self.count+=1;self.max=self.max.max(us);self.total+=u128::from(us);
  if u128::from(us)*u128::from(num)>1_000_000u128*u128::from(den)*u128::from(frames){self.over+=1;}
 }
 fn upper(&self,p:u64)->Option<u64>{if self.count==0{return None}let target=(u128::from(self.count)*u128::from(p)).div_ceil(100);let mut seen=0u128;
  for(&i,&n)in &self.bins{seen+=u128::from(n);if seen>=target{return Some(if i==10000{self.max}else{(i as u64*100).min(self.max)})}}None
 }
 fn report(&self)->Value{json!({"samples":self.count,"over_budget":self.over,"p95_upper_us":self.upper(95),"p99_upper_us":self.upper(99),"max_us":(self.count>0).then_some(self.max),"mean_us":if self.count>0{Some((self.total/self.count as u128)as u64)}else{None}})}
}
#[derive(Default)]struct Queue{
 job:Option<Job>,preparing:bool,ready:Option<Ready>,windows:VecDeque<Window>,next:u64,
 show:Option<(u64,Instant,Duration)>,showing:bool,receipt:Option<Value>,last_requested:Option<u64>,mix_identity:Option<String>,
 error:Option<String>,stopped:bool,video_us:VecDeque<u64>,present_us:VecDeque<u64>,queue_us:VecDeque<u64>,batch_us:VecDeque<u64>,
 full_video:DeadlineStats,full_present:DeadlineStats,full_window:DeadlineStats,full_verify:DeadlineStats,
 scope_pipe:DeadlineStats,scope_dispatch:DeadlineStats,scope_map:DeadlineStats,scope_issue:DeadlineStats,scope_compile_max_us:u64,scope_ready:u64,scope_pending:u64,scope_bytes:u64,
 prepared_frames:u64,presented:u64,recovery_skips:u64,priority_yields:u64,expired:u64,last_video:Option<Value>
}
struct Shared{q:Mutex<Queue>,wake:Condvar,cancel:AtomicBool}
fn error(e:impl std::fmt::Display)->String{e.to_string().chars().take(1024).collect()}
fn micros(t:Instant)->u64{t.elapsed().as_micros().min(u64::MAX as u128)as u64}
fn sample(v:&mut VecDeque<u64>,n:u64){if v.len()==128{v.pop_front();}v.push_back(n)}
fn percentile(v:&VecDeque<u64>,p:usize)->Option<u64>{let mut s:Vec<_>=v.iter().copied().collect();s.sort_unstable();s.get((s.len()*p).div_ceil(100).saturating_sub(1)).copied()}
fn live(s:&Shared)->Result<()>{if s.cancel.load(Ordering::Acquire){Err(err("HDR generation cancelled"))}else{Ok(())}}
fn fail(s:&Shared,e:impl std::fmt::Display){let mut q=s.q.lock().unwrap();q.error=Some(error(e));q.job=None;q.ready=None;q.show=None;q.receipt=None;q.windows.clear();q.preparing=false;q.showing=false;s.cancel.store(true,Ordering::Release);s.wake.notify_all();}
impl Queue{
 fn reserve(&mut self,start:u64,count:u32,release:u64,total:u64,cap:u32,mix:Mix)->Result<()>{
  if self.preparing||self.job.is_some()||self.ready.is_some(){return Err(err("HDR preparation queue full"))}
  let end=start.checked_add(u64::from(count)).ok_or("HDR window overflow")?;
  if start!=self.next||count==0||count>cap||end>total||release>start{return Err(err("Noncontiguous HDR window or capacity exceeded"))}
  // A client may release only complete old windows. Keep at most current + next.
  if self.windows.iter().any(|w|release>w.start&&release<w.end){return Err(err("Partial HDR window release"))}
  let remaining=self.windows.iter().filter(|w|w.end>release).count();
  if remaining>1||self.show.is_some_and(|(f,_,_)|f<release)||self.showing||self.receipt.as_ref().and_then(|r|r["frame"].as_u64()).is_some_and(|f|f<release){return Err(err("HDR window still in use"))}
  let identity=key(&mix)?;if self.mix_identity.as_ref().is_some_and(|v|v!=&identity){return Err(err("HDR mix changed; start a new generation"))}self.mix_identity=Some(identity);
  self.windows.retain(|w|w.end>release);self.next=end;self.job=Some(Job{window:Window{start,end},mix});Ok(())
 }
 fn request_show(&mut self,frame:u64,ttl_ms:u32)->Result<()>{
  if !(1..=100).contains(&ttl_ms){return Err(err("HDR presentation deadline outside bounds"))}
  if self.show.is_some()||self.showing||self.receipt.is_some(){return Err(err("HDR presentation queue full"))}
  if !self.windows.iter().any(|w|frame>=w.start&&frame<w.end)||self.last_requested.is_some_and(|f|frame<=f){return Err(err("HDR frame not published or not monotonic"))}
  self.last_requested=Some(frame);self.show=Some((frame,Instant::now(),Duration::from_millis(u64::from(ttl_ms))));Ok(())
 }
}
struct Identity{journal:PathBuf,rev:u64,digest:String,total:u64,w:usize,h:usize,clock:timebase::Clock,scene:Option<chromium_layers::Configured>,first:u64}
fn take_present(s:&Shared,priority:bool)->Result<Option<u64>>{
 live(s)?;let mut q=s.q.lock().unwrap();live(s)?;
 let Some((frame,queued,ttl))=q.show.take()else{return Ok(None)};sample(&mut q.queue_us,micros(queued));if priority{q.priority_yields+=1;}
 if queued.elapsed()>=ttl{q.expired+=1;q.receipt=Some(json!({"frame":frame,"skipped":true,"reason":"queue_deadline"}));s.wake.notify_all();return Ok(None)}
 q.showing=true;Ok(Some(frame))
}
fn present_one(s:&Shared,id:&Identity,monitor:&mut native_hdr_monitor::Monitor,priority:bool)->Result<bool>{
 let Some(frame)=take_present(s,priority)?else{return Ok(false)};
 live(s)?;let t=Instant::now();let receipt=monitor.present(&id.journal,id.rev,&id.digest,frame)?;
 live(s)?;let mut q=s.q.lock().unwrap();q.showing=false;if receipt["skipped"]==true{q.recovery_skips+=1;}else{q.presented+=1;}let us=micros(t);sample(&mut q.present_us,us);if receipt["skipped"]!=true{q.full_present.observe(us,id.clock.rate.num,id.clock.rate.den,1);}if let Some(sc)=receipt.get("scope_sample"){let rate=id.clock.rate;
  if let Some(v)=sc["pipe_roundtrip_us"].as_u64(){q.scope_pipe.observe(v,rate.num,rate.den,1);}
  if sc["ready"]==true{q.scope_ready+=1;q.scope_bytes+=sc["readback_bytes"].as_u64().unwrap_or(0);q.scope_compile_max_us=q.scope_compile_max_us.max(sc["compile_and_setup_us"].as_u64().unwrap_or(0));
   if let Some(v)=sc["dispatch_gpu_ns"].as_u64(){q.scope_dispatch.observe(v.div_ceil(1000),rate.num,rate.den,1);}
   if let Some(v)=sc["map_us"].as_u64(){q.scope_map.observe(v,rate.num,rate.den,1);}
   if let Some(v)=sc["issue_us"].as_u64(){q.scope_issue.observe(v,rate.num,rate.den,1);}
  }else{q.scope_pending+=1;}
 }q.receipt=Some(receipt);s.wake.notify_all();Ok(true)
}
fn prepare(s:&Shared,id:&Identity,monitor:&mut native_hdr_monitor::Monitor,audio:&mut luma_av::Audio,loudness:&mut Option<audio_loudness::LiveAnalyzer>,job:Job)->Result<()>{
 let w=job.window;let count=(w.end-w.start)as u32;
 // One authoritative source verification before work, and again before publication.
 let start=Instant::now();live(s)?;let verify_start=Instant::now();if luma_preview::verified(&id.journal,id.rev,&id.digest)?!=id.total{return Err(err("HDR source identity changed"))}
 let verify_before=micros(verify_start);
 let (pcm,readings)=thread::scope(|scope|->Result<(Vec<u8>,Option<Vec<audio_loudness::LiveReading>>)>{
  let lane=scope.spawn(||->Result<(Vec<u8>,Option<Vec<audio_loudness::LiveReading>>)>{
   let pcm=audio.hdr_pcm_verified(&id.journal,id.rev,&id.digest,w.start,count,job.mix,id.total,id.clock)?;
   let offset=id.clock.boundary(w.start)?.checked_sub(id.clock.boundary(id.first)?).ok_or("Loudness origin")?;
   let readings=loudness.as_mut().and_then(|a|a.feed_bytes(offset,&pcm).ok());
   if readings.is_none(){*loudness=None;}
   Ok((pcm,readings))
  });
  for frame in w.start..w.end{
   live(s)?;present_one(s,id,monitor,true)?;
   let timer=Instant::now();let receipt=monitor.prepare_verified(&id.journal,id.rev,&id.digest,frame,1,id.total,id.w,id.h)?;
   {let mut q=s.q.lock().unwrap();let us=micros(timer);sample(&mut q.video_us,us);q.full_video.observe(us,id.clock.rate.num,id.clock.rate.den,1);q.last_video=Some(receipt);}
  }
  // Serve ready presentations even if the independent PCM lane is still busy.
  while !lane.is_finished(){live(s)?;if !present_one(s,id,monitor,true)?{let q=s.q.lock().unwrap();let _wait=s.wake.wait_timeout(q,Duration::from_millis(3)).unwrap();}}
  lane.join().map_err(|_|err("HDR audio lane panicked"))?
 })?;
 live(s)?;let verify_end=Instant::now();if pcm.len()!=id.clock.bytes(w.start,w.end)?||luma_preview::verified(&id.journal,id.rev,&id.digest)?!=id.total{return Err(err("HDR A/V publication identity changed"))}
 let mut q=s.q.lock().unwrap();if s.cancel.load(Ordering::Acquire){return Err(err("HDR generation cancelled"))}
 q.preparing=false;q.prepared_frames+=u64::from(count);let us=micros(start);sample(&mut q.batch_us,us);q.full_window.observe(us,id.clock.rate.num,id.clock.rate.den,count);q.full_verify.observe(verify_before.saturating_add(micros(verify_end)),id.clock.rate.num,id.clock.rate.den,count);q.ready=Some(Ready{window:w,pcm,loudness:readings});s.wake.notify_all();
 Ok(())
}
fn run(s:Arc<Shared>,mut id:Identity){
 let mut monitor=native_hdr_monitor::Monitor::default();monitor.set_scene(id.scene.take());let mut audio=luma_av::Audio::default();let mut loudness=Some(audio_loudness::LiveAnalyzer::default());
 let result=(||->Result<()>{
  loop{
   if s.cancel.load(Ordering::Acquire){return Ok(())}
   if present_one(&s,&id,&mut monitor,false)?{continue}
   let job={let mut q=s.q.lock().unwrap();while !s.cancel.load(Ordering::Acquire)&&q.job.is_none()&&q.show.is_none(){q=s.wake.wait(q).unwrap();}
    if s.cancel.load(Ordering::Acquire){return Ok(())}if q.show.is_some(){continue}let job=q.job.take();q.preparing=job.is_some();job};
   if let Some(job)=job{prepare(&s,&id,&mut monitor,&mut audio,&mut loudness,job)?;}
  }
 })();
 if let Err(e)=result{if !s.cancel.load(Ordering::Acquire){fail(&s,e)}}
 monitor.clear();let mut q=s.q.lock().unwrap();q.stopped=true;q.preparing=false;q.showing=false;s.wake.notify_all();
}
struct Session{generation:String,id:Arc<Shared>,thread:JoinHandle<()>,total:u64,cap:u32,rate:timebase::Clock,w:usize,h:usize}
#[derive(Default)]pub(crate) struct Transport{session:Option<Session>,join_on_drop:bool}
impl Transport{
 #[cfg(feature="native-audio")]pub(crate) fn native()->Self{Self{session:None,join_on_drop:true}}
 pub(crate) fn active(&self)->bool{self.session.as_ref().is_some_and(|s|!s.thread.is_finished())}
 pub(crate) fn cancel(&mut self){if let Some(s)=&self.session{s.id.cancel.store(true,Ordering::Release);let mut q=s.id.q.lock().unwrap();q.job=None;q.ready=None;q.show=None;q.receipt=None;q.windows.clear();s.id.wake.notify_all();}}
 pub(crate) fn start(&mut self,j:&Path,rev:u64,digest:String,generation:String,first:u64)->Result<Value>{
  if generation.len()!=36||!generation.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-'){return Err(err("Invalid HDR generation"))}
  if self.active(){return Err(err("Previous HDR generation still draining; retry after stop"))}
  if let Some(old)=self.session.take(){let _=old.thread.join();}
  resident_hdr::HdrRoute::configured()?;
  if !native_hdr_monitor::available(){return Err(err("Native HDR presenter unavailable"))}
  let(total,doc)=luma_preview::verified_state(j,rev,&digest)?;let(w,h)=(doc.sequence.profile.width as usize,doc.sequence.profile.height as usize);
  let cap=(native_hdr_monitor::Monitor::batch_limit(w,h)as u32).min(av_scheduler::Plan::detect().max_batch);
  if first>=total||cap==0{return Err(err("HDR generation outside sequence or memory budget"))}
  let clock=timebase::Clock::new(doc.sequence.profile.fps)?;
  let scene=chromium_layers::Configured::from_env(&doc,rev,&digest)?;
  if scene.is_some()&&!resident_hdr::requested(){return Err(err("Interactive Chromium requires EDIT_HDR_SURFACE=resident"))}
  let id=Identity{journal:j.to_path_buf(),rev,digest,total,w,h,clock,scene,first};
  let shared=Arc::new(Shared{q:Mutex::new(Queue{next:first,..Default::default()}),wake:Condvar::new(),cancel:AtomicBool::new(false)});
  let worker=shared.clone();let thread=thread::spawn(move||run(worker,id));
  self.session=Some(Session{generation:generation.clone(),id:shared,thread,total,cap,rate:clock,w,h});
  Ok(json!({"generation":generation,"max_batch":cap,"max_windows":2,"present_priority":"frame_boundary","scope":"logical scheduling, not physical playback"}))
 }
 fn get(&self,generation:&str)->Result<&Session>{let s=self.session.as_ref().ok_or("No HDR generation")?;if s.generation!=generation{return Err(err("Stale HDR generation"))}Ok(s)}
 pub(crate) fn stop(&mut self,generation:&str)->Result<Value>{self.get(generation)?;self.cancel();Ok(json!({"draining":self.active()}))}
 pub(crate) fn submit(&self,generation:&str,start:u64,count:u32,release:u64,mix:Mix)->Result<Value>{
  let s=self.get(generation)?;live(&s.id)?;let mut q=s.id.q.lock().unwrap();live(&s.id)?;q.reserve(start,count,release,s.total,s.cap,mix)?;s.id.wake.notify_all();Ok(json!({"accepted":start,"count":count}))
 }
 pub(crate) fn status(&self,generation:&str)->Result<Value>{
  let s=self.get(generation)?;let q=s.id.q.lock().unwrap();Ok(json!({"error":q.error,"stopped":q.stopped,"cancelled":s.id.cancel.load(Ordering::Acquire),"preparing":q.preparing||q.job.is_some(),"ready":q.ready.as_ref().map(|v|json!({"start":v.window.start,"count":v.window.end-v.window.start,"loudness":v.loudness})),"present_ready":q.receipt.as_ref().and_then(|v|v.get("frame")),"prepared_frames":q.prepared_frames,"present_acknowledgements":q.presented,"device_recovery_skips":q.recovery_skips,"priority_yields":q.priority_yields,"expired_present_tickets":q.expired,"last_video":q.last_video,"scope_telemetry":{"ready":q.scope_ready,"not_ready":q.scope_pending,"readback_bytes":q.scope_bytes,"compile_and_setup_max_us":(q.scope_ready>0).then_some(q.scope_compile_max_us),"pipe":q.scope_pipe.report(),"gpu_dispatch_us_rounded":q.scope_dispatch.report(),"map":q.scope_map.report(),"issue":q.scope_issue.report()},"video_p95_us":percentile(&q.video_us,95),"video_p99_us":percentile(&q.video_us,99),"present_p99_us":percentile(&q.present_us,99),"present_queue_p99_us":percentile(&q.queue_us,99),"batch_p95_us":percentile(&q.batch_us,95),"batch_p99_us":percentile(&q.batch_us,99),"e13_full_generation":{"frame_budget_us":1_000_000.0*f64::from(s.rate.rate.den)/f64::from(s.rate.rate.num),"rate":s.rate.rate,"width":s.w,"height":s.h,"video":q.full_video.report(),"present_ack":q.full_present.report(),"window_wall":q.full_window.report(),"source_verification":q.full_verify.report(),"physical_certified":false},"scope":"backend preparation and DXGI ACK, not physical display"}))
 }
 #[cfg(feature="native-audio")]
 pub(crate) fn native_take(&self,generation:&str)->Result<Option<(u64,u64,Vec<u8>,Option<Vec<audio_loudness::LiveReading>>)>>{
  let s=self.get(generation)?;let mut q=s.id.q.lock().unwrap();if let Some(e)=&q.error{return Err(err(e.clone()))}live(&s.id)?;
  Ok(q.ready.take().map(|r|{q.windows.push_back(r.window);(r.window.start,r.window.end,r.pcm,r.loudness)}))
 }
 #[cfg(feature="native-audio")]
 pub(crate) fn native_receipt(&self,generation:&str)->Result<Option<Value>>{
  let s=self.get(generation)?;let mut q=s.id.q.lock().unwrap();if let Some(e)=&q.error{return Err(err(e.clone()))}live(&s.id)?;Ok(q.receipt.take())
 }
 pub(crate) fn take(&self,generation:&str,start:u64)->Result<Vec<u8>>{
  let s=self.get(generation)?;live(&s.id)?;let mut q=s.id.q.lock().unwrap();live(&s.id)?;
  if q.ready.as_ref().is_none_or(|v|v.window.start!=start){return Err(err("HDR PCM not ready or wrong ticket"))}let ready=q.ready.take().unwrap();q.windows.push_back(ready.window);Ok(ready.pcm)
 }
 pub(crate) fn show(&self,generation:&str,frame:u64,ttl_ms:u32)->Result<Value>{let s=self.get(generation)?;live(&s.id)?;let mut q=s.id.q.lock().unwrap();live(&s.id)?;q.request_show(frame,ttl_ms)?;s.id.wake.notify_all();Ok(json!({"accepted":frame}))}
 pub(crate) fn take_show(&self,generation:&str,frame:u64)->Result<Value>{
  let s=self.get(generation)?;live(&s.id)?;let mut q=s.id.q.lock().unwrap();live(&s.id)?;
  if q.receipt.as_ref().and_then(|v|v["frame"].as_u64())!=Some(frame){return Err(err("HDR presentation receipt not ready"))}Ok(q.receipt.take().unwrap())
 }
}
impl Drop for Transport{fn drop(&mut self){self.cancel();if let Some(s)=self.session.take(){if self.join_on_drop||s.thread.is_finished(){let _=s.thread.join();}}}}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn window_credit_and_monotonic_frames(){
  let mut q=Queue{next:10,..Default::default()};q.reserve(10,2,10,30,2,Mix::default()).unwrap();
  assert!(q.reserve(12,2,10,30,2,Mix::default()).is_err());q.job=None;q.windows.push_back(Window{start:10,end:12});
  q.reserve(12,2,10,30,2,Mix::default()).unwrap();q.job=None;q.windows.push_back(Window{start:12,end:14});
  assert!(q.reserve(14,2,10,30,2,Mix::default()).is_err());assert!(q.reserve(14,2,11,30,2,Mix::default()).is_err());
  q.request_show(10,100).unwrap();assert!(q.reserve(14,2,12,30,2,Mix::default()).is_err());q.show=None;
  assert!(q.request_show(10,100).is_err());q.reserve(14,2,12,30,2,Mix::default()).unwrap();assert!(q.request_show(11,100).is_err());q.request_show(12,100).unwrap();
 }
 #[test]fn pending_pcm_cannot_present(){let mut q=Queue{next:2,ready:Some(Ready{window:Window{start:0,end:2},pcm:vec![],loudness:None}),..Default::default()};assert!(q.request_show(0,100).is_err());assert!(q.reserve(2,1,0,10,2,Mix::default()).is_err());let r=q.ready.take().unwrap();q.windows.push_back(r.window);q.request_show(0,100).unwrap();assert!(q.request_show(1,100).is_err());}
 #[test]fn priority_during_preparation_and_cancel(){
  let s=Arc::new(Shared{q:Mutex::new(Queue{next:2,preparing:true,windows:VecDeque::from([Window{start:0,end:2}]),..Default::default()}),wake:Condvar::new(),cancel:AtomicBool::new(false)});
  let worker=s.clone();let (entered,seen)=std::sync::mpsc::sync_channel(0);let (resume,go)=std::sync::mpsc::sync_channel(0);
  let t=thread::spawn(move||{entered.send(()).unwrap();go.recv().unwrap();assert_eq!(take_present(&worker,true).unwrap(),Some(1));});
  seen.recv().unwrap();{let mut q=s.q.lock().unwrap();q.request_show(1,100).unwrap();assert!(q.preparing);}
  resume.send(()).unwrap();t.join().unwrap();{let q=s.q.lock().unwrap();assert_eq!(q.priority_yields,1);assert!(q.showing);assert_eq!(q.queue_us.len(),1);}
  s.cancel.store(true,Ordering::Release);assert!(take_present(&s,true).is_err());
 }
 #[test]fn expired_ticket_never_reaches_presenter(){
  let s=Shared{q:Mutex::new(Queue{show:Some((4,Instant::now()-Duration::from_millis(5),Duration::from_millis(1))),..Default::default()}),wake:Condvar::new(),cancel:AtomicBool::new(false)};
  assert_eq!(take_present(&s,true).unwrap(),None);let q=s.q.lock().unwrap();assert_eq!(q.expired,1);assert_eq!(q.receipt.as_ref().unwrap()["skipped"],true);assert!(!q.showing);
 }
 #[test]fn full_generation_deadlines_and_overflow(){let mut d=DeadlineStats::default();assert!(d.upper(99).is_none());for _ in 0..198{d.observe(16000,60,1,1);}d.observe(16667,60,1,1);d.observe(2_000_000,60,1,1);assert_eq!(d.count,200);assert_eq!(d.over,2);assert_eq!(d.upper(99),Some(16000));assert_eq!(d.upper(100),Some(2_000_000));let mut w=DeadlineStats::default();w.observe(33333,60,1,2);w.observe(33334,60,1,2);assert_eq!(w.over,1);}
 #[test]fn unread_receipt_protects_window(){let mut q=Queue{next:4,windows:VecDeque::from([Window{start:0,end:2},Window{start:2,end:4}]),receipt:Some(json!({"frame":1})),..Default::default()};assert!(q.reserve(4,2,2,10,2,Mix::default()).is_err());q.receipt=None;assert!(q.reserve(4,2,2,10,2,Mix::default()).is_ok());}
 #[test]fn bounded_latency_samples(){let mut q=VecDeque::new();for n in 0..200{sample(&mut q,n)}assert_eq!(q.len(),128);assert_eq!(percentile(&q,99),Some(198));}
}
