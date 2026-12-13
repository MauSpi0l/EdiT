//! Shared editorial organization. Metadata uses existing journal authority;
//! media is referenced by verified identity. No synthetic media or UI-only edits.
use super::{err,migration::{Document,Effect},Result};
use douno_core::project_v2::{Item,Role,Source,Sequence,Track};
use serde::{Serialize,Deserialize};
use std::collections::{BTreeMap,BTreeSet};
pub(crate) const CATALOG:&str="_edit_sequence_catalog_v1";
const SUBCLIPS:&str="_edit_subclips_v1";
pub(crate) const PRIMARY:&str="_edit_storyline_v1";
pub(crate) const ANCHORS:&str="_edit_connections_v1";
pub(crate) const LOCAL_KEYS:[&str;10]=[crate::transitions::KEY,crate::roles::MARKS,crate::roles::LINKS,"_edit_track_locks_v1","_edit_color_adjustments_v1","_edit_film_finish_v1","_edit_camera_groups_v1","_edit_scene_program_v1",PRIMARY,ANCHORS];
pub(crate) fn read<T:serde::de::DeserializeOwned+Default>(doc:&Document,key:&str)->Result<T>{match doc.settings.get(key){None=>Ok(T::default()),Some(v)=>Ok(serde_json::from_value(v.clone())?)}}
pub(crate) fn put<T:Serialize>(doc:&mut Document,key:&str,value:&T)->Result<()>{doc.settings.as_object_mut().ok_or("Invalid settings")?.insert(key.into(),serde_json::to_value(value)?);Ok(())}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Subclip{pub asset:String,pub name:String,pub source_in:i64,pub source_out:i64}
pub fn subclips(d:&Document)->Result<BTreeMap<String,Subclip>>{read(d,SUBCLIPS)}
pub fn resolve_subclip(d:&Document,id:&str,source_in:i64,source_out:i64)->Result<(String,i64,i64)>{
 let all=subclips(d)?;let s=all.get(id).ok_or("Unknown subclip")?;
 if source_in<0||source_out<=source_in||source_out>s.source_out-s.source_in{return Err(err("Subclip marks outside bounds"))}
 Ok((s.asset.clone(),s.source_in+source_in,s.source_in+source_out))
}
pub(crate) fn create_subclip(d:&mut Document,id:&str,asset:&str,name:&str,a:i64,b:i64)->Result<()>{
 let mut all=subclips(d)?;
 if id.is_empty()||id.len()>80||!id.bytes().all(|c|c.is_ascii_alphanumeric()||b"-_:".contains(&c))||all.contains_key(id)||all.len()>=256||name.trim().is_empty()||name.len()>128{return Err(err("Invalid subclip identity/name"))}
 let (asset,a,b)=if let Some(s)=all.get(asset){if a<0||b<=a||b>s.source_out-s.source_in{return Err(err("Subclip range outside parent"))}(s.asset.clone(),s.source_in+a,s.source_in+b)}else{(asset.to_string(),a,b)};
 if a<0||b<=a||d.sequence.assets.get(&asset).and_then(|x|x.available_samples).is_none_or(|n|b>n){return Err(err("Subclip outside source"))}
 all.insert(id.into(),Subclip{asset,name:name.trim().into(),source_in:a,source_out:b});put(d,SUBCLIPS,&all)
}
pub(crate) fn remove_subclip(d:&mut Document,id:&str)->Result<()>{let mut all=subclips(d)?;all.remove(id).ok_or("Unknown subclip")?;put(d,SUBCLIPS,&all)}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredSequence{pub sequence:Sequence,pub effects:BTreeMap<String,Effect>,pub local:BTreeMap<String,serde_json::Value>}
pub(crate) fn catalog(d:&Document)->Result<BTreeMap<String,StoredSequence>>{read(d,CATALOG)}
pub fn sequence_names(d:&Document)->Result<Vec<String>>{let mut ids=vec![d.sequence.id.clone()];ids.extend(catalog(d)?.into_keys());Ok(ids)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Connection{pub parent:String,pub offset:i64}
pub fn connections(d:&Document)->Result<BTreeMap<String,Connection>>{read(d,ANCHORS)}
pub fn primary(d:&Document)->Result<Option<String>>{read(d,PRIMARY)}
pub(crate) fn video<'a>(d:&'a Document,id:&str)->Result<(&'a Track,&'a Item)>{
 d.sequence.tracks.iter().filter(|t|t.role==Role::Video).find_map(|t|t.items.iter().find(|i|i.id==id).map(|i|(t,i))).ok_or_else(||err("Unknown video clip"))
}
/// Iterative bounded dependency order, parents before children. No recursion.
pub fn dependency_order(edges:&BTreeMap<String,Connection>)->Result<Vec<String>>{
 if edges.len()>256{return Err(err("Connection budget"))}
 let mut out=vec![];let mut done=BTreeSet::new();
 while out.len()<edges.len(){
  let before=out.len();
  for (child,a) in edges{if !done.contains(child)&&(!edges.contains_key(&a.parent)||done.contains(&a.parent)){done.insert(child.clone());out.push(child.clone());}}
  if before==out.len(){return Err(err("Cyclic connection graph"))}
 }Ok(out)
}
pub(crate) fn set_primary(d:&mut Document,track:Option<&str>)->Result<()>{
 if let Some(id)=track{if !d.sequence.tracks.iter().any(|t|t.id==id&&t.role==Role::Video){return Err(err("Primary storyline requires video track"))}}
 put(d,PRIMARY,&track)
}
pub(crate) fn set_connection(d:&mut Document,child:&str,parent:Option<&str>,offset:i64)->Result<()>{
 let mut all=connections(d)?;video(d,child)?;
 if let Some(parent)=parent{let(t,i)=video(d,child)?;let(p,j)=video(d,parent)?;
  if t.id==p.id||primary(d)?.as_deref()==Some(t.id.as_str())||offset<0||offset>=j.timeline.end_exclusive.ticks-j.timeline.start.ticks||i.timeline.start.ticks!=j.timeline.start.ticks.checked_add(offset).ok_or("Anchor overflow")?{return Err(err("Anchor requires distinct lanes and current start inside parent"))}
  all.insert(child.into(),Connection{parent:parent.into(),offset});dependency_order(&all)?;
 }else{all.remove(child).ok_or("No connection")?;}
 put(d,ANCHORS,&all)
}
pub(crate) fn validate_active(d:&Document)->Result<()>{
 let all=connections(d)?;dependency_order(&all)?;
 let primary=primary(d)?;
 if let Some(id)=&primary{if !d.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*id){return Err(err("Invalid primary storyline"))}}
 for (child,a) in &all{let(t,i)=video(d,child)?;let(p,j)=video(d,&a.parent)?;
  if t.id==p.id||primary.as_ref()==Some(&t.id)||a.offset<0||a.offset>=j.timeline.end_exclusive.ticks-j.timeline.start.ticks||j.timeline.start.ticks.checked_add(a.offset)!=Some(i.timeline.start.ticks){return Err(err("Invalid connected clip geometry; detach or revise anchor"))}}
 let all=subclips(d)?;if all.len()>256||all.values().any(|s|s.source_in<0||s.source_out<=s.source_in||d.sequence.assets.get(&s.asset).and_then(|a|a.available_samples).is_none_or(|n|s.source_out>n)){return Err(err("Invalid subclip catalog"))}
 let stored=catalog(d)?;if stored.len()>8||stored.contains_key(&d.sequence.id)||stored.iter().any(|(id,s)|id!=&s.sequence.id){return Err(err("Invalid sequence catalog"))}Ok(())
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum StoryItem{Clip{ id:String, frames:i64 },Gap{frames:i64}}
/// Read-only normalized storyline. Gaps are virtual; their positions derive
/// from cumulative lengths, not a second mutable timeline.
pub fn storyline(d:&Document,track:&str)->Result<Vec<StoryItem>>{
 let t=d.sequence.tracks.iter().find(|t|t.id==track&&t.role==Role::Video).ok_or("Unknown storyline")?;
 let mut at=0;let mut out=vec![];for i in &t.items{let a=i.timeline.start.ticks;let b=i.timeline.end_exclusive.ticks;
 if a>at{out.push(StoryItem::Gap{frames:a-at});}out.push(StoryItem::Clip{id:i.id.clone(),frames:b-a});at=b;}Ok(out)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct CameraCut{pub frame:i64,pub angle:usize}
/// Capture compensates only a user-selected whole-frame delay. Last event at
/// the same frame wins. No assumed hardware latency.
pub fn record_cut(cuts:&mut Vec<CameraCut>,frame:i64,angle:usize,delay:i64,start:i64,end:i64,n:usize)->Result<()>{
 if !(1..=64).contains(&n)||angle>=n||!(0..=30).contains(&delay)||frame<start||frame>=end||cuts.len()>=128{return Err(err("Invalid camera event"))}
 let f=frame.saturating_sub(delay).max(start);
 match cuts.binary_search_by_key(&f,|c|c.frame){Ok(i)=>cuts[i].angle=angle,Err(i)=>cuts.insert(i,CameraCut{frame:f,angle})}Ok(())
}
pub fn camera_page(n:usize,page:usize,size:usize)->Result<std::ops::Range<usize>>{
 if !(1..=64).contains(&n)||![4,9,16].contains(&size){return Err(err("Invalid camera page"))}
 let start=page.checked_mul(size).ok_or("Page overflow")?;if start>=n{return Err(err("Page outside camera set"))}Ok(start..(start+size).min(n))
}
/// Reproducible permutation; does not move locked units. Intelligent scoring
/// minimizes source repetitions and original neighbor pairs in bounded trials.
pub fn shuffle_order(d:&Document,track:&str,ids:&[String],seed:u64,smart:bool)->Result<Vec<String>>{
 if !(2..=128).contains(&ids.len()){return Err(err("Select 2–128 clips"))}
 let t=d.sequence.tracks.iter().find(|t|t.id==track&&t.role==Role::Video).ok_or("Unknown video track")?;
 let items:Vec<_>=ids.iter().map(|id|t.items.iter().find(|i|i.id==*id).ok_or("Missing clip")).collect::<std::result::Result<_,_>>()?;
 if items.iter().any(|i|i.locked)||ids.iter().collect::<BTreeSet<_>>().len()!=ids.len(){return Err(err("Locked or duplicate shuffle unit"))}
 let mut best=(usize::MAX,vec![]);let mut state=seed^0x9e3779b97f4a7c15;if state==0{state=1;}
 for _ in 0..if smart{64}else{1}{
  let mut p:Vec<_>=(0..ids.len()).collect();for i in (1..p.len()).rev(){state^=state<<13;state^=state>>7;state^=state<<17;p.swap(i,(state%(i as u64+1))as usize);}
  if p.iter().copied().eq(0..p.len()){continue}
  let score=p.windows(2).map(|x|(x[0].abs_diff(x[1])==1)as usize+2*(items[x[0]].source==items[x[1]].source)as usize).sum();
  if score<best.0{best=(score,p);}
 }
 if best.1.is_empty(){best.1=(0..ids.len()).rev().collect();}Ok(best.1.into_iter().map(|i|ids[i].clone()).collect())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn organization_graph_and_camera_events(){let mut a=BTreeMap::from([("b".into(),Connection{parent:"a".into(),offset:0}),("c".into(),Connection{parent:"b".into(),offset:0})]);assert_eq!(dependency_order(&a).unwrap(),vec!["b","c"]);a.insert("a".into(),Connection{parent:"c".into(),offset:0});assert!(dependency_order(&a).is_err());let mut c=vec![];record_cut(&mut c,10,63,2,0,20,64).unwrap();record_cut(&mut c,10,1,2,0,20,64).unwrap();assert_eq!(c,vec![CameraCut{frame:8,angle:1}]);assert_eq!(camera_page(64,3,16).unwrap(),48..64);}
}

pub mod sync;
