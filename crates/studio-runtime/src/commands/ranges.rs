//! Advanced range operations use the existing isolated journal copy.
use super::*;
use std::collections::BTreeSet;
use super::super::{editorial_tools::Policy,timebase::Clock};
const LOCKS:&str="_edit_track_locks_v1";
fn locks(d:&migration::Document)->Result<BTreeSet<String>>{
 let set:BTreeSet<String>=match d.settings.get(LOCKS){None=>BTreeSet::new(),Some(v)=>serde_json::from_value(v.clone())?};
 if set.iter().any(|id|!d.sequence.tracks.iter().any(|t|t.id==*id)){return Err(err("Invalid track lock identity"))}Ok(set)
}
pub(super) fn set_lock(d:&mut migration::Document,track:&str,locked:bool)->Result<()>{
 if !d.sequence.tracks.iter().any(|t|t.id==track){return Err(err("Unknown track"))}
 let mut set=locks(d)?;if locked{set.insert(track.into());}else{set.remove(track);}
 let obj=d.settings.as_object_mut().ok_or("Invalid settings")?;
 if set.is_empty(){obj.remove(LOCKS);}else{obj.insert(LOCKS.into(),serde_json::to_value(set)?);}Ok(())
}
pub(super) fn validate_locks(old:&migration::Document,next:&migration::Document)->Result<()>{
 let set=locks(old)?;locks(next)?;
 if set.is_empty(){return Ok(())}
 let old_order:Vec<_>=old.sequence.tracks.iter().filter(|t|t.role==Role::Video).map(|t|&t.id).collect();
 let new_order:Vec<_>=next.sequence.tracks.iter().filter(|t|t.role==Role::Video&&old_order.contains(&&t.id)).map(|t|&t.id).collect();
 for t in old.sequence.tracks.iter().filter(|t|set.contains(&t.id)){
  let n=next.sequence.tracks.iter().find(|n|n.id==t.id).ok_or("Locked track removed")?;
  if t!=n||t.items.iter().any(|i|i.effects.iter().any(|e|old.effects.get(e)!=next.effects.get(e))||matches!(&i.source,Source::Composition(c) if old.sequence.compositions.get(c)!=next.sequence.compositions.get(c)))||
   (t.role==Role::Video&&old_order.iter().position(|id|*id==&t.id)!=new_order.iter().position(|id|*id==&t.id)){
   return Err(err(format!("Pista bloqueada: {}",t.id)))
  }
 }Ok(())
}
pub(super) fn compact(d:&mut migration::Document,track:&str)->Result<()>{
 let t=d.sequence.tracks.iter().find(|t|t.id==track&&t.role==Role::Video).ok_or("Compact requiere pista de video")?;
 let mut at=0;let mut moves=vec![];
 for i in &t.items{let start=i.timeline.start.ticks;let len=i.timeline.end_exclusive.ticks-start;if start!=at{moves.push(Edit::MoveVideo{id:i.id.clone(),track:track.into(),start_frame:at});}at+=len;}
 if moves.len()>4096{return Err(err("Compact move budget"))}for op in moves{mutate(d,&op)?;}Ok(())
}
pub(super) fn move_policy(d:&mut migration::Document,id:&str,track:&str,at:i64,policy:Policy,sync:&[String],prefix:&str)->Result<()>{
 let(t,i)=locate(d,id)?;let old=&d.sequence.tracks[t];let item=&old.items[i];let frames=item.timeline.end_exclusive.ticks-item.timeline.start.ticks;
 if at<0||!valid_id(prefix)||prefix.len()>64{return Err(err("Invalid move intent"))}
 if policy!=Policy::Reject{
  if old.id==track||sync.iter().any(|x|x==&old.id){return Err(err("Insert/Overwrite move requires distinct target; origin remains a gap and cannot be sync-shifted"))}
  let Source::Media(asset)=&item.source else{return Err(err("Move requires media"))};
  let p=Splice{id:prefix.into(),asset:asset.clone(),track:track.into(),dialogue:None,at,frames,source_start:item.source_range.start.ticks,sync:(policy==Policy::Insert).then(||sync.to_vec())};
  splice::open_or_clear(d,&p)?;
 }
 mutate(d,&Edit::MoveVideo{id:id.into(),track:track.into(),start_frame:at})
}
/// Scoped ripple. The global sequence duration and music bed stay unchanged.
/// Video groups retain linked audio and graphics. Independent audio is split
/// using exact source sample spans; effect-bearing independent audio rejects.
pub(super) fn ripple_range(d:&mut migration::Document,prefix:&str,a:i64,b:i64,tracks:&[String])->Result<()>{
 if !valid_id(prefix)||prefix.len()>64||a<0||a>=b||b>d.sequence.frames||tracks.is_empty(){return Err(err("Invalid ripple range"))}
 let set:BTreeSet<_>=tracks.iter().cloned().collect();
 if set.len()!=tracks.len()||set.iter().any(|id|!d.sequence.tracks.iter().any(|t|t.id==*id&&matches!(t.role,Role::Video|Role::Dialogue))){return Err(err("Invalid ripple track scope"))}
 let selected=|t:&Track|set.contains(&t.id)&&t.role==Role::Video;
 let groups:HashSet<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter_map(|i|i.linked_group.clone()).collect();
 for t in d.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue&&set.contains(&t.id)){
  if t.items.iter().any(|i|i.timeline.end_exclusive.ticks>a&&i.linked_group.as_ref().is_some_and(|g|!groups.contains(g))){return Err(err("Incluye la pista de video del diálogo vinculado"))}
 }
 let mut serial=0;
 for at in [b,a]{
  let ids:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter(|i|i.timeline.start.ticks<at&&at<i.timeline.end_exclusive.ticks).map(|i|i.id.clone()).collect();
  for id in ids{serial+=1;if serial>128{return Err(err("Ripple split budget"))}mutate(d,&Edit::SplitVideo{id,at_frame:at,new_id:format!("{prefix}:v:{serial}")})?;}
 }
 let deletes:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter(|i|i.timeline.start.ticks>=a&&i.timeline.end_exclusive.ticks<=b).map(|i|i.id.clone()).collect();
 if deletes.len()>256{return Err(err("Ripple delete budget"))}
 for id in deletes{mutate(d,&Edit::RemoveMedia{id})?;}
 let moves:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|t.items.iter().filter(|i|i.timeline.start.ticks>=b).map(move|i|Edit::MoveVideo{id:i.id.clone(),track:t.id.clone(),start_frame:i.timeline.start.ticks-(b-a)})).collect();
 if moves.len()>4096{return Err(err("Ripple move budget"))}
 for op in moves{mutate(d,&op)?;}
 let c=Clock::new(d.sequence.profile.fps)?;let width=b-a;
 for t in d.sequence.tracks.iter_mut().filter(|t|t.role==Role::Dialogue&&set.contains(&t.id)){
  let mut next=Vec::with_capacity(t.items.len());
  for i in t.items.drain(..){
   if i.linked_group.is_some()||i.timeline.end_exclusive.ticks<=a{next.push(i);continue}
   if i.locked||!i.effects.is_empty(){return Err(err("Audio independiente bloqueado o con efectos"))}
   let s=i.timeline.start.ticks;let e=i.timeline.end_exclusive.ticks;
   if s<a{let mut left=i.clone();left.timeline.end_exclusive.ticks=a;let n:i64=c.span(s.try_into()?,a.try_into()?)?.try_into()?;left.source_range.end_exclusive.ticks=left.source_range.start.ticks.checked_add(n).ok_or("Audio split overflow")?;next.push(left);}
   if e>b{let from=s.max(b);let mut right=i;let n:i64=c.span(s.try_into()?,from.try_into()?)?.try_into()?;right.source_range.start.ticks=right.source_range.start.ticks.checked_add(n).ok_or("Audio split overflow")?;right.timeline.start.ticks=from-width;right.timeline.end_exclusive.ticks=e-width;
    if s<a{serial+=1;if serial>256{return Err(err("Ripple audio split budget"))}right.id=format!("{prefix}:a:{serial}");}
    next.push(right);
   }
  }t.items=next;
 }
 Ok(())
}
