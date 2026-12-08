//! Batch-scoped verified snapshot and bounded A/V scheduling. No OS immutability claim.
#![forbid(unsafe_code)]
use super::*;
use std::time::Instant;
pub(crate) struct MediaLease{
 journal:PathBuf,pub(crate) doc:migration::Document,pub(crate) original:Project,pub(crate) status:commands::Status,
 pub(crate) frames:u64,pub(crate) input:String,
}
impl MediaLease{
 pub(crate) fn acquire(j:&Path,rev:u64,digest:&str,start:u64,count:u32)->Result<Self>{
  if !(1..=8).contains(&count){return Err(err("A/V batch requires 1–8 frames"))}
  let journal=fs::canonicalize(j)?;let (doc,original,status)=commands::render_snapshot(&journal)?;
  if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale A/V lease revision"))}
  if doc.sequence.profile.fps!=douno_core::Rational::FPS_30{return Err(err("A/V requires 30 fps"))}
  let frames:u64=doc.sequence.frames.try_into()?;
  if !(1..=MAX_FRAMES).contains(&frames)||start.checked_add(count as u64).is_none_or(|end|end>frames){return Err(err("A/V range outside sequence"))}
  let input=fingerprint(&original)?;
  if input!=doc.dependencies_sha256{return Err(err("A/V lease dependencies changed"))}
  Ok(Self{journal,doc,original,status,frames,input})
 }
 /// Full byte check before publishing. Journal snapshot is read again under its
 /// existing lock. No mtime-only trust, cross-batch reuse or permanent lease.
 pub(crate) fn finish(&self)->Result<()>{
  let (doc,original,status)=commands::render_snapshot(&self.journal)?;
  if status.revision!=self.status.revision||status.document_sha256!=self.status.document_sha256||doc.dependencies_sha256!=self.input||fingerprint(&original)?!=self.input{return Err(err("A/V lease invalidated before publication"))}
  Ok(())
 }
}
#[derive(Clone,Copy,Debug,Default,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub(crate) enum Policy{#[default] Adaptive,Serial,Parallel}
impl Policy{
 pub(crate) fn parallel(self,cold:bool,cores:usize)->bool{match self{Self::Serial=>false,Self::Parallel=>true,Self::Adaptive=>cold&&cores>=2}}
}
#[derive(Default)]
pub(crate) struct Scheduler{
 pub(crate) serial:u64,pub(crate) parallel:u64,pub(crate) failed:u64,pub(crate) last_join_us:u64,pub(crate) last_verify_us:u64,pub(crate) last_video_us:u64,pub(crate) last_audio_us:u64,pub(crate) last_parallel:bool,
}
impl Scheduler{
 pub(crate) fn stats(&self)->Value{json!({"serial_batches":self.serial,"parallel_batches":self.parallel,"failed_batches":self.failed,"last_join_us":self.last_join_us,"last_verify_us":self.last_verify_us,"last_video_us":self.last_video_us,"last_audio_us":self.last_audio_us,"last_parallel":self.last_parallel,"max_extra_threads_per_batch":1,"lease_scope":"batch_snapshot_full_boundary_verification"})}
}
pub(crate) fn elapsed(t:Instant)->u64{t.elapsed().as_micros().min(u64::MAX as u128)as u64}
#[cfg(test)]mod tests{use super::*;#[test]fn policy_avoids_warm_and_single_core_parallelism(){assert!(!Policy::Adaptive.parallel(false,8));assert!(!Policy::Adaptive.parallel(true,1));assert!(Policy::Adaptive.parallel(true,2));assert!(!Policy::Serial.parallel(true,16));assert!(Policy::Parallel.parallel(false,1));}}
