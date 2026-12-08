//! Bounded per-session preview cache, using the existing persistent compositor.
//! Preview pixels are not reference proof. Full dependency fingerprints are
//! checked before and after every batch, including all-cache-hit batches.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::VecDeque,time::Instant};
const MAX_COUNT:u32=8;
const MAX_BYTES:usize=12*1024*1024;
const MAX_ENTRIES:usize=16;
const HEADER:usize=32;
struct Entry{frame:u64,width:u32,height:u32,rgb:Vec<u8>}
#[derive(Default)]
struct Stats{completed:u64,failed:u64,cache_hits:u64,worker_frames:u64,worker_wait_us:u64,clone_bytes_avoided:u64}
fn append_frame(out:&mut Vec<u8>,geometry:&mut Option<(u32,u32)>,w:u32,h:u32,rgb:&[u8],count:u32)->Result<()>{
 if let Some(g)=*geometry{if g!=(w,h){return Err(err("Preview geometry changed"))}}
 else{out.reserve_exact(rgb.len()*count as usize);*geometry=Some((w,h));}
 out.extend_from_slice(rgb);Ok(())
}
#[derive(Default)]
pub struct Batch{
 key:Option<(u64,String)>,worker:preview::Session,frames:VecDeque<Entry>,bytes:usize,proxies:Option<Arc<luma_proxy::Set>>,stats:Stats,
}
pub(crate) fn verified(j:&Path,rev:u64,digest:&str)->Result<u64>{
 let (doc,original,status)=commands::render_snapshot(j)?;
 if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale preview revision"))}
 if doc.sequence.profile.fps!=douno_core::Rational::FPS_30{return Err(err("Preview requires 30 fps"))}
 if fingerprint(&original)?!=doc.dependencies_sha256{return Err(err("Preview source dependencies changed"))}
 let frames:u64=doc.sequence.frames.try_into()?;
 if !(1..=MAX_FRAMES).contains(&frames){return Err(err("Preview duration exceeds native limit"))}
 Ok(frames)
}
impl Batch{
 pub(crate) fn with_proxies(proxies:Option<Arc<luma_proxy::Set>>)->Self{Self{proxies,..Default::default()}}
 pub(crate) fn provider(&self)->&'static str{match &self.proxies{Some(p) if p.hardware()=>"verified_h264_proxy_d3d11va",Some(_)=>"verified_h264_proxy",None=>"original"}}
 pub(crate) fn lease_paths(&self)->Vec<PathBuf>{self.proxies.as_ref().map_or_else(Vec::new,|p|p.lease_paths())}
 pub(crate) fn check_proxies(&self)->Result<()>{if let Some(p)=&self.proxies{p.check()?}Ok(())}
 pub fn clear(&mut self){self.worker.clear();self.frames.clear();self.bytes=0;self.key=None;}
 pub(crate) fn stats(&self)->Value{json!({"completed_video_stages":self.stats.completed,"failed_video_stages":self.stats.failed,"cache_hits":self.stats.cache_hits,"worker_frames":self.stats.worker_frames,"worker_wait_us":self.stats.worker_wait_us,"rgb_clone_bytes_avoided":self.stats.clone_bytes_avoided,"resident_rgb_bytes":self.bytes,"resident_rgb_entries":self.frames.len(),"max_rgb_bytes":MAX_BYTES,"max_rgb_entries":MAX_ENTRIES,"wait_strategy":"generation_condvar","scope":"video stage only; counters persist across cache invalidation"})}
 fn get(&mut self,frame:u64)->Option<&Entry>{
  let i=self.frames.iter().position(|e|e.frame==frame)?;let e=self.frames.remove(i)?;
  self.frames.push_back(e);self.frames.back()
 }
 fn insert(&mut self,e:Entry){
  if e.rgb.len()>MAX_BYTES{return}
  while self.frames.len()>=MAX_ENTRIES||self.bytes+e.rgb.len()>MAX_BYTES{if let Some(old)=self.frames.pop_front(){self.bytes-=old.rgb.len()}else{break}}
  self.bytes+=e.rgb.len();self.frames.push_back(e);
 }
 fn run(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,verify_end:bool,leased_duration:Option<u64>)->Result<(Vec<u8>,u64)>{
  if !(1..=MAX_COUNT).contains(&count){return Err(err("Preview batch must contain 1–8 frames"))}
  let duration=if let Some(n)=leased_duration{n}else{let n=verified(j,rev,digest)?;self.check_proxies()?;n};
  if start.checked_add(count as u64).is_none_or(|end|end>duration){return Err(err("Preview batch outside sequence"))}
  if self.key.as_ref().is_none_or(|(r,h)|*r!=rev||h!=digest){self.clear();self.key=Some((rev,digest.into()));}
  let deadline=Instant::now()+Duration::from_secs(90);
  let mut out=vec![0u8;HEADER];let mut geometry=None;let mut hits=0u32;let mut opens=0u32;
  for frame in start..start+count as u64{
   if Instant::now()>=deadline{return Err(err("Preview batch deadline"))}
   if let Some(v)=self.get(frame){
    append_frame(&mut out,&mut geometry,v.width,v.height,&v.rgb,count)?;
    let bytes=v.rgb.len() as u64;
    hits+=1;self.stats.cache_hits=self.stats.cache_hits.saturating_add(1);
    self.stats.clone_bytes_avoided=self.stats.clone_bytes_avoided.saturating_add(bytes);
   }else{
    let generation=self.worker.request_sequence_proxy(j.to_path_buf(),rev,digest.into(),frame,preview::Mode::Fast,self.proxies.clone());
    let t=Instant::now();
    let result=self.worker.wait_take(generation,deadline.saturating_duration_since(t));
    self.stats.worker_wait_us=self.stats.worker_wait_us.saturating_add(t.elapsed().as_micros().min(u64::MAX as u128)as u64);
    let f=result?;
    if f.frame!=frame||f.mode!=preview::Mode::Fast||!(1..=480).contains(&f.width)||!(1..=480).contains(&f.height)||f.rgb.len()!=f.width*f.height*3{return Err(err("Unexpected preview frame geometry"))}
    let w=f.width as u32;let h=f.height as u32;opens=f.decoder_opens.min(u32::MAX as u64)as u32;
    append_frame(&mut out,&mut geometry,w,h,&f.rgb,count)?;
    self.stats.worker_frames=self.stats.worker_frames.saturating_add(1);
    self.stats.clone_bytes_avoided=self.stats.clone_bytes_avoided.saturating_add(f.rgb.len() as u64);
    self.insert(Entry{frame,width:w,height:h,rgb:f.rgb});
   }
  }
  if verify_end{self.check_proxies()?;if verified(j,rev,digest)?!=duration{return Err(err("Sequence changed during batch"))}}
  let (w,h)=geometry.ok_or("Empty batch")?;
  // LMB1 + width/height/count + first frame u64 + cache hits + last decoder opens.
  out[..4].copy_from_slice(b"LMB1");out[4..8].copy_from_slice(&w.to_le_bytes());out[8..12].copy_from_slice(&h.to_le_bytes());out[12..16].copy_from_slice(&count.to_le_bytes());out[16..24].copy_from_slice(&start.to_le_bytes());out[24..28].copy_from_slice(&hits.to_le_bytes());out[28..32].copy_from_slice(&opens.to_le_bytes());Ok((out,duration))
 }
 pub fn render(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32)->Result<Vec<u8>>{
  self.render_with_duration(j,rev,digest,start,count).map(|(bytes,_)|bytes)
 }
 pub(crate) fn render_with_duration(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32)->Result<(Vec<u8>,u64)>{let out=self.run(j,rev,digest,start,count,true,None);self.record(&out);out
 }
 /// Internal A/V path: caller MUST verify original and proxy after PCM before publishing.
 pub(crate) fn render_for_av(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,lease:&execution::MediaLease)->Result<(Vec<u8>,u64)>{let out=self.run(j,rev,digest,start,count,false,Some(lease.frames));self.record(&out);out
 }
 fn record(&mut self,out:&Result<(Vec<u8>,u64)>){if out.is_err(){self.stats.failed=self.stats.failed.saturating_add(1);self.clear()}else{self.stats.completed=self.stats.completed.saturating_add(1)}}
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn bounded_lru(){let mut b=Batch::default();for frame in 0..20{b.insert(Entry{frame,width:480,height:270,rgb:vec![frame as u8;480*270*3]});}assert_eq!(b.frames.len(),16);assert!(b.get(0).is_none());assert_eq!(b.get(4).unwrap().rgb[0],4);b.insert(Entry{frame:20,width:480,height:270,rgb:vec![0;480*270*3]});assert!(b.get(5).is_none());assert!(b.get(4).is_some());assert!(b.bytes<=MAX_BYTES);b.clear();assert_eq!(b.bytes,0);}
}

#[cfg(test)]mod append_tests{use super::*;#[test]fn append_preserves_bytes_and_rejects_geometry_change(){let mut out=vec![0;HEADER];let mut geometry=None;append_frame(&mut out,&mut geometry,2,1,&[1,2,3,4,5,6],2).unwrap();append_frame(&mut out,&mut geometry,2,1,&[7,8,9,10,11,12],2).unwrap();assert_eq!(&out[HEADER..],&[1,2,3,4,5,6,7,8,9,10,11,12]);assert!(append_frame(&mut out,&mut geometry,1,2,&[0;6],2).is_err());assert_eq!(out.len(),HEADER+12);}}
