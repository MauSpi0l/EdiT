//! Windowed PCM cache for bounded native A/V batches. Never substitutes
//! a different revision, mix or source dependency set.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::VecDeque,time::Instant};
const WINDOW:u64=32;
const MAX_WINDOWS:usize=2;
struct Window{start:u64,end:u64,identity:String,pcm:Vec<u8>}
#[derive(Default,Serialize)]
struct Stats{requests:u64,window_hits:u64,window_renders:u64,render_us:u64,last_batch_us:u64,last_video_us:u64,last_audio_us:u64}
#[derive(Default)]
pub struct Audio{cache:Option<Temp>,windows:VecDeque<Window>,stats:Stats,plan:Option<av_scheduler::Plan>,metrics:av_scheduler::Metrics}
fn bounds(frame:u64,total:u64)->(u64,u64){let a=frame/WINDOW*WINDOW;(a,(a+WINDOW).min(total))}
fn micros(t:Instant)->u64{t.elapsed().as_micros().min(u64::MAX as u128)as u64}
impl Audio{
 pub fn clear(&mut self){self.windows.clear();}
 fn plan(&mut self)->av_scheduler::Plan{self.plan.get_or_insert_with(av_scheduler::Plan::detect).clone()}
 pub(crate) fn policy(&mut self)->Value{json!(self.plan())}
 pub(crate) fn analyze(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,mut mix:sequence_audio::Mix,voice:bool,track:Option<String>)->Result<audio_intelligence::Advice>{
  if !(2..=900).contains(&count){return Err(err("Analysis requires 2–900 video frames"))}
  if mix.expected_revision.is_some_and(|v|v!=rev)||mix.expected_document_sha256.as_ref().is_some_and(|v|v!=digest){return Err(err("Stale analysis profile"))}
  mix.expected_revision=Some(rev);mix.expected_document_sha256=Some(digest.into());let(total,doc)=luma_preview::verified_state(j,rev,digest)?;let clock=timebase::Clock::new(doc.sequence.profile.fps)?;let end=start.checked_add(count as u64).ok_or("Analysis offset overflow")?;if end>total{return Err(err("Analysis outside sequence"))}let at=clock.boundary(start)?;let samples=clock.span(start,end)?;
  if self.cache.is_none(){self.cache=Some(Temp::new(&env::temp_dir())?)}let root=&self.cache.as_ref().unwrap().0;
  let scoped=if let Some(id)=track.as_deref(){sequence_audio::isolate_diagnostic(j,&mix,id)?}else{mix};
  let mut advice=audio_intelligence::recommend_sequence_budgeted(j,&root.join("sources"),&root.join("blocks"),at,samples,&scoped,voice,&Runner::default(),256,32)?;
  if track.is_some(){advice.warnings.push("Isolated track diagnostic; proposal is not a master-mix correction and cannot be applied to monitor master".into());}
  advice.diagnostic_track=track;Ok(advice)
 }
 pub fn stats(&self)->Value{json!({"requests":self.stats.requests,"window_hits":self.stats.window_hits,"window_renders":self.stats.window_renders,"render_us":self.stats.render_us,"last_batch_us":self.stats.last_batch_us,"last_video_us":self.stats.last_video_us,"last_audio_us":self.stats.last_audio_us,"resident_windows":self.windows.len(),"resident_pcm_bytes":self.windows.iter().map(|w|w.pcm.len()).sum::<usize>(),"window_frames":WINDOW,"max_windows":MAX_WINDOWS,"scheduler":self.plan,"preparation":self.metrics.report()})}
 fn ensure(&mut self,j:&Path,identity:&str,a:u64,z:u64,mix:&sequence_audio::Mix,plan:&av_scheduler::Plan,clock:timebase::Clock)->Result<()>{
  if mix.es_51(){return Err(err("Monitor A/V es estéreo; con master_layout 5.1 exporta la mezcla 5.1 o monitoriza en estéreo, no se reinterpretan 6 canales"))}
  if let Some(i)=self.windows.iter().position(|w|w.start==a&&w.end==z&&w.identity==identity){let w=self.windows.remove(i).unwrap();self.windows.push_back(w);self.stats.window_hits=self.stats.window_hits.saturating_add(1);return Ok(())}
  let timer=Instant::now();
  if self.cache.is_none(){self.cache=Some(Temp::new(&env::temp_dir())?)}
  let root=&self.cache.as_ref().unwrap().0;let unit=Temp::new(root)?;let raw=unit.0.join("audio.raw");let samples=clock.span(a,z)?;
  let receipt=sequence_audio::render_cached(j,&raw,&root.join("sources"),clock.boundary(a)?,samples,mix,&Runner::default(),plan.audio_cache_mib,&root.join("blocks"),plan.block_cache_mib)?;
  if receipt["revision"].as_u64()!=mix.expected_revision||receipt["document_sha256"].as_str()!=mix.expected_document_sha256.as_deref()||fs::metadata(&raw)?.len()!=samples*8{return Err(err("A/V PCM identity or length mismatch"))}
  let pcm=fs::read(&raw)?;let sha=format!("{:x}",Sha256::digest(&pcm));
  if pcm.len()!=samples as usize*8||sequence_audio::output_sha256(&receipt)!=Some(sha.as_str())||pcm.chunks_exact(4).any(|x|{let v=f32::from_le_bytes(x.try_into().unwrap());!v.is_finite()||v.abs()>1.}){return Err(err("A/V PCM failed integrity or amplitude check"))}
  while self.windows.len()>=MAX_WINDOWS{self.windows.pop_front();}
  self.windows.push_back(Window{start:a,end:z,identity:identity.into(),pcm});
  self.stats.window_renders=self.stats.window_renders.saturating_add(1);self.stats.render_us=self.stats.render_us.saturating_add(micros(timer));Ok(())
 }
 fn pcm(&mut self,j:&Path,identity:&str,start:u64,end:u64,total:u64,mix:&sequence_audio::Mix,plan:&av_scheduler::Plan,clock:timebase::Clock)->Result<(Vec<u8>,u64)>{
  let timer=Instant::now();let mut at=start;let mut pcm=Vec::with_capacity(clock.bytes(start,end)?);
  while at<end{
   let(a,z)=bounds(at,total);self.ensure(j,identity,a,z,mix,plan,clock)?;
   let w=self.windows.back().ok_or("Missing PCM window")?;let next=z.min(end);
   pcm.extend_from_slice(&w.pcm[clock.bytes(a,at)?..clock.bytes(a,next)?]);at=next;
  }
  Ok((pcm,micros(timer)))
 }
 /// PCM only for the native HDR monitor; no legacy RGB8 compositor invocation.
 pub(crate) fn hdr_pcm_verified(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,mut mix:sequence_audio::Mix,total:u64,clock:timebase::Clock)->Result<Vec<u8>>{
  if !(1..=8).contains(&count)||mix.expected_revision.is_some_and(|v|v!=rev)||mix.expected_document_sha256.as_ref().is_some_and(|v|v!=digest){return Err(err("Invalid HDR A/V request"))}
  mix.expected_revision=Some(rev);mix.expected_document_sha256=Some(digest.into());
  let journal=fs::canonicalize(j)?;let identity=key(&(&journal,&mix))?;
  let end=start.checked_add(count as u64).ok_or("HDR audio range overflow")?;if end>total{return Err(err("HDR audio outside sequence"))}
  let plan=self.plan();let(pcm,_)=self.pcm(&journal,&identity,start,end,total,&mix,&plan,clock)?;
  if pcm.len()!=clock.bytes(start,end)?{return Err(err("HDR PCM identity mismatch"))}
  Ok(pcm)
 }
 fn run(&mut self,j:&Path,batch:&mut luma_preview::Batch,rev:u64,digest:&str,start:u64,count:u32,mut mix:sequence_audio::Mix)->Result<(Vec<u8>,bool,timebase::Clock)>{
  if !(1..=8).contains(&count){return Err(err("A/V batch requires 1–8 frames"))}
  if mix.expected_revision.is_some_and(|v|v!=rev)||mix.expected_document_sha256.as_ref().is_some_and(|v|v!=digest){return Err(err("Stale A/V mix profile"))}
  mix.expected_revision=Some(rev);mix.expected_document_sha256=Some(digest.into());
  let journal=fs::canonicalize(j)?;let identity=key(&(&journal,&mix))?;
  let prepared=luma_preview::verified_state(&journal,rev,digest)?;let total=prepared.0;let clock=timebase::Clock::new(prepared.1.sequence.profile.fps)?;
  let end=start.checked_add(count as u64).ok_or("A/V range overflow")?;
  if end>total{return Err(err("A/V range outside sequence"))}
  let plan=self.plan();
  let cold=(start..end).any(|f|{let(a,z)=bounds(f,total);!self.windows.iter().any(|w|w.start==a&&w.end==z&&w.identity==identity)});
  let parallel=plan.parallel_cold_audio&&cold;
  // Both lanes share the verified revision. The existing single video worker
  // remains persistent; only one scoped audio task may run. No detached tasks.
  let ((mut video,video_total),video_us,(pcm,audio_us))=if parallel{
   std::thread::scope(|scope|->Result<_>{
    let audio=scope.spawn(||self.pcm(&journal,&identity,start,end,total,&mix,&plan,clock));
    let timer=Instant::now();let v=batch.render_for_av(&journal,rev,digest,start,count,prepared);let elapsed=micros(timer);
    let a=audio.join().map_err(|_|err("Audio worker panicked"))?;
    Ok((v?,elapsed,a?))
   })?
  }else{
   let timer=Instant::now();let v=batch.render_for_av(&journal,rev,digest,start,count,prepared)?;let elapsed=micros(timer);
   (v,elapsed,self.pcm(&journal,&identity,start,end,total,&mix,&plan,clock)?)
  };
  self.stats.last_video_us=video_us;self.stats.last_audio_us=audio_us;
  if video_total!=total||pcm.len()!=clock.bytes(start,end)?{return Err(err("A/V lane length or revision mismatch"))}
  // Atomic publication gate remains mandatory even for cache hits.
  batch.check_proxies()?;if luma_preview::verified(&journal,rev,digest)?!=total{return Err(err("A/V source or revision changed"))}
  video.extend_from_slice(&pcm);video[..4].copy_from_slice(b"LAV1");Ok((video,parallel,clock))
 }
 pub fn render(&mut self,j:&Path,batch:&mut luma_preview::Batch,rev:u64,digest:&str,start:u64,count:u32,mix:sequence_audio::Mix)->Result<Vec<u8>>{
  let t=Instant::now();let out=self.run(j,batch,rev,digest,start,count,mix);self.stats.last_batch_us=micros(t);
  match out{Ok((bytes,parallel,clock))=>{self.stats.requests=self.stats.requests.saturating_add(1);self.metrics.observe_rate(count,self.stats.last_batch_us,parallel,clock.rate);Ok(bytes)},Err(e)=>{self.clear();batch.clear();Err(e)}}
 }
}

#[cfg(test)]mod tests{use super::*;#[test]fn exact_ratio_and_window_bounds(){let c=timebase::Clock::new(douno_core::Rational::FPS_30).unwrap();assert_eq!(c.boundary(30).unwrap(),48000);assert_eq!(c.bytes(0,8).unwrap(),102400);assert_eq!(bounds(31,60),(0,32));assert_eq!(bounds(32,60),(32,60));assert_eq!(MAX_WINDOWS*c.bytes(0,WINDOW).unwrap(),819200);let n=timebase::Clock::new(douno_core::Rational::FPS_29_97).unwrap();assert_eq!(n.bytes(31,33).unwrap(),(n.boundary(33).unwrap()-n.boundary(31).unwrap())as usize*8);}}
