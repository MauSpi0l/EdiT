//! Vendor-neutral scheduling policy; one video worker and at most one audio lane.
//! No changes to project resolution, timing, export or audio samples.
use serde::Serialize;
use std::collections::VecDeque;
#[derive(Clone,Debug,Serialize)]
pub(crate) struct Plan{pub logical_threads:usize,pub available_mib:Option<u64>,pub worker_threads:usize,pub parallel_cold_audio:bool,pub max_batch:u32,pub initial_batch:u32,pub audio_cache_mib:u64,pub block_cache_mib:u64,pub mode:&'static str}
impl Plan{
 pub fn choose(p:&douno_performance::Policy,serial:bool)->Self{
  let ram=p.available_mib.unwrap_or(1024);
  let max_batch=if ram<1024||p.logical_threads<=2{2}else if ram<4096||p.logical_threads<=4{4}else{8};
  let parallel=!serial&&p.worker_threads>=2&&p.logical_threads>=3&&ram>=2048;
  Self{logical_threads:p.logical_threads,available_mib:p.available_mib,worker_threads:if parallel{2}else{1},parallel_cold_audio:parallel,max_batch,initial_batch:2.min(max_batch),audio_cache_mib:(p.proxy_mib/4).clamp(64,256),block_cache_mib:(p.cache_mib/3).clamp(8,32),mode:if serial{"serial_reference"}else{"adaptive"}}
 }
 pub fn detect()->Self{Self::choose(&douno_performance::detect(),std::env::var("DOUNO_AV_SCHEDULER").as_deref()==Ok("serial"))}
}
#[derive(Default)]pub(crate) struct Metrics{samples:VecDeque<u64>,frames:u64,us:u64,parallel:u64,serial:u64,late:u64}
impl Metrics{
 #[cfg(test)]pub fn observe(&mut self,count:u32,us:u64,parallel:bool){self.observe_rate(count,us,parallel,douno_core::Rational::FPS_30)}
 pub fn observe_rate(&mut self,count:u32,us:u64,parallel:bool,rate:douno_core::Rational){if self.samples.len()==128{self.samples.pop_front();}self.samples.push_back(us);self.frames=self.frames.saturating_add(u64::from(count));self.us=self.us.saturating_add(us);if parallel{self.parallel=self.parallel.saturating_add(1)}else{self.serial=self.serial.saturating_add(1)}if u128::from(us)*u128::from(rate.num)>u128::from(count)*1_000_000*u128::from(rate.den){self.late=self.late.saturating_add(1)}}
 pub fn report(&self)->serde_json::Value{let mut s:Vec<_>=self.samples.iter().copied().collect();s.sort_unstable();let pct=|p:usize|s.get((s.len()*p).div_ceil(100).saturating_sub(1)).copied();serde_json::json!({"scope":"backend_batch_preparation_not_physical_playback","observations":s.len(),"p50_us":pct(50),"p95_us":pct(95),"p99_us":pct(99),"processed_frames":self.frames,"preparation_us":self.us,"processing_fps":if self.us==0{0.0}else{self.frames as f64*1_000_000.0/self.us as f64},"parallel_batches":self.parallel,"serial_batches":self.serial,"batches_over_media_duration":self.late})}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn vendor_neutral_limits(){let a=Plan::choose(&douno_performance::choose(2,Some(512)),false);assert_eq!(a.max_batch,2);assert!(!a.parallel_cold_audio);let b=Plan::choose(&douno_performance::choose(8,Some(8192)),false);assert!(b.parallel_cold_audio);assert_eq!(b.max_batch,8);assert_eq!(b.worker_threads,2);assert!(!Plan::choose(&douno_performance::choose(32,Some(32768)),true).parallel_cold_audio);assert!(!Plan::choose(&douno_performance::choose(8,None),false).parallel_cold_audio);}
 #[test]fn metrics_bounded(){let mut m=Metrics::default();for _ in 0..200{m.observe(2,70000,true)}let r=m.report();assert_eq!(r["observations"],128);assert_eq!(r["processed_frames"],400);assert_eq!(r["p95_us"],70000);assert_eq!(r["batches_over_media_duration"],200);}
}
