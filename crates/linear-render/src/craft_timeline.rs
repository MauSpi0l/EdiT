//! Source-keyed adaptive Craft sessions for explicitly selected fast preview.
//! Conservative admission estimate, not a bound on upstream decoder allocations.
use crate::source::Source;
use douno_core::Result;
use douno_media_io::craft_session::Session;
use std::collections::{BTreeMap,BTreeSet};
const RESERVE:u64=640*1024*1024;
const MAPPED_MIN:usize=1024*1024;
struct Entry{session:Session,last:u64,opens:u32}
pub(crate) struct Pool{entries:BTreeMap<String,Entry>,max:usize,tick:u64,opens:u64,admitted:BTreeSet<String>}
impl Pool{
 pub fn new(headroom:u64)->Result<Self>{douno_media_io::craft_channel::capabilities()?;Ok(Self{entries:BTreeMap::new(),max:(headroom/RESERVE).min(2)as usize,tick:0,opens:0,admitted:BTreeSet::new()})}
 pub fn opens(&self)->u64{self.opens}
 pub fn reserved(&self)->u64{self.max as u64*RESERVE}
 pub fn clear(&mut self){self.entries.clear();self.admitted.clear();}
 /// Admit a stable set per frame; excess layers use the existing renderer instead of thrashing sessions.
 pub fn begin_frame<'a>(&mut self,active:impl Iterator<Item=&'a str>){let keys:BTreeSet<String>=active.map(str::to_owned).collect();self.admitted.clear();for k in self.entries.keys().filter(|k|keys.contains(*k)).chain(keys.iter().filter(|k|!self.entries.contains_key(*k))){if self.admitted.len()>=self.max{break}self.admitted.insert(k.clone());}}
 pub fn with_frame(&mut self,s:&Source,ordinal:usize,cancel:&dyn Fn()->bool,consume:impl FnOnce(usize,usize,&[u8])->Result<()>)->Result<bool>{
  if !self.admitted.contains(&s.hash){return Ok(false)}
  self.tick=self.tick.checked_add(1).ok_or("session tick overflow")?;
  let(w,h)=s.craft_geometry();
  if !self.entries.contains_key(&s.hash){
   while self.entries.len()>=self.max{let key=self.entries.iter().filter(|(k,_)|!self.admitted.contains(*k)).min_by_key(|(_,e)|e.last).ok_or("session pool empty")?.0.clone();self.entries.remove(&key);}
   let mapped=w.checked_mul(h).and_then(|n|n.checked_mul(4)).is_some_and(|n|n>=MAPPED_MIN);
   let session=Session::open_leased(&s.path,&s.hash,mapped,cancel)?;
   let i=session.index();
   if i.num!=s.index.num||i.den!=s.index.den||i.pts!=s.index.pts||i.end!=s.index.end{return Err("Craft session timeline index mismatch".into())}
   self.entries.insert(s.hash.clone(),Entry{session,last:self.tick,opens:0});
  }
  let entry=self.entries.get_mut(&s.hash).ok_or("missing source session")?;
  entry.last=self.tick;
  let stats=entry.session.with_batch(ordinal,1,cancel,|view,stats|{
   if (view.width as usize,view.height as usize)!=(w,h){return Err("Craft source geometry differs".into())}
   let(_,rgba)=view.frames().next().ok_or("missing Craft frame")?;
   consume(w,h,rgba)?;Ok(stats)
  })?;
  self.opens=self.opens.saturating_add(u64::from(stats.decoder_opens.saturating_sub(entry.opens)));
  entry.opens=stats.decoder_opens;Ok(true)
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn admission_estimate(){assert_eq!((RESERVE/1024/1024),640);assert!(1920*1080*4>=MAPPED_MIN);assert!(64*48*4<MAPPED_MIN);}}
