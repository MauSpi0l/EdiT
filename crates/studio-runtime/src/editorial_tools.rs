//! Editorial intent resolution over existing schema-2 and journal commands.
//! Source marks are 48k sample ticks, destination marks sequence frames.
//! No floating point time, no media copies, no second mutable model.
use crate::{commands::{self,Action,Edit,Splice},migration::Document,timebase::Clock,Result,err};
use douno_core::project_v2::{Role,Source,Item};
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Marks{pub source_in:Option<i64>,pub source_out:Option<i64>,pub timeline_in:Option<i64>,pub timeline_out:Option<i64>}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Resolved{pub source_in:i64,pub source_out:i64,pub timeline_in:i64,pub timeline_out:i64}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Policy{Insert,#[default] Overwrite,Reject}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum Alignment{#[default] Start,Reference}
fn boundary(c:Clock,f:i64)->Result<i64>{Ok(c.boundary(f.try_into()?)?.try_into()?)}
fn span(c:Clock,a:i64,b:i64)->Result<i64>{Ok(c.span(a.try_into()?,b.try_into()?)?.try_into()?)}
/// Find the exact frame boundary for a sample count; do not round a
/// fractional-rate edit to a different source range silently.
fn exact_frame(c:Clock,s:i64)->Result<i64>{
 if s<0{return Err(err("Punto calculado anterior a cero"))}
 let(mut a,mut b)=(0,c.max_frames()as i64);
 while a<b{let m=a+(b-a)/2;if boundary(c,m)?<s{a=m+1}else{b=m}}
 if boundary(c,a)?!=s{return Err(err("La marca de origen no coincide con un límite exacto de fotograma; ajusta las marcas"))}Ok(a)
}
fn floor_frame(c:Clock,s:i64)->Result<i64>{
 if s<0{return Err(err("Punto anterior a cero"))}
 let(mut a,mut b)=(0,c.max_frames()as i64);
 while a<b{let m=a+(b-a+1)/2;if boundary(c,m)?<=s{a=m}else{b=m-1}}Ok(a)
}
pub fn resolve(c:Clock,available:i64,playhead:i64,mut m:Marks)->Result<Resolved>{
 if available<=0||playhead<0||m.source_in.is_some_and(|x|x<0)||m.source_out.is_some_and(|x|x<=0||x>available)||m.timeline_in.is_some_and(|x|x<0)||m.timeline_out.is_some_and(|x|x<=0){return Err(err("Marcas fuera de límites"))}
 if m.timeline_in.is_none()&&m.timeline_out.is_none(){m.timeline_in=Some(playhead);}
 if m.source_in.is_none()&&m.source_out.is_none(){m.source_in=Some(0);}
 // When fewer than three marks exist, use the longest whole-frame
 // source interval that fits the declared source bounds.
 if m.timeline_in.is_some()^m.timeline_out.is_some(){
  let at=m.timeline_in.or(m.timeline_out).unwrap();
  if m.source_in.is_none()||m.source_out.is_none(){
   let si=m.source_in.unwrap_or(0);let so=m.source_out.unwrap_or(available);
   let d=so.checked_sub(si).ok_or("Source span overflow")?;
   if d<=0{return Err(err("Intervalo de origen vacío"))}
   if m.timeline_in.is_some(){let end=floor_frame(c,boundary(c,at)?.checked_add(d).ok_or("Timeline overflow")?)?;let n=span(c,at,end)?;if m.source_in.is_some(){m.source_out=Some(si+n);}else{m.source_in=Some(so-n);}m.timeline_out=Some(end);}
   else{let end=at;let target=boundary(c,end)?.saturating_sub(d).max(0);let floor=floor_frame(c,target)?;let start=if boundary(c,floor)?==target{floor}else{floor+1};let n=span(c,start,end)?;if m.source_in.is_some(){m.source_out=Some(si+n);}else{m.source_in=Some(so-n);}m.timeline_in=Some(start);}
  }
 }
 let (si,so,ti,to)=match(m.source_in,m.source_out,m.timeline_in,m.timeline_out){
  (Some(a),Some(b),Some(t),None)=>(a,b,t,exact_frame(c,boundary(c,t)?.checked_add(b.checked_sub(a).ok_or("Source overflow")?).ok_or("Timeline overflow")?)?),
  (Some(a),Some(b),None,Some(t))=>(a,b,exact_frame(c,boundary(c,t)?.checked_sub(b.checked_sub(a).ok_or("Source overflow")?).ok_or("Timeline overflow")?)?,t),
  (Some(a),None,Some(t),Some(u))=>(a,a.checked_add(span(c,t,u)?).ok_or("Source overflow")?,t,u),
  (None,Some(b),Some(t),Some(u))=>(b.checked_sub(span(c,t,u)?).ok_or("Source overflow")?,b,t,u),
  (Some(a),Some(b),Some(t),Some(u))=>(a,b,t,u),
  _=>return Err(err("Se necesitan tres puntos compatibles"))
 };
 if si<0||so<=si||so>available||ti<0||to<=ti||to>c.max_frames()as i64{return Err(err("Edición fuera de handles o duración mínima"))}
 if span(c,ti,to)?!=so-si{return Err(err("Duraciones distintas: requiere Fit to Fill; no se aplica retiming implícito"))}
 Ok(Resolved{source_in:si,source_out:so,timeline_in:ti,timeline_out:to})
}
/// Common pure plan and final validation. The only mutating authority remains
/// commands::commit, which checks expected_revision again.
pub fn placement(doc:&Document,id:String,asset:String,track:String,dialogue:Option<String>,sync:Vec<String>,policy:Policy,resolved:Resolved)->Result<Action>{
 let c=Clock::new(doc.sequence.profile.fps)?;let a=doc.sequence.assets.get(&asset).ok_or("Fuente no registrada")?;
 let x=resolve(c,a.available_samples.ok_or("Duración no verificada")?,resolved.timeline_in,Marks{source_in:Some(resolved.source_in),source_out:Some(resolved.source_out),timeline_in:Some(resolved.timeline_in),timeline_out:Some(resolved.timeline_out)})?;
 let frames=x.timeline_out-x.timeline_in;
 let op=match policy{Policy::Reject=>Edit::InsertMedia{id,asset,video_track:track,dialogue_track:dialogue,start_frame:x.timeline_in,frames,source_start:x.source_in},
 Policy::Insert|Policy::Overwrite=>Edit::Splice{plan:Splice{id,asset,track,dialogue,at:x.timeline_in,frames,source_start:x.source_in,sync:(policy==Policy::Insert).then_some(sync)}}};
 validated(doc,op)
}
pub fn clip_at<'a>(doc:&'a Document,track:&str,t:i64)->Option<&'a Item>{
 let items=&doc.sequence.tracks.iter().find(|x|x.id==track)?.items;
 let i=items.partition_point(|x|x.timeline.end_exclusive.ticks<=t);
 items.get(i).filter(|x|x.timeline.start.ticks<=t)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Handles{pub backward_ticks:i64,pub forward_ticks:i64,pub duration_frames:i64,pub previous_end:Option<i64>,pub next_start:Option<i64>}
pub fn handles(doc:&Document,id:&str)->Result<Handles>{
 let track=doc.sequence.tracks.iter().find(|t|t.items.iter().any(|i|i.id==id)).ok_or("Clip desconocido")?;
 let pos=track.items.iter().position(|i|i.id==id).unwrap();let item=&track.items[pos];
 let Source::Media(asset)=&item.source else{return Err(err("Handles requieren una fuente de media"))};
 let limit=doc.sequence.assets.get(asset).and_then(|a|a.available_samples).ok_or("Duración de origen no verificada")?;
 let (pre,post)=crate::transitions::plan(doc)?.reserve.get(id).copied().unwrap_or_default();
 Ok(Handles{backward_ticks:item.source_range.start.ticks-pre,forward_ticks:limit-item.source_range.end_exclusive.ticks-post,duration_frames:item.timeline.end_exclusive.ticks-item.timeline.start.ticks,previous_end:pos.checked_sub(1).map(|i|track.items[i].timeline.end_exclusive.ticks),next_start:track.items.get(pos+1).map(|i|i.timeline.start.ticks)})
}
pub fn replacement(doc:&Document,id:&str,asset:&str,mark:i64,playhead:i64,alignment:Alignment)->Result<Action>{
 let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Selecciona clip de video")?;
 if !matches!(&item.source,Source::Media(_)){return Err(err("Replace requiere media"))}
 let c=Clock::new(doc.sequence.profile.fps)?;
 let start=match alignment{Alignment::Start=>mark,Alignment::Reference=>{
 if !(item.timeline.start.ticks..item.timeline.end_exclusive.ticks).contains(&playhead){return Err(err("Playhead fuera del clip destino"))}
 mark.checked_sub(span(c,item.timeline.start.ticks,playhead)?).ok_or("Reference overflow")?}};
 validated(doc,Edit::ReplaceVideo{id:id.into(),asset:asset.into(),source_start:start})
}
pub fn validated(doc:&Document,op:Edit)->Result<Action>{commands::apply(doc,std::slice::from_ref(&op))?;Ok(Action::Edit{ops:vec![op]})}
/// Exact source-to-target speed, independent of the playback provider.
pub fn fit_ratio(c:Clock,source_ticks:i64,a:i64,b:i64)->Result<(u64,u64)>{
 let target=span(c,a,b)?;if source_ticks<=0||target<=0{return Err(err("Duración no válida"))}
 let(mut x,mut y)=(source_ticks as u64,target as u64);if u128::from(x)>8*u128::from(y)||u128::from(y)>8*u128::from(x){return Err(err("Velocidad fuera de 1/8–8x"))}
 let(n,d)=(x,y);while y!=0{let r=x%y;x=y;y=r;}Ok((n/x,d/x))
}
#[cfg(test)]mod tests{
 use super::*;use douno_core::time::Rate;
 #[test]fn editorial_tools_four_resolvers(){let c=Clock::new(Rate::FPS_30).unwrap();let r=Resolved{source_in:3200,source_out:11200,timeline_in:4,timeline_out:9};for m in [Marks{source_in:Some(3200),source_out:Some(11200),timeline_in:Some(4),timeline_out:None},Marks{source_in:Some(3200),source_out:Some(11200),timeline_in:None,timeline_out:Some(9)},Marks{source_in:Some(3200),source_out:None,timeline_in:Some(4),timeline_out:Some(9)},Marks{source_in:None,source_out:Some(11200),timeline_in:Some(4),timeline_out:Some(9)}]{assert_eq!(resolve(c,48000,0,m).unwrap(),r)}}
 #[test]fn editorial_tools_default_and_conflict(){let c=Clock::new(Rate::FPS_30).unwrap();let x=resolve(c,8100,10,Marks::default()).unwrap();assert_eq!((x.source_in,x.source_out,x.timeline_in,x.timeline_out),(0,8000,10,15));assert!(resolve(c,48000,0,Marks{source_in:Some(0),source_out:Some(3200),timeline_in:Some(0),timeline_out:Some(3)}).is_err());assert_eq!(fit_ratio(c,4800,0,2).unwrap(),(3,2));}
 #[test]fn editorial_tools_fractional_boundaries(){let c=Clock::new(Rate::FPS_29_97).unwrap();let n=span(c,17,24).unwrap();let r=resolve(c,48000,0,Marks{source_in:Some(5),source_out:Some(5+n),timeline_in:Some(17),timeline_out:None}).unwrap();assert_eq!(r.timeline_out,24);assert!(resolve(c,48000,0,Marks{source_in:Some(5),source_out:Some(6+n),timeline_in:Some(17),timeline_out:None}).is_err());}
}

mod advanced;
pub use advanced::*;

/// Bake a short, video-only fit into native frame edits. The journal, preview,
/// export and undo use exactly the same mapping without changing schema 2.
pub fn fit_picture(doc: &Document, id: &str, asset: &str, track: &str, marks: Marks) -> Result<Action> {
    let (Some(si), Some(so), Some(start), Some(end)) =
        (marks.source_in, marks.source_out, marks.timeline_in, marks.timeline_out)
    else { return Err(err("Se requieren cuatro marcas")); };
    let available = doc.sequence.assets.get(asset).and_then(|a| a.available_samples)
        .ok_or("Duración de origen desconocida")?;
    let clock = Clock::new(doc.sequence.profile.fps)?;
    if si < 0 || so <= si || so > available || start < 0 || end <= start
        || end > clock.max_frames() as i64 || end - start > 64 {
        return Err(err("Verifica el origen y selecciona de 1 a 64 cuadros de destino"));
    }
    let (p,q) = fit_ratio(clock, so-si, start, end)?;
    let mut ops = Vec::new();
    for frame in start..end {
        let elapsed = span(clock, start, frame)?;
        let offset = (i128::from(elapsed) * i128::from(p) / i128::from(q)) as i64;
        let sample = si + offset;
        // No reads past the asset. Each schema-2 item must have a full
        // frame of source handles even when slowing down the last frame.
        if available - sample < span(clock,frame,frame+1)? {
            return Err(err("Falta margen de origen para el último cuadro"));
        }
        ops.push(Edit::InsertMedia {
            id: format!("{id}-{}",frame-start), asset: asset.into(), video_track: track.into(),
            dialogue_track: None, start_frame: frame, frames: 1, source_start: sample,
        });
    }
    commands::apply(doc, &ops)?;
    Ok(Action::Edit { ops })
}
