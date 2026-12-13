use super::*;
use std::collections::BTreeSet;
use douno_core::time::{RationalTime,Rate,Rounding};
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum TrimKind{#[default] In,Out,RippleIn,RippleOut,Roll,Slip,Slide}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum NumericMode{Delta,#[default] Absolute,Duration}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DeltaLimits{pub min:i64,pub max:i64}
impl DeltaLimits{
 fn intersect(self,other:Self)->Self{Self{min:self.min.max(other.min),max:self.max.min(other.max)}}
}
pub fn track_locked(doc:&Document,id:&str)->bool{
 doc.settings.get("_edit_track_locks_v1").and_then(|v|v.as_array()).is_some_and(|a|a.iter().any(|v|v.as_str()==Some(id)))
}
/// Non-drop SMPTE labels at nominal rate; signed frame count is relative.
pub fn parse_numeric(c:Clock,text:&str,mode:NumericMode,anchor:i64,duration:i64,kind:TrimKind)->Result<i64>{
 let s=text.trim();if s.is_empty()||s.len()>32{return Err(err("Escribe cuadros o HH:MM:SS:FF"))}
 let relative=s.starts_with('+')||s.starts_with('-');
 if s.contains(';'){return Err(err("Drop-frame aún no admitido; usa cuadros o HH:MM:SS:FF NDF"))}
 let value=if s.contains(':'){
  if relative{return Err(err("Timecode absoluto; para delta escribe +N o -N"))}
  let p=s.split(':').map(str::parse::<i64>).collect::<std::result::Result<Vec<_>,_>>()?;
  let nominal=(i64::from(c.rate.num)+i64::from(c.rate.den)/2)/i64::from(c.rate.den);
  if p.len()!=4||p[0]<0||p[0]>99||!(0..60).contains(&p[1])||!(0..60).contains(&p[2])||!(0..nominal).contains(&p[3]){return Err(err("Timecode fuera de rango"))}
  ((p[0]*3600+p[1]*60+p[2])*nominal)+p[3]
 }else{s.parse::<i64>()?};
 if relative{return Ok(value)}
 let mode=if s.contains(':'){NumericMode::Absolute}else{mode};
 match mode{NumericMode::Delta=>Ok(value),NumericMode::Absolute=>value.checked_sub(anchor).ok_or_else(||err("Delta overflow")),
 NumericMode::Duration=>{if value<1{return Err(err("Duración mínima 1 cuadro"))}match kind{TrimKind::In|TrimKind::RippleIn=>duration.checked_sub(value).ok_or_else(||err("Delta overflow")),TrimKind::Out|TrimKind::RippleOut=>value.checked_sub(duration).ok_or_else(||err("Delta overflow")),_=>Err(err("Duración solo para Trim/Ripple"))}}}
}
fn at_or_after(c:Clock,s:i64)->Result<i64>{let f=floor_frame(c,s.max(0))?;Ok(f+if boundary(c,f)?<s{1}else{0})}
fn track_item<'a>(doc:&'a Document,id:&str)->Result<(&'a douno_core::project_v2::Track,usize)>{
 doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).find_map(|t|t.items.iter().position(|i|i.id==id).map(|i|(t,i))).ok_or_else(||err("Selecciona video"))
}
fn edge_limits(doc:&Document,c:Clock,item:&Item,start:bool)->Result<DeltaLimits>{
 let h=handles(doc,&item.id)?;let a=item.timeline.start.ticks;let b=item.timeline.end_exclusive.ticks;
 if start{Ok(DeltaLimits{min:at_or_after(c,boundary(c,a)?.saturating_sub(h.backward_ticks))?-a,max:b-a-1})}
 else{Ok(DeltaLimits{min:a+1-b,max:floor_frame(c,boundary(c,b)?.checked_add(h.forward_ticks).ok_or("Handle overflow")?)?-b})}
}
fn max_slip(c:Clock,handle:i64)->Result<i64>{
 let(mut l,mut r)=(0,c.max_frames()as i64);
 while l<r{let m=l+(r-l+1)/2;let ticks=RationalTime::new(m,c.rate)?.convert(Rate::AUDIO_48K,Rounding::Nearest)?.ticks;if ticks<=handle{l=m}else{r=m-1}}Ok(l)
}
/// Geometry/handle intersection only. Effects, linked groups, fractional
/// phase, track locks and global ripple conflicts are checked by commands::apply.
pub fn delta_limits(doc:&Document,id:&str,kind:TrimKind)->Result<DeltaLimits>{
 let(t,p)=track_item(doc,id)?;let i=&t.items[p];let h=handles(doc,id)?;let c=Clock::new(doc.sequence.profile.fps)?;
 let(a,b)=(i.timeline.start.ticks,i.timeline.end_exclusive.ticks);let total=doc.sequence.frames;
 let prev=p.checked_sub(1).and_then(|j|t.items.get(j));let next=t.items.get(p+1);
 let range=match kind{
 TrimKind::In=>edge_limits(doc,c,i,true)?.intersect(DeltaLimits{min:prev.map_or(0,|v|v.timeline.end_exclusive.ticks)-a,max:b-a-1}),
 TrimKind::Out=>edge_limits(doc,c,i,false)?.intersect(DeltaLimits{min:a+1-b,max:next.map_or(total,|v|v.timeline.start.ticks)-b}),
 TrimKind::Roll=>{let n=next.filter(|n|n.timeline.start.ticks==b).ok_or("Roll requiere corte contiguo")?;edge_limits(doc,c,i,false)?.intersect(edge_limits(doc,c,n,true)?)},
 TrimKind::Slide=>{
  let left=match prev{Some(p)if p.timeline.end_exclusive.ticks==a=>edge_limits(doc,c,p,false)?,p=>DeltaLimits{min:p.map_or(0,|v|v.timeline.end_exclusive.ticks)-a,max:total-b}};
  let right=match next{Some(n)if n.timeline.start.ticks==b=>edge_limits(doc,c,n,true)?,n=>DeltaLimits{min:-a,max:n.map_or(total,|v|v.timeline.start.ticks)-b}};
  left.intersect(right).intersect(DeltaLimits{min:-a,max:total-b})
 },
 TrimKind::Slip=>DeltaLimits{min:-max_slip(c,h.backward_ticks)?,max:max_slip(c,h.forward_ticks)?},
 TrimKind::RippleOut=>edge_limits(doc,c,i,false)?.intersect(DeltaLimits{min:1-total,max:c.max_frames()as i64-total}),
 TrimKind::RippleIn=>{let max_end=floor_frame(c,boundary(c,a)?.checked_add(i.source_range.end_exclusive.ticks).ok_or("Ripple overflow")?)?;DeltaLimits{min:(b-max_end).max(total-c.max_frames()as i64).max(edge_limits(doc,c,i,true)?.min),max:(b-a-1).min(total-1)}}
 };
 if range.min>range.max{return Err(err("No hay delta geométrico permitido"))}Ok(range)
}
pub fn numeric_plan(doc:&Document,id:&str,kind:TrimKind,text:&str,mode:NumericMode)->Result<(i64,i64,Action)>{
 let(t,p)=track_item(doc,id)?;let i=&t.items[p];let(a,b)=(i.timeline.start.ticks,i.timeline.end_exclusive.ticks);
 let anchor=match kind{TrimKind::In|TrimKind::RippleIn|TrimKind::Slide=>a,TrimKind::Slip=>{if mode==NumericMode::Absolute||text.contains(':'){return Err(err("Slip usa delta de origen en cuadros"))}0},_=>b};
 let wanted=parse_numeric(Clock::new(doc.sequence.profile.fps)?,text,mode,anchor,b-a,kind)?;
 let limits=delta_limits(doc,id,kind)?;let delta=wanted.clamp(limits.min,limits.max);
 if delta==0{return Err(err(format!("Sin cambio · solicitado {wanted}, permitido {}..{}",limits.min,limits.max)))}
 let id=id.to_owned();
 let op=match kind{
 TrimKind::In=>Edit::TrimVideo{id,start_frame:a+delta,end_frame:b},TrimKind::Out=>Edit::TrimVideo{id,start_frame:a,end_frame:b+delta},
 TrimKind::RippleIn=>Edit::RippleStartVideo{id,delta_frames:delta},TrimKind::RippleOut=>Edit::RippleVideo{id,delta_frames:delta},
 TrimKind::Roll=>Edit::RollVideo{left:id,right:t.items[p+1].id.clone(),delta_frames:delta},
 TrimKind::Slip=>Edit::SlipVideo{id,delta_frames:delta},TrimKind::Slide=>Edit::SlideVideo{id,delta_frames:delta}};
 Ok((wanted,delta,validated(doc,op)?))
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum EdgeKind{In,Out,Both}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct EditPoint{pub track:String,pub frame:i64,pub kind:EdgeKind}
pub fn edit_points(doc:&Document,track:Option<&str>)->Vec<EditPoint>{
 let mut out=vec![];for t in doc.sequence.tracks.iter().filter(|t|track.is_none_or(|id|t.id==id)){
  let mut edges=std::collections::BTreeMap::new();for i in &t.items{for(f,k)in [(i.timeline.start.ticks,EdgeKind::In),(i.timeline.end_exclusive.ticks,EdgeKind::Out)]{edges.entry(f).and_modify(|v|*v=EdgeKind::Both).or_insert(k);}}
  out.extend(edges.into_iter().map(|(frame,kind)|EditPoint{track:t.id.clone(),frame,kind}));
 }out.sort_by(|a,b|a.frame.cmp(&b.frame).then(a.track.cmp(&b.track)));out
}
pub fn track_select(doc:&Document,track:Option<&str>,at:i64,forward:bool)->BTreeSet<String>{
 doc.sequence.tracks.iter().filter(|t|track.is_none_or(|id|t.id==id)).flat_map(|t|&t.items).filter(|i|if forward{i.timeline.end_exclusive.ticks>at}else{i.timeline.start.ticks<at}).map(|i|i.id.clone()).collect()
}
/// Union of occupied intervals. Safe mode includes every track, including
/// music. Ignore only full-span music loops if explicitly requested.
pub fn common_gaps(doc:&Document,ignore_music_bed:bool)->Vec<[i64;2]>{
 let total=doc.sequence.frames;
 let mut occupied:Vec<_>=doc.sequence.tracks.iter().flat_map(|t|t.items.iter().filter(move|i|!(ignore_music_bed&&t.role==Role::Music&&matches!(&i.source,Source::Loop(_))&&i.timeline.start.ticks==0&&i.timeline.end_exclusive.ticks==total))).map(|i|(i.timeline.start.ticks,i.timeline.end_exclusive.ticks)).collect();
 occupied.sort_unstable();let mut end=0;let mut gaps=vec![];for(a,b)in occupied{if a>end{gaps.push([end,a]);}end=end.max(b);}if end<total{gaps.push([end,total]);}gaps
}
pub fn selection_action(doc:&Document,ids:&BTreeSet<String>,delta:Option<i64>)->Result<Action>{
 if ids.is_empty()||ids.len()>64{return Err(err("Selecciona 1–64 clips"))}
 let mut video=BTreeSet::new();let mut aux=vec![];
 for id in ids{
  let(t,i)=doc.sequence.tracks.iter().find_map(|t|t.items.iter().find(|i|i.id==*id).map(|i|(t,i))).ok_or("Selección obsoleta")?;
  if t.role==Role::Video{video.insert(id.clone());}
  else if t.role==Role::Dialogue&&i.linked_group.is_some(){
   let owner=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|v|v.linked_group==i.linked_group).ok_or("Grupo sin dueño")?;video.insert(owner.id.clone());
  }else{aux.push((t,i));}
 }
 let mut ops=vec![];
 let shifted=|i:&Item,d:i64|->Result<i64>{Ok(i.timeline.start.ticks.checked_add(d).ok_or("Move overflow")?)};
 for id in &video{let(t,p)=track_item(doc,id)?;let i=&t.items[p];ops.push(if let Some(d)=delta{Edit::MoveVideo{id:id.clone(),track:t.id.clone(),start_frame:shifted(i,d)?}}else{Edit::RemoveMedia{id:id.clone()}});}
 for (t,i) in aux{match (&t.role,&i.source){
  (Role::Graphics,Source::Composition(c))=>{if video.contains(&doc.sequence.compositions.get(c).ok_or("Missing owner")?.owner){continue}ops.push(if let Some(d)=delta{Edit::MoveTitle{id:i.id.clone(),start_frame:shifted(i,d)?,frames:i.timeline.end_exclusive.ticks-i.timeline.start.ticks}}else{Edit::DeleteTitle{id:i.id.clone()}});}
  (Role::Dialogue,Source::Media(asset))=>{if i.locked||!i.effects.is_empty()||!crate::media_ingestion::is_audio(doc,asset)?{return Err(err("Audio independiente requiere fuente importada, sin efectos y desbloqueada"))}
   ops.push(Edit::RemoveAudio{id:i.id.clone()});if let Some(d)=delta{ops.push(Edit::InsertAudio{id:i.id.clone(),asset:asset.clone(),track:t.id.clone(),start_frame:shifted(i,d)?,frames:i.timeline.end_exclusive.ticks-i.timeline.start.ticks,source_start:i.source_range.start.ticks});}}
  _=>return Err(err("La cama musical no admite traslado/borrado masivo; exclúyela expresamente"))
 }}
 if ops.len()>64{return Err(err("Reduce el lote a 64 comandos"))}
 commands::apply(doc,&ops)?;Ok(Action::Edit{ops})
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn editorial_tools_numeric_modes(){let c=Clock::new(Rate::FPS_29_97).unwrap();assert_eq!(parse_numeric(c,"00:01:02:10",NumericMode::Delta,10,20,TrimKind::Out).unwrap(),1860);assert_eq!(parse_numeric(c,"-5",NumericMode::Absolute,10,20,TrimKind::Out).unwrap(),-5);assert_eq!(parse_numeric(c,"12",NumericMode::Duration,10,20,TrimKind::In).unwrap(),8);assert!(parse_numeric(c,"00:01:00;02",NumericMode::Absolute,0,1,TrimKind::Out).is_err());assert!(parse_numeric(c,"00:01:02:30",NumericMode::Absolute,0,1,TrimKind::Out).is_err());}
}
