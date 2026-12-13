//! Native HDR A/V controller. Reuses the existing verified transport, audio
//! preparation lane and resident presenter, without HTTP or WebAudio.
//! The submitted/estimated audible cursor is not an optical measurement.
use super::*;
use cpal::traits::{DeviceTrait,StreamTrait};
use std::{collections::VecDeque,sync::Mutex,time::Instant};
const CAP:usize=32768;
static OWNER:AtomicBool=AtomicBool::new(false);
struct Admission;
impl Drop for Admission{fn drop(&mut self){OWNER.store(false,Ordering::Release);}}
fn admit()->Result<Admission>{OWNER.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).map_err(|_|err("Previous native A/V session still draining"))?;Ok(Admission)}
#[derive(Clone,Debug,Default)]
pub struct Snapshot{pub frame:u64,pub presented:u64,pub skipped:u64,pub underruns:u64,pub lock_misses:u64,pub ended:bool,pub error:Option<String>,pub loudness:Option<audio_loudness::LiveReading>}
#[derive(Default)]
struct Cursor {generation:AtomicU64,submitted:AtomicU64,end_ns:AtomicU64,lag:AtomicU64}
impl Cursor{
 // Only the device callback publishes. Readers skip a torn snapshot.
 fn publish(&self,submitted:u64,end:Duration,lag:u64){
    self.generation.fetch_add(1,Ordering::SeqCst);
    self.submitted.store(submitted,Ordering::SeqCst);
    self.end_ns.store(end.as_nanos().min(u64::MAX as u128) as u64,Ordering::SeqCst);
    self.lag.store(lag,Ordering::SeqCst);
    self.generation.fetch_add(1,Ordering::SeqCst);
 }
 fn read(&self,epoch:Instant)->Option<(u64,Instant,u64)>{
    let before=self.generation.load(Ordering::SeqCst);
    if before&1!=0{return None}
    let submitted=self.submitted.load(Ordering::SeqCst);
    let end=epoch.checked_add(Duration::from_nanos(self.end_ns.load(Ordering::SeqCst)))?;
    let lag=self.lag.load(Ordering::SeqCst);
    (before==self.generation.load(Ordering::SeqCst)).then_some((submitted,end,lag))
 }
}
struct Shared{cancel:AtomicBool,fault:AtomicBool,under:AtomicU64,cursor:Cursor,status:Mutex<Snapshot>,receipt:Mutex<Option<Value>>}
pub struct Session{shared:Arc<Shared>}
pub fn available()->bool{cfg!(windows)&&native_hdr_monitor::available()&&resident_hdr::requested()&&!OWNER.load(Ordering::Acquire)}
impl Session{
 pub fn start(journal:PathBuf,rev:u64,digest:String,first:u64,mix:sequence_audio::Mix)->Result<Self>{
  if !available(){return Err(err("Native resident HDR unavailable or previous session draining"))}let admission=admit()?;
  let shared=Arc::new(Shared{cancel:AtomicBool::new(false),fault:AtomicBool::new(false),under:AtomicU64::new(0),cursor:Default::default(),status:Mutex::new(Snapshot{frame:first,..Default::default()}),receipt:Mutex::new(None)});
  let s=shared.clone();std::thread::Builder::new().name("edit-native-av".into()).spawn(move||{
   let _admission=admission;
   if let Err(e)=run(&s,&journal,rev,&digest,first,mix){if !s.cancel.load(Ordering::Acquire){s.status.lock().unwrap().error=Some(e.to_string());}}
  })?;Ok(Self{shared})
 }
 pub fn snapshot(&self)->Snapshot{self.shared.status.lock().unwrap().clone()}
 pub fn take_receipt(&self)->Option<Value>{self.shared.receipt.lock().unwrap().take()}
}
impl Drop for Session{fn drop(&mut self){self.shared.cancel.store(true,Ordering::Release);}}
fn estimated_audible(submitted:u64,end:Option<Instant>,now:Instant)->u64{match end{Some(t)=>submitted.saturating_sub((t.saturating_duration_since(now).as_secs_f64()*48000.).ceil()as u64),None=>0}}
fn frame_at(clock:timebase::Clock,first:u64,total:u64,cursor:u64)->Result<u64>{
 let absolute=clock.boundary(first)?.checked_add(cursor).ok_or("Clock overflow")?;
 let(mut lo,mut hi)=(first,total);while lo+1<hi{let mid=lo+(hi-lo)/2;if clock.boundary(mid)?<=absolute{lo=mid}else{hi=mid}}Ok(lo)
}
fn run(s:&Arc<Shared>,j:&Path,rev:u64,digest:&str,first:u64,mix:sequence_audio::Mix)->Result<()>{
 let (total,doc)=luma_preview::verified_state(j,rev,digest)?;let clock=timebase::Clock::new(doc.sequence.profile.fps)?;let origin=clock.boundary(first)?;let duration=clock.span(first,total)?;
 let mut transport=hdr_async::Transport::native();let generation="00000000-0000-0000-0000-000000000001";
 let admission=transport.start(j,rev,digest.into(),generation.into(),first)?;let cap=admission["max_batch"].as_u64().ok_or("Invalid native batch capacity")?.min(4)as u32;
 if cap==0||duration==0{return Err(err("Empty native A/V"))}
 let(device,cfg)=playback::output_device()?;let cb=s.clone();let fault=s.clone();
 let (mut writer,mut reader)=douno_linear_render::spsc_pcm::channel(CAP)?;
 let epoch=Instant::now();let mut sent=0u64;let mut audible=0u64;
 let stream=device.build_output_stream(&cfg,move|data:&mut[f32],info:&cpal::OutputCallbackInfo|{
  data.fill(0.);if cb.cancel.load(Ordering::Acquire)||cb.fault.load(Ordering::Acquire){return}
  let lag=info.timestamp().playback.duration_since(&info.timestamp().callback).map(|v|(v.as_secs_f64()*48000.).round()as u64).unwrap_or(0);
  let want=(data.len()/2).min(duration.saturating_sub(sent)as usize);
  let got=reader.pop_interleaved(&mut data[..want*2]);
  if got>0{
   sent+=got as u64;
   let end=epoch.elapsed()+Duration::from_secs_f64((lag+got as u64)as f64/48000.);
   cb.cursor.publish(sent,end,lag);
  }
  if got<want{cb.under.fetch_add(1,Ordering::Relaxed);}
 },move|_|{fault.fault.store(true,Ordering::Release)},None)?;
 let mut next=first;let mut release=first;let mut pending=false;let mut windows:VecDeque<(u64,u64)>=VecDeque::new();let mut rows=VecDeque::new();let mut requested=None;let mut last=None;let mut started=false;let mut finished=None;let mut held=None;let mut loudness_invalid=false;let mut progress=Instant::now();
 loop{
  if s.cancel.load(Ordering::Acquire){return Ok(())}if s.fault.load(Ordering::Acquire){return Err(err("Native audio device failed"))}
  if let Some(receipt)=transport.native_receipt(generation)?{requested=None;progress=Instant::now();if receipt["skipped"]!=true{let mut st=s.status.lock().unwrap();st.presented+=1;drop(st);*s.receipt.lock().unwrap()=Some(receipt);}else{s.status.lock().unwrap().skipped+=1;}}
  if pending&&held.is_none(){if let Some(window)=transport.native_take(generation)?{held=Some(window);progress=Instant::now();}}
  // A decoded window is admitted only when the bounded ring has enough credit.
  if let Some((start,end,pcm,readings))=held.take(){
   if pcm.len()!=clock.bytes(start,end)?||pcm.len()/8>CAP{return Err(err("Native PCM window outside ring budget"))}
   let credit=writer.queued()+pcm.len()/8<=CAP;if !credit{held=Some((start,end,pcm,readings));}
   else{let mut scratch=[[0f32;2];256];for chunk in pcm.chunks(2048){let count=chunk.len()/8;for (dst,p) in scratch[..count].iter_mut().zip(chunk.chunks_exact(8)){let l=f32::from_le_bytes(p[..4].try_into().unwrap());let r=f32::from_le_bytes(p[4..].try_into().unwrap());if !l.is_finite()||!r.is_finite()||l.abs()>1.||r.abs()>1.{return Err(err("Invalid native PCM"))}*dst=[l,r];}if writer.push(&scratch[..count])!=count{return Err(err("Native PCM queue closed"))}}if let Some(r)=readings{rows.extend(r);}else{loudness_invalid=true;rows.clear();}windows.push_back((start,end));pending=false;}
  }
  if !started&&(windows.len()>=2||(!windows.is_empty()&&next==total&&!pending)){stream.play()?;started=true;}
  let Some((submitted,end,lag))=s.cursor.read(epoch)else{std::thread::yield_now();continue};
  audible=audible.max(estimated_audible(submitted,Some(end),Instant::now()));
  let queued=writer.queued();
  let frame=frame_at(clock,first,total,audible)?;
  if started&&requested.is_none(){
   // Retire only complete windows, after any outstanding presentation receipt.
   while windows.front().is_some_and(|(_,end)|*end<=frame){release=windows.pop_front().unwrap().1;}
   if windows.iter().any(|(a,b)|*a<=frame&&frame<*b)&&last.is_none_or(|f|frame>f){
    let left=clock.boundary(frame+1)?.saturating_sub(origin+audible);let ttl=(left*1000/48000).clamp(1,100)as u32;
    transport.show(generation,frame,ttl)?;s.status.lock().unwrap().skipped+=frame.saturating_sub(last.map_or(first,|f|f+1));requested=Some(frame);last=Some(frame);
   }
  }
  if !pending&&requested.is_none()&&windows.len()<2&&next<total{
   let count=(total-next).min(cap as u64)as u32;
   if clock.span(next,next+count as u64)? as usize+queued<=CAP{
    transport.submit(generation,next,count,release,mix.clone())?;next+=count as u64;pending=true;progress=Instant::now();
   }
  }
  {let mut st=s.status.lock().unwrap();st.frame=frame;st.underruns=s.under.load(Ordering::Relaxed);st.lock_misses=0;if loudness_invalid{st.loudness=None;}else{while rows.front().is_some_and(|r|r.end_frame<=audible){st.loudness=rows.pop_front();}}}
  if submitted==duration&&started{
   let t=*finished.get_or_insert_with(Instant::now);
   if t.elapsed()>=Duration::from_secs_f64(lag as f64/48000.+0.02){let mut st=s.status.lock().unwrap();st.frame=total-1;st.ended=true;if !loudness_invalid{while rows.front().is_some_and(|r|r.end_frame<=duration){st.loudness=rows.pop_front();}}return Ok(())}
  }
  if progress.elapsed()>Duration::from_secs(180){return Err(err("Native A/V preparation or presentation deadline"))}
  std::thread::sleep(Duration::from_millis(2));
 }
}
#[test]fn native_av_fractional_clock_boundaries(){let c=timebase::Clock::new(douno_core::time::Rate::FPS_29_97).unwrap();let first=17;for f in first+1..100{let at=c.span(first,f).unwrap();assert_eq!(frame_at(c,first,100,at-1).unwrap(),f-1);assert_eq!(frame_at(c,first,100,at).unwrap(),f);}}

#[test]fn native_av_admission_is_exclusive(){let a=admit().unwrap();assert!(admit().is_err());drop(a);let b=admit().unwrap();drop(b);}

#[test]fn native_av_audible_tail_advances_without_new_pcm(){let now=Instant::now();let end=now+Duration::from_millis(100);assert_eq!(estimated_audible(4800,Some(end),now),0);assert!((estimated_audible(4800,Some(end),now+Duration::from_millis(50))as i64-2400).abs()<=1);assert_eq!(estimated_audible(4800,Some(end),end),4800);}

#[test]
fn native_clock_and_callback_ring(){
 let epoch=Instant::now();let cursor=Cursor::default();
 let (mut tx,mut rx)=douno_linear_render::spsc_pcm::channel(CAP).unwrap();
 assert_eq!(tx.push(&[[0.25,-0.25];512]),512);
 let mut data=[0.;2048];let got=rx.pop_interleaved(&mut data);
 assert_eq!(got,512);assert_eq!(tx.queued(),0);
 assert!(data[1024..].iter().all(|v|*v==0.));
 cursor.publish(got as u64,Duration::from_millis(12),64);
 let (n,end,lag)=cursor.read(epoch).unwrap();
 assert_eq!((n,lag),(512,64));assert_eq!(estimated_audible(n,Some(end),end),512);
 cursor.generation.store(3,Ordering::SeqCst);assert!(cursor.read(epoch).is_none());
}
