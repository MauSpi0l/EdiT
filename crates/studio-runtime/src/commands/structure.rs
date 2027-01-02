use super::*;
use super::super::organization as org;
use std::collections::{BTreeMap,BTreeSet};
fn snapshot(d:&migration::Document)->org::StoredSequence{org::StoredSequence{sequence:d.sequence.clone(),effects:d.effects.clone(),local:org::LOCAL_KEYS.iter().filter_map(|k|d.settings.get(*k).map(|v|(k.to_string(),v.clone()))).collect()}}
pub(super) fn duplicate(d:&mut migration::Document,id:&str)->Result<()>{
 let mut all=org::catalog(d)?;if !valid_id(id)||id.len()>48||id==d.sequence.id||all.contains_key(id)||all.len()>=8{return Err(err("Invalid or duplicate sequence name; max 8 stored"))}
 let mut s=snapshot(d);s.sequence.id=id.into();
 let items:BTreeMap<_,_>=s.sequence.tracks.iter().flat_map(|t|&t.items).enumerate().map(|(n,i)|(i.id.clone(),format!("{id}:i:{n}"))).collect();
 let tracks:BTreeMap<_,_>=s.sequence.tracks.iter().enumerate().map(|(n,t)|(t.id.clone(),format!("{id}:t:{n}"))).collect();
 let comps:BTreeMap<_,_>=s.sequence.compositions.keys().enumerate().map(|(n,k)|(k.clone(),format!("{id}:c:{n}"))).collect();
 let links:BTreeMap<_,_>=s.sequence.tracks.iter().flat_map(|t|&t.items).filter_map(|i|i.linked_group.clone()).collect::<BTreeSet<_>>().into_iter().enumerate().map(|(n,g)|(g,format!("{id}:av:{n}"))).collect();
 let mut fxmap=BTreeMap::new();let mut effects=BTreeMap::new();
 for (old,mut fx) in std::mem::take(&mut s.effects){
  let new=items.get(&fx.owner).ok_or("Missing effect owner")?.clone();let prefix=old.strip_suffix(fx.owner.as_str()).ok_or("Unrecognized effect identity")?;
  if !["roto:","motion:","color:","projective:","title-style:","graphic-matte:"].contains(&prefix){return Err(err("Unsupported effect remap"))}
  let obj=fx.parameters.as_object_mut().ok_or("Invalid effect parameters")?;
  if obj.get("id").and_then(|v|v.as_str())!=Some(fx.owner.as_str()){return Err(err("Effect owner mismatch"))}
  obj.insert("id".into(),serde_json::json!(new));
  if let Some(r)=obj.get("reference_id").and_then(|v|v.as_str()){let mapped=items.get(r).ok_or("Effect references missing item")?.clone();obj.insert("reference_id".into(),serde_json::json!(mapped));}
  let _:Edit=serde_json::from_value(fx.parameters.clone())?;
  fx.owner=new.clone();fx.digest=key(&fx.parameters)?;let name=format!("{prefix}{new}");fxmap.insert(old,name.clone());effects.insert(name,fx);
 }
 s.effects=effects;
 if let Some(v)=s.local.get_mut(crate::transitions::KEY){let old:crate::transitions::Cuts=serde_json::from_value(v.clone())?;*v=serde_json::to_value(old.into_iter().map(|(a,mut corte)|{corte.b=items.get(&corte.b).ok_or("Missing transition right")?.clone();Ok((items.get(&a).ok_or("Missing transition left")?.clone(),corte))}).collect::<Result<crate::transitions::Cuts>>()?)?;}
 if let Some(v)=s.local.get_mut(crate::roles::LINKS){let old:BTreeMap<String,String>=serde_json::from_value(v.clone())?;*v=serde_json::to_value(old.into_iter().filter_map(|(k,r)|Some((items.get(&k)?.clone(),r))).collect::<BTreeMap<_,_>>())?;}
 for t in &mut s.sequence.tracks{t.id=tracks[&t.id].clone();for i in &mut t.items{i.id=items[&i.id].clone();if let Source::Composition(c)=&mut i.source{*c=comps.get(c.as_str()).ok_or("Missing composition")?.clone();}if let Some(g)=&mut i.linked_group{*g=links.get(g.as_str()).ok_or("Missing link")?.clone();}for e in &mut i.effects{*e=fxmap.get(e).ok_or("Missing remapped effect")?.clone();}}}
 let mut compositions=BTreeMap::new();for(k,mut c)in std::mem::take(&mut s.sequence.compositions){c.owner=items.get(&c.owner).ok_or("Missing composition owner")?.clone();compositions.insert(comps.get(&k).ok_or("Missing composition identity")?.clone(),c);}s.sequence.compositions=compositions;
 if let Some(v)=s.local.get_mut("_edit_track_locks_v1"){let old:BTreeSet<String>=serde_json::from_value(v.clone())?;*v=serde_json::to_value(old.iter().map(|id|tracks.get(id).cloned().ok_or("Invalid lock")).collect::<std::result::Result<BTreeSet<_>,_>>()?)?;}
 if let Some(v)=s.local.get_mut(org::PRIMARY){if let Some(p)=v.as_str(){*v=serde_json::to_value(tracks.get(p).ok_or("Invalid primary")?)?;}}
 if let Some(v)=s.local.get_mut(org::ANCHORS){let old:BTreeMap<String,org::Connection>=serde_json::from_value(v.clone())?;let mapped=old.into_iter().map(|(child,a)|Ok((items.get(&child).ok_or("Missing child")?.clone(),org::Connection{parent:items.get(&a.parent).ok_or("Missing parent")?.clone(),offset:a.offset}))).collect::<std::result::Result<BTreeMap<_,_>,Box<dyn std::error::Error+Send+Sync>>>()?;*v=serde_json::to_value(mapped)?;}
 s.sequence.validate()?;all.insert(id.into(),s);org::put(d,org::CATALOG,&all)
}
pub(super) fn activate(d:&mut migration::Document,id:&str)->Result<()>{
 let mut all=org::catalog(d)?;let mut s=all.remove(id).ok_or("Unknown stored sequence")?;
 // Media imports are project-wide; references are never copied to disk.
 s.sequence.assets=d.sequence.assets.clone();s.sequence.validate()?;
 all.insert(d.sequence.id.clone(),snapshot(d));d.sequence=s.sequence;d.effects=s.effects;
 let settings=d.settings.as_object_mut().ok_or("Invalid settings")?;
 for k in org::LOCAL_KEYS{settings.remove(k);}settings.extend(s.local);
 org::put(d,org::CATALOG,&all)
}
pub(super) fn permute(d:&mut migration::Document,track:&str,ids:&[String],order:&[String])->Result<()>{
 if !(2..=128).contains(&ids.len())||ids.len()!=order.len()||ids.iter().collect::<BTreeSet<_>>().len()!=ids.len()||ids.iter().collect::<BTreeSet<_>>()!=order.iter().collect::<BTreeSet<_>>(){return Err(err("Invalid permutation"))}
 let t=d.sequence.tracks.iter().find(|t|t.id==track&&t.role==Role::Video).ok_or("Unknown video track")?;
 let first=t.items.iter().position(|i|i.id==ids[0]).ok_or("Missing clip")?;
 let selected=t.items.get(first..first+ids.len()).ok_or("Invalid permutation span")?;
 if !selected.iter().zip(ids).all(|(i,id)|i.id==*id){return Err(err("Select contiguous ordered clip units"))}
 let start=selected[0].timeline.start.ticks;let end=selected.last().unwrap().timeline.end_exclusive.ticks;
 let mut lengths=BTreeMap::new();for (n,i) in selected.iter().enumerate(){let a=i.timeline.start.ticks;let b=i.timeline.end_exclusive.ticks;let next=selected.get(n+1).map_or(end,|v|v.timeline.start.ticks);lengths.insert(i.id.clone(),(a,b-a,next-b));}
 let mut at=start;let mut moves=vec![];
 for id in order{let(a,n,g)=lengths[id];if at!=a{moves.push(Edit::MoveVideo{id:id.clone(),track:track.into(),start_frame:at});}at=at.checked_add(n+g).ok_or("Permutation overflow")?;}
 if at!=end{return Err(err("Permutation changed span"))}for op in moves{mutate(d,&op)?;}Ok(())
}
pub(super) fn stack(d:&mut migration::Document,id:&str,new_track:&str)->Result<()>{
 let(t,i)=locate(d,id)?;let start=d.sequence.tracks[t].items[i].timeline.start.ticks;
 let upper=d.sequence.tracks.iter().skip(t+1).find(|t|t.role==Role::Video).map(|t|t.id.clone());
 let dest=match upper{Some(id)=>id,None=>{mutate(d,&Edit::AddVideoTrack{id:new_track.into()})?;new_track.into()}};
 mutate(d,&Edit::MoveVideo{id:id.into(),track:dest,start_frame:start})
}
fn program(d:&migration::Document)->Result<bool>{
 let Some(t)=d.sequence.tracks.iter().find(|t|t.id=="Programa")else{return Ok(false)};
 if t.role!=Role::Video||t.items.iter().any(|i|i.linked_group.is_some()||!i.id.starts_with("angle-"))||d.sequence.tracks.iter().rfind(|t|t.role==Role::Video).is_none_or(|t|t.id!="Programa"){return Err(err("Reserve Programa as top camera track"))}Ok(true)
}
fn angle_source(d:&migration::Document,track:&str,a:i64,b:i64)->Result<(String,i64)>{
 if track=="Programa"||a<0||b<=a{return Err(err("Invalid camera interval"))}
 let t=d.sequence.tracks.iter().find(|t|t.id==track&&t.role==Role::Video).ok_or("Unknown angle")?;
 let i=t.items.iter().find(|i|i.timeline.start.ticks<=a&&i.timeline.end_exclusive.ticks>=b).ok_or("Angle does not cover entire interval")?;
 let Source::Media(asset)=&i.source else{return Err(err("Camera requires media"))};
 if !i.effects.is_empty(){return Err(err("Angle has effects; cannot silently discard"))}
 let clock=super::super::timebase::Clock::new(d.sequence.profile.fps)?;let n:i64=clock.span(i.timeline.start.ticks.try_into()?,a.try_into()?)?.try_into()?;
 Ok((asset.clone(),i.source_range.start.ticks.checked_add(n).ok_or("Camera offset overflow")?))
}
pub(super) fn camera_cuts(d:&mut migration::Document,prefix:&str,start:i64,end:i64,angles:&[String],cuts:&[org::CameraCut])->Result<()>{
 if !valid_id(prefix)||prefix.len()>48||start<0||end<=start||end>d.sequence.frames||!(1..=64).contains(&angles.len())||angles.iter().collect::<BTreeSet<_>>().len()!=angles.len()||cuts.is_empty()||cuts.len()>128||cuts[0].frame!=start||cuts.iter().any(|c|c.angle>=angles.len()||c.frame<start||c.frame>=end)||cuts.windows(2).any(|p|p[0].frame>=p[1].frame){return Err(err("Invalid camera cut list; first cut must equal In"))}
 let mut plans=vec![];
 for (n,c) in cuts.iter().enumerate(){let b=cuts.get(n+1).map_or(end,|c|c.frame);let(asset,source_start)=angle_source(d,&angles[c.angle],c.frame,b)?;plans.push(Splice{id:format!("angle-{prefix}-{n}"),asset,track:"Programa".into(),dialogue:None,at:c.frame,frames:b-c.frame,source_start,sync:None});}
 if !program(d)?{mutate(d,&Edit::AddVideoTrack{id:"Programa".into()})?;}
 for plan in plans{splice::apply_splice(d,&plan)?;}Ok(())
}
pub(super) fn change_camera(d:&mut migration::Document,id:&str,angle:&str)->Result<()>{
 if !program(d)?{return Err(err("Missing program track"))}
 let(t,i)=org::video(d,id)?;if t.id!="Programa"{return Err(err("Select program segment"))}
 let(asset,source_start)=angle_source(d,angle,i.timeline.start.ticks,i.timeline.end_exclusive.ticks)?;
 mutate(d,&Edit::ReplaceVideo{id:id.into(),asset,source_start})
}
/// Propagate anchored geometry once, after ordinary commands. Explicit child
/// displacement without parent motion is rejected. Parent deletion and
/// ambiguous cuts/trim require detachment; direct split reanchors right side.
pub(super) fn reconcile_connections(old:&migration::Document,d:&mut migration::Document,ops:&[Edit])->Result<()>{
 let before=org::connections(old)?;let mut after=org::connections(d)?;
 if after.is_empty(){return Ok(())}
 if matches!(ops,[Edit::SetConnection{..}]){return Ok(())}
 for (child,a) in &mut after{
  if let [Edit::SplitVideo{id,at_frame,new_id}]=ops{if a.parent==*id{let(_,prior)=org::video(old,id)?;let absolute=prior.timeline.start.ticks+a.offset;if absolute>=*at_frame{a.parent=new_id.clone();a.offset=absolute-at_frame;}}}
  if !before.contains_key(child){return Err(err("Unexpected connection mutation"))}
 }
 let order=org::dependency_order(&after)?;
 for child in order{let a=&after[&child];let(_,parent)=org::video(d,&a.parent)?;let expected=parent.timeline.start.ticks.checked_add(a.offset).ok_or("Anchor overflow")?;
 if a.offset>=parent.timeline.end_exclusive.ticks-parent.timeline.start.ticks{return Err(err("Connected clip falls outside parent; detach/reanchor first"))}
 let(t,i)=org::video(d,&child)?;let current=i.timeline.start.ticks;
 if current!=expected{let(_,prior)=org::video(old,&child)?;if current!=prior.timeline.start.ticks{return Err(err("Conflicting connected clip move; detach first"))}let track=t.id.clone();mutate(d,&Edit::MoveVideo{id:child,track,start_frame:expected})?;}
 }
 if after!=before{org::put(d,org::ANCHORS,&after)?;}Ok(())
}

pub(super) fn position(d:&mut migration::Document,id:&str,track:&str,at:i64,prefix:&str)->Result<()>{
 let(from,idx)=locate(d,id)?;let to=d.sequence.tracks.iter().position(|t|t.role==Role::Video&&t.id==track).ok_or("Invalid destination")?;
 let old=d.sequence.tracks[from].items[idx].clone();let n=old.timeline.end_exclusive.ticks-old.timeline.start.ticks;
 if at<0||at.checked_add(n).is_none_or(|b|b>d.sequence.frames){return Err(err("Position Tool stays inside current sequence"))}
 if !valid_id(prefix)||prefix.len()>48{return Err(err("Invalid position prefix"))}
 let Source::Media(asset)=&old.source else{return Err(err("Position requires media"))};
 let group=related(d,id)?;let mut saved=vec![];
 for (t,lane) in d.sequence.tracks.iter_mut().enumerate(){let mut kept=vec![];for i in lane.items.drain(..){if group.contains(&i.id){if i.locked{return Err(err("Locked position group"))}saved.push((t,i));}else{kept.push(i);}}lane.items=kept;}
 let p=Splice{id:prefix.into(),asset:asset.clone(),track:track.into(),dialogue:None,at,frames:n,source_start:old.source_range.start.ticks,sync:None};
 splice::open_or_clear(d,&p)?;
 let delta=at-old.timeline.start.ticks;
 for (t,mut i) in saved{i.timeline.start.ticks=i.timeline.start.ticks.checked_add(delta).ok_or("Position overflow")?;i.timeline.end_exclusive.ticks=i.timeline.end_exclusive.ticks.checked_add(delta).ok_or("Position overflow")?;let dest=if i.id==id{to}else{t};d.sequence.tracks[dest].items.push(i);}
 Ok(())
}
