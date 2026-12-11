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
struct Entry{frame:u64,width:u32,height:u32,rgb:Arc<Vec<u8>>,backend:String}
#[derive(Default)]
pub struct Batch{
 key:Option<(u64,String)>,journal:Option<PathBuf>,document:Option<migration::Document>,worker:preview::Session,frames:VecDeque<Entry>,bytes:usize,proxies:Option<Arc<luma_proxy::Set>>,last_backend:Option<String>,last_hardware:Vec<douno_media_io::gpu_decode::Admission>,
}
pub(crate) fn verified_state(j:&Path,rev:u64,digest:&str)->Result<(u64,migration::Document)>{
 let (doc,_original,status)=commands::render_snapshot(j)?;
 if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale preview revision"))}
 if doc.sequence.profile.fps!=douno_core::Rational::FPS_30{return Err(err("Preview requires 30 fps"))}
 // render_snapshot already verifies the complete baseline fingerprint.
 let frames:u64=doc.sequence.frames.try_into()?;
 if !(1..=MAX_FRAMES).contains(&frames){return Err(err("Preview duration exceeds native limit"))}
 Ok((frames,doc))
}
pub(crate) fn verified(j:&Path,rev:u64,digest:&str)->Result<u64>{Ok(verified_state(j,rev,digest)?.0)}
impl Batch{
 pub(crate) fn with_proxies(proxies:Option<Arc<luma_proxy::Set>>)->Self{Self{proxies,..Default::default()}}
 pub(crate) fn provider(&self)->&'static str{match &self.proxies{Some(p) if p.hardware()=>"verified_h264_proxy_d3d11va",Some(_)=>"verified_h264_proxy",None=>"original"}}
 pub(crate) fn decoder_stats(&self)->Value{json!({"last_backend":self.last_backend,"hardware_admission":self.last_hardware})}
 pub(crate) fn check_proxies(&self)->Result<()>{if let Some(p)=&self.proxies{p.check()?}Ok(())}
 pub fn clear(&mut self){self.worker.clear();self.frames.clear();self.bytes=0;self.key=None;self.journal=None;self.document=None;self.last_backend=None;self.last_hardware.clear();}
 fn get(&mut self,frame:u64)->Option<(u32,u32,Arc<Vec<u8>>)>{
  let i=self.frames.iter().position(|e|e.frame==frame)?;let e=self.frames.remove(i)?;
  self.last_backend=Some(e.backend.clone());let out=(e.width,e.height,e.rgb.clone());self.frames.push_back(e);Some(out)
 }
 fn insert(&mut self,e:Entry){
  if e.rgb.len()>MAX_BYTES{return}
  while self.frames.len()>=MAX_ENTRIES||self.bytes+e.rgb.len()>MAX_BYTES{if let Some(old)=self.frames.pop_front(){self.bytes-=old.rgb.len()}else{break}}
  self.bytes+=e.rgb.len();self.frames.push_back(e);
 }
 fn run(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,verify_end:bool)->Result<(Vec<u8>,u64)>{
  if !(1..=MAX_COUNT).contains(&count){return Err(err("Preview batch must contain 1–8 frames"))}
  let verified=verified_state(j,rev,digest)?;
  self.run_prepared(j,rev,digest,start,count,verify_end,verified)
 }
 fn run_prepared(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,verify_end:bool,verified:(u64,migration::Document))->Result<(Vec<u8>,u64)>{
  if !(1..=MAX_COUNT).contains(&count){return Err(err("Preview batch must contain 1–8 frames"))}
  let (duration,doc)=verified;self.check_proxies()?;let journal=fs::canonicalize(j)?;
  if start.checked_add(count as u64).is_none_or(|end|end>duration){return Err(err("Preview batch outside sequence"))}
  if self.key.as_ref().is_none_or(|(r,h)|*r!=rev||h!=digest)||self.journal.as_ref()!=Some(&journal){
   let dirty=if self.journal.as_ref()==Some(&journal){self.document.as_ref().and_then(|old|timeline_plan::motion_dirty(old,&doc))}else{None};
   if let Some(dirty)=dirty{
    // Validate the complete new compositor contract before reusing any old frame.
    sequence::prepare_preview(j,rev,digest)?;
    self.worker.clear();self.frames.retain(|e|!dirty.iter().any(|&(a,b)|e.frame>=a&&e.frame<b));self.bytes=self.frames.iter().map(|e|e.rgb.len()).sum();
   }else{self.clear();}
   self.key=Some((rev,digest.into()));self.journal=Some(journal);self.document=Some(doc);
  }
  let deadline=Instant::now()+Duration::from_secs(90);
  let mut out=vec![0u8;HEADER];let mut geometry=None;let mut hits=0u32;let mut opens=0u32;
  for frame in start..start+count as u64{
   if Instant::now()>=deadline{return Err(err("Preview batch deadline"))}
   let (w,h,rgb)=if let Some(v)=self.get(frame){hits+=1;v}else{
    self.worker.request_sequence_proxy(j.to_path_buf(),rev,digest.into(),frame,preview::Mode::Fast,self.proxies.clone());
    let f=loop{
     if let Some(f)=self.worker.take(){break f?}
     if Instant::now()>=deadline{return Err(err("Preview worker deadline"))}
     std::thread::sleep(Duration::from_millis(2));
    };
    if f.frame!=frame||f.mode!=preview::Mode::Fast||!(1..=480).contains(&f.width)||!(1..=480).contains(&f.height)||f.rgb.len()!=f.width*f.height*3{return Err(err("Unexpected preview frame geometry"))}
    let w=f.width as u32;let h=f.height as u32;opens=f.decoder_opens.min(u32::MAX as u64)as u32;
    let rgb=Arc::new(f.rgb);self.last_backend=Some(f.backend.clone());self.last_hardware=f.hardware_admission;self.insert(Entry{frame,width:w,height:h,rgb:rgb.clone(),backend:f.backend});(w,h,rgb)
   };
   if geometry.is_some_and(|v|v!=(w,h)){return Err(err("Preview geometry changed"))}geometry=Some((w,h));
   out.extend_from_slice(&rgb);
  }
  if verify_end{self.check_proxies()?;if self::verified(j,rev,digest)?!=duration{return Err(err("Sequence changed during batch"))}}
  let (w,h)=geometry.ok_or("Empty batch")?;
  // LMB1 + width/height/count + first frame u64 + cache hits + last decoder opens.
  out[..4].copy_from_slice(b"LMB1");out[4..8].copy_from_slice(&w.to_le_bytes());out[8..12].copy_from_slice(&h.to_le_bytes());out[12..16].copy_from_slice(&count.to_le_bytes());out[16..24].copy_from_slice(&start.to_le_bytes());out[24..28].copy_from_slice(&hits.to_le_bytes());out[28..32].copy_from_slice(&opens.to_le_bytes());Ok((out,duration))
 }
 pub fn render(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32)->Result<Vec<u8>>{
  self.render_with_duration(j,rev,digest,start,count).map(|(bytes,_)|bytes)
 }
 pub(crate) fn render_with_duration(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32)->Result<(Vec<u8>,u64)>{let out=self.run(j,rev,digest,start,count,true);if out.is_err(){self.clear()}out
 }
 /// Internal A/V path: caller MUST verify original and proxy after PCM before publishing.
 pub(crate) fn render_for_av(&mut self,j:&Path,rev:u64,digest:&str,start:u64,count:u32,verified:(u64,migration::Document))->Result<(Vec<u8>,u64)>{let out=self.run_prepared(j,rev,digest,start,count,false,verified);if out.is_err(){self.clear()}out
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn bounded_lru(){let mut b=Batch::default();for frame in 0..20{b.insert(Entry{frame,width:480,height:270,rgb:Arc::new(vec![frame as u8;480*270*3]),backend:"test".into()});}assert_eq!(b.frames.len(),16);assert!(b.get(0).is_none());assert_eq!(b.get(4).unwrap().2[0],4);b.insert(Entry{frame:20,width:480,height:270,rgb:Arc::new(vec![0;480*270*3]),backend:"test".into()});assert!(b.get(5).is_none());assert!(b.get(4).is_some());assert!(b.bytes<=MAX_BYTES);b.clear();assert_eq!(b.bytes,0);}
}
