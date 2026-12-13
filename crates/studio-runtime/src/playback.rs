//! Native audio device session. The Studio PCM master is prepared on a worker.
//! One bounded ring buffer, sample-addressed seek, no Python or external player.
use super::*;
use cpal::traits::{DeviceTrait,HostTrait,StreamTrait};
use std::{sync::Mutex,time::Instant};
use douno_linear_render::{audio_queue::{AudioQueue,decode_pcm},transport_control::{TransportControl,BlockStats}};
const CAP:usize=16_384;
const RATE:u64=48_000;
#[derive(Clone,Debug)]pub struct Clock{pub ready:bool,pub playing:bool,pub ended:bool,pub frame:u64,pub underruns:u64,pub callback_lock_misses:u64,pub rejected_blocks:u64,pub pcm_stats:BlockStats,pub error:Option<String>}
struct State{queue:AudioQueue,cursor:u64,anchor:u64,audible:u64,epoch:u64,ready:bool,playing:bool,ended:bool,started:bool,deadline:Option<Instant>,error:Option<String>}
impl State{fn seek(&mut self,sample:u64,play:bool){self.queue.clear();self.cursor=sample;self.anchor=sample;self.audible=sample;self.epoch=self.epoch.wrapping_add(1);self.playing=play;self.ended=false;self.started=false;self.deadline=None;}}
pub struct Session{state:Arc<Mutex<State>>,runner:Runner,total:u64,underruns:Arc<AtomicU64>,contention:Arc<AtomicU64>,rejected:Arc<AtomicU64>,control:Arc<TransportControl>,handle:Option<std::thread::JoinHandle<()>>}
impl Session{
 pub fn start(p:Arc<Project>,cache:PathBuf,frame:u64)->Result<Self>{let total=validate(&p)?*SPF;if frame>=total/SPF{return Err(err("Playback position outside sequence"))}let anchor=frame*SPF;let state=Arc::new(Mutex::new(State{queue:AudioQueue::new(CAP),cursor:anchor,anchor,audible:anchor,epoch:0,ready:false,playing:true,ended:false,started:false,deadline:None,error:None}));let runner=Runner::default();let underruns=Arc::new(AtomicU64::new(0));let contention=Arc::new(AtomicU64::new(0));let rejected=Arc::new(AtomicU64::new(0));let control=Arc::new(TransportControl::default());let worker_control=control.clone();let misses=contention.clone();let reject=rejected.clone();let st=state.clone();let r=runner.clone();let u=underruns.clone();let handle=std::thread::spawn(move||{if let Err(e)=work(p,&cache,&r,st.clone(),u,misses,reject,worker_control,total){if !r.cancel.load(Ordering::Acquire){let mut q=st.lock().unwrap();q.error=Some(e.to_string());q.playing=false;}}});Ok(Self{state,runner,total,underruns,contention,rejected,control,handle:Some(handle)})}
 pub fn play_at(&self,frame:u64)->Result<()>{if frame>=self.total/SPF{return Err(err("Playback position outside sequence"))}let mut q=self.state.lock().unwrap();if self.control.device_fault(){return Err(err("Native audio device failed"))}if let Some(e)=&q.error{return Err(err(e.clone()))}q.seek(frame*SPF,true);Ok(())}
 pub fn pause(&self){let mut q=self.state.lock().unwrap();q.playing=false;let at=q.audible;q.seek(at,false);}
 pub fn shutdown(mut self){self.runner.cancel.store(true,Ordering::Release);if let Some(j)=self.handle.take(){let _=j.join();}}
 pub fn clock(&self)->Clock{let q=self.state.lock().unwrap();Clock{ready:q.ready,playing:q.playing,ended:q.ended,frame:(q.audible/SPF).min(self.total/SPF-1),underruns:self.underruns.load(Ordering::Relaxed),callback_lock_misses:self.contention.load(Ordering::Relaxed),rejected_blocks:self.rejected.load(Ordering::Relaxed),pcm_stats:self.control.stats(),error:q.error.clone().or_else(||self.control.device_fault().then(||"Native audio device failed".into()))}}
}
impl Drop for Session{fn drop(&mut self){self.runner.cancel.store(true,Ordering::Release);}}
fn work(p:Arc<Project>,cache:&Path,r:&Runner,state:Arc<Mutex<State>>,drops:Arc<AtomicU64>,misses:Arc<AtomicU64>,reject:Arc<AtomicU64>,control:Arc<TransportControl>,total:u64)->Result<()> {
 let (device,cfg)=output_device()?;
 let scratch=Temp::new(&env::temp_dir())?;let pcm=scratch.0.join("playback.raw");if audio_mix::premix(&p,&pcm,cache,r,2048)?!=total{return Err(err("Playback master duration mismatch"))}let file=File::open(pcm)?;
 play_raw(file,r,state,drops,misses,reject,control,total,device,cfg,None,false)
}
pub(crate) fn output_device()->Result<(cpal::Device,cpal::StreamConfig)>{
 let device=cpal::default_host().default_output_device().ok_or_else(||err("No audio device"))?;
 let cfg=device.supported_output_configs()?.find(|c|c.channels()==2&&c.sample_format()==cpal::SampleFormat::F32&&c.min_sample_rate().0<=RATE as u32&&c.max_sample_rate().0>=RATE as u32).ok_or_else(||err("Audio device needs 48 kHz stereo f32 support"))?.with_sample_rate(cpal::SampleRate(RATE as u32)).config();
 Ok((device,cfg))
}
/// Play the already verified journal mix using the existing bounded PCM queue.
pub fn audition_raw(path:&Path,total:u64,r:&Runner,meter:Arc<crate::audio_meter::Meter>)->Result<()> {
 r.check()?;if total==0||fs::metadata(path)?.len()!=total.checked_mul(8).ok_or("PCM length overflow")?{return Err(err("Invalid audition PCM length"))}
 let (device,cfg)=output_device()?;
 let state=Arc::new(Mutex::new(State{queue:AudioQueue::new(CAP),cursor:0,anchor:0,audible:0,epoch:0,ready:false,playing:true,ended:false,started:false,deadline:None,error:None}));
 play_raw(File::open(path)?,r,state,Arc::new(AtomicU64::new(0)),Arc::new(AtomicU64::new(0)),Arc::new(AtomicU64::new(0)),Arc::new(TransportControl::default()),total,device,cfg,Some(meter),true)?;
 r.check()
}
#[allow(clippy::too_many_arguments)]
fn play_raw(mut file:File,r:&Runner,state:Arc<Mutex<State>>,drops:Arc<AtomicU64>,misses:Arc<AtomicU64>,reject:Arc<AtomicU64>,control:Arc<TransportControl>,total:u64,device:cpal::Device,cfg:cpal::StreamConfig,meter:Option<Arc<crate::audio_meter::Meter>>,stop_at_end:bool)->Result<()> {
 let mut tap=crate::audio_meter::Tap::default();let meter_start=Instant::now();
 let feeder_meter=meter.clone();let mut loudness=feeder_meter.as_ref().map(|_|crate::audio_loudness::LiveAnalyzer::default());
 let st=state.clone();let fault=control.clone();let cb=control.clone();let cancel=r.cancel.clone();let stream=device.build_output_stream(&cfg,move|data:&mut[f32],info:&cpal::OutputCallbackInfo|{
  data.fill(0.);if cancel.load(Ordering::Acquire)||cb.device_fault(){return}let Ok(mut q)=st.try_lock()else{misses.fetch_add(1,Ordering::Relaxed);if let Some(m)=&meter{m.miss();}return};if !q.playing{return}
  let now=Instant::now();if let Some(end)=q.deadline{if now>=end{q.audible=total;q.playing=false;q.ended=true;}else{q.audible=q.audible.max(total.saturating_sub((end.saturating_duration_since(now).as_secs_f64()*RATE as f64).ceil()as u64));}return}
  if !q.started{if q.queue.len()<(4096usize.min((total-q.cursor)as usize)){return}q.started=true;}
  let reported_lag=info.timestamp().playback.duration_since(&info.timestamp().callback);let lag=reported_lag.unwrap_or_default();let lag_samples=(lag.as_secs_f64()*RATE as f64).round() as u64;
  q.audible=q.audible.max(q.cursor.saturating_sub(lag_samples).max(q.anchor));let before=q.cursor;
  let want=(data.len()/2).min(usize::try_from(total.saturating_sub(q.cursor)).unwrap_or(usize::MAX));let got=q.queue.drain_interleaved(data,want);q.cursor+=got as u64;cb.record_block(want,got);if got<want{drops.fetch_add(1,Ordering::Relaxed);}
  let final_block=q.cursor==total;
  if final_block{q.deadline=Some(now+lag+Duration::from_secs_f64((q.cursor-before)as f64/RATE as f64));}
  drop(q);if let Some(meter)=&meter{let begin=Instant::now();tap.observe(&data[..got*2],meter,final_block);meter.delivery(got,want,reported_lag.map(|d|d.as_micros()as u64),begin.elapsed().as_nanos()as u64,meter_start.elapsed().as_micros()as u64);}
 },move|_|{fault.signal_device_fault();},None)?;
 stream.play()?;state.lock().unwrap().ready=true;let mut bytes=vec![0u8;4096*8];let mut decoded=vec![[0.0;2];4096];
 while !r.cancel.load(Ordering::Acquire){if control.device_fault(){return Err(err("Native audio device failed"))}let plan={let q=state.lock().unwrap();if q.error.is_some()||(stop_at_end&&q.ended){break}q.queue.plan(q.epoch,q.cursor,total,4096)};let Some(plan)=plan else{std::thread::sleep(Duration::from_millis(4));continue};let count=plan.count;file.seek(SeekFrom::Start(plan.at*8))?;file.read_exact(&mut bytes[..count*8])?;if !decode_pcm(&bytes[..count*8],&mut decoded[..count]){return Err(err("Invalid PCM block"))}let mut q=state.lock().unwrap();let(epoch,cursor)=(q.epoch,q.cursor);let at=plan.at;let accepted=q.queue.commit_frames(plan,epoch,cursor,&decoded[..count]);drop(q);if !accepted{reject.fetch_add(1,Ordering::Relaxed);}else if let (Some(m),Some(a))=(&feeder_meter,&mut loudness){m.feed_loudness(a,at,&decoded[..count]);}}
 drop(stream);Ok(())
}
#[cfg(test)]mod tests{use super::*;#[test]fn seek_flushes_and_reanchors(){let mut queue=AudioQueue::new(CAP);let plan=queue.plan(9,1,2,1).unwrap();let mut bytes=[0u8;8];bytes[..4].copy_from_slice(&0.2f32.to_le_bytes());bytes[4..].copy_from_slice(&0.3f32.to_le_bytes());assert!(queue.commit(plan,9,1,&bytes));let mut s=State{queue,cursor:1,anchor:0,audible:0,epoch:9,ready:true,playing:false,ended:true,started:true,deadline:Some(Instant::now()),error:None};s.seek(3200,true);assert!(s.queue.is_empty());assert_eq!((s.cursor,s.audible,s.anchor,s.epoch),(3200,3200,3200,10));assert!(s.playing&&!s.ended&&!s.started&&s.deadline.is_none());}}

#[cfg(test)]
#[test]
fn audio_meter_observes_drained_frames_not_underrun_padding(){
 let mut queue=AudioQueue::new(4);let plan=queue.plan(0,0,2,2).unwrap();
 assert!(queue.commit_frames(plan,0,0,&[[0.5,-0.25],[0.5,-0.25]]));
 let mut out=[0.;8];let got=queue.drain_interleaved(&mut out,4);
 assert_eq!(got,2);assert_eq!(out,[0.5,-0.25,0.5,-0.25,0.,0.,0.,0.]);
 let meter=crate::audio_meter::Meter::default();let mut tap=crate::audio_meter::Tap::default();
 tap.observe(&out[..got*2],&meter,true);let reading=meter.reading().unwrap();
 assert!((reading.rms[0]-0.5).abs()<1./32767.);assert!((reading.rms[1]-0.25).abs()<1./32767.);
 assert_eq!(reading.peak,reading.rms);
}
