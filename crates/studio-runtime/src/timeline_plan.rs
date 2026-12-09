//! Read-only canonical timeline dependency ledger. Keys are dependency
//! fingerprints, not executable cache tickets; provider/version/raster and
//! actual artifact hashes must still be bound by each consumer.
use super::*;
use douno_core::project_v2::{Role,Source};
#[derive(Serialize)]pub struct FramePlan{pub frame:u64,pub audio:String,pub source_video:Vec<String>,pub spatial_inputs:Vec<String>,pub visual:String}
pub fn plan(j:&Path,start:u64,count:u64)->Result<Value>{
 let(doc,original,status)=commands::render_snapshot(j)?;doc.sequence.validate()?;
 if fingerprint(&original)?!=doc.dependencies_sha256{return Err(err("Changed media dependencies"))}
 let seq=&doc.sequence;if count==0||count>120||start.checked_add(count).is_none_or(|v|v>seq.frames as u64){return Err(err("Timeline plan range"))}
 let mut frames=vec![];
 for f in start..start+count{
 let a=seq.profile.checked_samples_at(f)?;let b=seq.profile.checked_samples_at(f+1)?;
 let mut sources=vec![];let mut spatial=vec![];let mut visuals=vec![];let mut audio=vec![];
 for t in &seq.tracks{
 let ix=t.items.partition_point(|i|i.timeline.end_exclusive.ticks<=f as i64);
 let Some(i)=t.items.get(ix).filter(|i|i.timeline.start.ticks<=f as i64)else{continue};
 let local=f-i.timeline.start.ticks as u64;let origin=seq.profile.checked_samples_at(i.timeline.start.ticks as u64)?;
 let fx=i.effects.iter().map(|id|doc.effects.get(id).ok_or("Missing effect")).collect::<std::result::Result<Vec<_>,_>>()?;
 match &t.role{
 Role::Video=>{let Source::Media(asset)=&i.source else{return Err(err("Video source"))};
 let sample=i.source_range.start.ticks.checked_add(a-origin).ok_or("Sample overflow")?;
 let source=key(&("source-sample-v1",asset,sample,&seq.profile.fps))?;
 let visual=key(&("clip-visual-v1",&source,&i.id,&t.id,local,&fx))?;
 sources.push(source.clone());spatial.push(key(&("spatial-input-v1",source))?);visuals.push(visual);}
 Role::Graphics=>{let Source::Composition(id)=&i.source else{return Err(err("Graphics source"))};visuals.push(key(&("graphic-v1",&t.id,&i.id,local,&seq.compositions[id],&fx))?);}
 Role::Dialogue|Role::Music=>{let sample=i.source_range.start.ticks.checked_add(a-origin).ok_or("Audio offset overflow")?;audio.push(key(&("audio-contributor-v1",&t.id,&i.id,&i.source,sample,b-a,&fx))?);}
 }
 }
 frames.push(FramePlan{frame:f,audio:key(&("audio-range-v1",a,b,&doc.dependencies_sha256,&doc.settings,audio))?,source_video:sources,spatial_inputs:spatial,visual:key(&("composite-v1",&seq.profile,&doc.dependencies_sha256,&doc.settings,visuals))?});
 }
 Ok(json!({"revision":status.revision,"document_sha256":status.document_sha256,"frames":frames,"scope":"timeline dependency fingerprints only; bind provider/version, temporal halo, mix/HDR settings and artifact integrity before reuse","applied":false}))
}
