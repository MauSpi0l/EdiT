//! Editor bridge: export actual clip-local source rasters, then bind an
//! explicitly selected full-coverage tracking result to the journal.
use super::*;
use douno_core::project_v2::{Role,Source};
use douno_linear_render::raster_mask::{TemporalMask,from_binary_runs,from_alpha16};
#[derive(Serialize,Deserialize,PartialEq)]struct Manifest{revision:u64,document_sha256:String,source_sha256:String,item:String,source_start:i64,width:usize,height:usize,raster_sha256:Vec<String>,ranked_regions:Vec<Vec<[f32;4]>>}
fn collect(j:&Path,item:&str,r:&Runner)->Result<(Manifest,Vec<u8>)>{
 let v=commands::view(j)?;let i=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==item).ok_or("Unknown clip")?;
 let Source::Media(source)=&i.source else{return Err(err("Expected media"))};let count=i.timeline.end_exclusive.ticks-i.timeline.start.ticks;if !(1..=120).contains(&count)||i.locked{return Err(err("Unlocked clip with 1–120 frames required; split longer clips first"))}
 let mut m=Manifest{revision:v.status.revision,document_sha256:v.status.document_sha256,source_sha256:source.clone(),item:item.into(),source_start:i.source_range.start.ticks,width:0,height:0,raster_sha256:vec![],ranked_regions:vec![]};let mut rgb=vec![];
 for f in 0..count as u64{let(s,sha,w,h,ppm)=sequence::mask_source(j,item,f,r)?;if s.revision!=m.revision||s.document_sha256!=m.document_sha256||sha!=m.source_sha256||w.min(h)<16||w.max(h)>192{return Err(err("Source frame identity or geometry"))}
 if f==0{m.width=w;m.height=h;}if (w,h)!=(m.width,m.height){return Err(err("Raster geometry changed"))}
 let header=format!("P6\n{w} {h}\n255\n");let bytes=ppm.strip_prefix(header.as_bytes()).ok_or("PPM format")?;if bytes.len()!=w*h*3{return Err(err("Raster length"))}m.raster_sha256.push(format!("{:x}",Sha256::digest(bytes)));m.ranked_regions.push(region_rank::rank(bytes,w,h).unwrap_or_default().into_iter().map(|c|c.bbox).collect());rgb.extend_from_slice(bytes);}
 Ok((m,rgb))
}
pub fn source(j:&Path,item:&str,out:&Path,r:&Runner)->Result<Value>{
 if out.exists(){return Err(err("New tracking directory required"))}
 let(m,rgb)=collect(j,item,r)?;let temp=Temp::new(parent(out))?;fs::write(temp.0.join("frames.rgb"),rgb)?;save_new(&temp.0.join("manifest.json"),&m)?;fs::rename(&temp.0,out)?;Ok(json!({"manifest":m,"applied":false}))
}
pub fn request(j:&Path,item:&str,track:u64,report:&Path,out:&Path,r:&Runner)->Result<Value>{request_impl(j,item,track,report,out,r,false)}
pub fn request_alpha(j:&Path,item:&str,track:u64,report:&Path,out:&Path,r:&Runner)->Result<Value>{request_impl(j,item,track,report,out,r,true)}
fn request_impl(j:&Path,item:&str,track:u64,report:&Path,out:&Path,r:&Runner,alpha:bool)->Result<Value>{
 if fs::metadata(report)?.len()>16*1024*1024||track==0{return Err(err("Tracking report budget"))}
 let bytes=fs::read(report)?;let v:Value=serde_json::from_slice(&bytes)?;let(m,_)=collect(j,item,r)?;
 let association=v["association"].as_str().ok_or("Missing association")?;
 if douno_linear_render::tracking_adaptive_masks::association_profile(association).is_none()||v["applied"]!=false||v["source_sha256"]!=m.source_sha256||v["width"]!=m.width||v["height"]!=m.height||v["raster_sha256"]!=json!(m.raster_sha256){return Err(err("Report does not match actual decoded clip frames"))}
 let fs=v["frames"].as_array().ok_or("Missing frames")?;if fs.len()!=m.raster_sha256.len(){return Err(err("Incomplete trajectory"))}
 let mut masks=vec![];let mut estimates=0;let alphas=if alpha{Some(v["quality"]["alpha"].as_array().ok_or("No reviewed alpha receipts")?)}else{None};for (i,f) in fs.iter().enumerate(){if f["frame"]!=i{return Err(err("Frame order"))}let items=f["items"].as_array().ok_or("Missing items")?;
 let mut matches=items.iter().filter(|x|x["id"]==track);let x=matches.next().ok_or("Selected track missing")?;if matches.next().is_some(){return Err(err("Duplicate identity"))}
 let state=x["state"].as_str().ok_or("Missing state")?;
 if !matches!(state,"semantic_anchor"|"measured_supported_mask_estimate"|"partial_visible_estimate"|"spatial_supported_mask_estimate")||!x["uncertainty"].as_f64().is_some_and(|u|(0.0..=0.38).contains(&u)){return Err(err("Unresolved mask; review or choose a shorter clip"))}
 if i==0&&state!="semantic_anchor"{return Err(err("First mask must be anchored"))}if state!="semantic_anchor"{estimates+=1}
 let runs:Vec<[usize;2]>=serde_json::from_value(x["mask_runs"].clone())?;let binary=from_binary_runs(m.width,m.height,&runs).ok_or("Invalid alpha intervals")?;
 if let Some(receipts)=alphas{
 let mut matches=receipts.iter().filter(|z|z["frame"]==i&&z["id"]==track);let z=matches.next().ok_or("Missing alpha receipt; no implicit binary fallback")?;
 if matches.next().is_some(){return Err(err("Duplicate alpha receipt"))}
 let a:Vec<u16>=serde_json::from_value(z["alpha16"].clone())?;
 let b:Vec<u8>=binary.decode().ok_or("Binary decode")?.iter().map(|&v|u8::from(v!=0)).collect();
 let ab:Vec<u8>=a.iter().flat_map(|v|v.to_le_bytes()).collect();
 if a.len()!=b.len()||z["binary_sha256"]!=format!("{:x}",Sha256::digest(&b))||z["alpha_sha256"]!=format!("{:x}",Sha256::digest(&ab))||!z["residual"].as_f64().is_some_and(|v|(0.0..=1e-6).contains(&v)){return Err(err("Alpha receipt integrity"))}
 let(mut unknown,mut intersection,mut union)=(0,0,0);
 for k in 0..b.len(){let(xx,yy)=(k%m.width,k/m.width);let edge=(yy.saturating_sub(1)..=(yy+1).min(m.height-1)).any(|y|(xx.saturating_sub(1)..=(xx+1).min(m.width-1)).any(|x|b[y*m.width+x]!=b[k]));
 if edge{unknown+=1}else if a[k]!=u16::from(b[k])*65535{return Err(err("Alpha changes definite trimap pixels"))}
 intersection+=usize::from(b[k]==1&&a[k]>=32768);union+=usize::from(b[k]==1||a[k]>=32768);}
 if unknown==0||z["unknown_count"]!=unknown||100*intersection<95*union{return Err(err("Alpha contour agreement"))}
 for other in items.iter().filter(|z|z["id"]!=track&&!z["mask_runs"].is_null()){let rr:Vec<[usize;2]>=serde_json::from_value(other["mask_runs"].clone())?;let ob=from_binary_runs(m.width,m.height,&rr).ok_or("Other mask invalid")?.decode().ok_or("Other mask decode")?;if a.iter().zip(ob).any(|(&a,b)|a!=0&&b!=0){return Err(err("Alpha overlaps another measured mask"))}}
 masks.push(from_alpha16(m.width,m.height,&a).ok_or("Alpha storage budget")?);
 }else{masks.push(binary);}
 }
 let mask=TemporalMask{frames:masks};if !mask.valid(){return Err(err("Temporal effect storage budget"))}
 let op=commands::Edit::SetTemporalMask{id:item.into(),source_sha256:m.source_sha256,source_start:m.source_start,track_id:track,association:association.into(),evidence_sha256:format!("{:x}",Sha256::digest(&bytes)),mask};
 let req=commands::Request{expected_revision:m.revision,request_id:format!("track:{}",key(&(m.revision,&op))?),change:commands::Action::Edit{ops:vec![op]}};
 let receipt=commands::preview(j,&req)?;save_new(out,&req)?;Ok(json!({"preview":receipt,"frames":fs.len(),"estimated_frames":estimates,"alpha_mode":alpha,"association":association,"applied":false,"scope":"review then commit; report bound to actual source rasters, not a proof of neural correctness"}))
}
