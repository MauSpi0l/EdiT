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
pub fn request(j:&Path,item:&str,track:u64,report:&Path,out:&Path,r:&Runner)->Result<Value>{request_impl(j,item,track,report,out,r,false,None,None)}
pub fn request_alpha(j:&Path,item:&str,track:u64,report:&Path,out:&Path,r:&Runner)->Result<Value>{request_impl(j,item,track,report,out,r,true,None,None)}
pub fn request_depth(j:&Path,item:&str,near:u64,far:u64,report:&Path,depth:&Path,out:&Path,r:&Runner)->Result<Value>{request_impl(j,item,near,report,out,r,false,Some((depth,far)),None)}
fn request_impl(j:&Path,item:&str,track:u64,report:&Path,out:&Path,r:&Runner,alpha:bool,depth:Option<(&Path,u64)>,expected:Option<&Manifest>)->Result<Value>{
 if fs::metadata(report)?.len()>16*1024*1024||track==0{return Err(err("Tracking report budget"))}
 let bytes=fs::read(report)?;let v:Value=serde_json::from_slice(&bytes)?;let(m,_)=collect(j,item,r)?;
 if expected.is_some_and(|v|v!=&m){return Err(err("Composition manifest stale"))}
 let association=v["association"].as_str().ok_or("Missing association")?;
 if douno_linear_render::tracking_adaptive_masks::association_profile(association).is_none()||v["applied"]!=false||v["source_sha256"]!=m.source_sha256||v["width"]!=m.width||v["height"]!=m.height||v["raster_sha256"]!=json!(m.raster_sha256){return Err(err("Report does not match actual decoded clip frames"))}
 let fs=v["frames"].as_array().ok_or("Missing frames")?;if fs.len()!=m.raster_sha256.len(){return Err(err("Incomplete trajectory"))}
 let mut evidence=Sha256::new();evidence.update(&bytes);
 let depth_report=if let Some((path,far))=depth{
 if far==0||far==track||std::fs::metadata(path)?.len()>16*1024*1024{return Err(err("Depth evidence budget"))}
 let db=std::fs::read(path)?;let d:Value=serde_json::from_slice(&db)?;
 if d["applied"]!=false||d["source_sha256"]!=m.source_sha256||d["association"]!=association||!d["convention"].as_str().is_some_and(|s|s.starts_with("relative_inverse_depth_larger_nearer;"))||d["frames"].as_array().map(Vec::len)!=Some(fs.len()){return Err(err("Depth source or convention mismatch"))}
 evidence.update((db.len()as u64).to_le_bytes());evidence.update(&db);Some((d,far))
 }else{None};
 let mut masks=vec![];let mut estimates=0;let alphas=if alpha{Some(v["quality"]["alpha"].as_array().ok_or("No reviewed alpha receipts")?)}else{None};for (i,f) in fs.iter().enumerate(){if f["frame"]!=i{return Err(err("Frame order"))}let items=f["items"].as_array().ok_or("Missing items")?;
 let mut matches=items.iter().filter(|x|x["id"]==track);let x=matches.next().ok_or("Selected track missing")?;if matches.next().is_some(){return Err(err("Duplicate identity"))}
 let state=x["state"].as_str().ok_or("Missing state")?;
 if !matches!(state,"semantic_anchor"|"measured_supported_mask_estimate"|"partial_visible_estimate"|"spatial_supported_mask_estimate")||!x["uncertainty"].as_f64().is_some_and(|u|(0.0..=0.38).contains(&u)){return Err(err("Unresolved mask; review or choose a shorter clip"))}
 if i==0&&state!="semantic_anchor"{return Err(err("First mask must be anchored"))}if state!="semantic_anchor"{estimates+=1}
 let runs:Vec<[usize;2]>=serde_json::from_value(x["mask_runs"].clone())?;let binary=from_binary_runs(m.width,m.height,&runs).ok_or("Invalid alpha intervals")?;
 if let Some((d,far))=&depth_report{
 let row=&d["frames"][i];if row["frame"]!=i||row["raster_sha256"]!=m.raster_sha256[i]||!row["map_sha256"].as_str().is_some_and(|s|s.len()==64&&s.bytes().all(|x|x.is_ascii_digit()||(b'a'..=b'f').contains(&x))){return Err(err("Depth frame missing or mismatched"))}
 let far_item=items.iter().find(|x|x["id"]==*far).ok_or("Far identity missing")?;
 for (id,mask_item) in [(track,x),(*far,far_item)]{
 let rs:Vec<[usize;2]>=serde_json::from_value(mask_item["mask_runs"].clone())?;
 let mb=from_binary_runs(m.width,m.height,&rs).ok_or("Depth mask intervals")?.decode().ok_or("Depth binary decode")?;
 let mb:Vec<u8>=mb.iter().map(|&z|u8::from(z!=0)).collect();
 let mut candidates=row["objects"].as_array().ok_or("Missing depth objects")?.iter().filter(|o|o["id"]==id);
 let o=candidates.next().ok_or("Missing depth identity")?;
 if candidates.next().is_some()||o["state"]!="relative_inverse_depth"||o["measured_index"].is_null()||o["measured_index"]!=mask_item["measured_index"]||o["mask_sha256"]!=format!("{:x}",Sha256::digest(&mb)){return Err(err("Depth mask identity mismatch"))}
 }
 let a=track.min(*far);let b=track.max(*far);let ordered=|r:&Value|r["a"]==a&&r["b"]==b&&r["nearer"]==track;
 if !row["relations"].as_array().is_some_and(|v|v.iter().any(|r|ordered(r)&&r["state"]=="separated_relative_depth"&&r["margin"].as_f64().is_some_and(|x|x>=0.05)))||i>0&&!row["temporal"].as_array().is_some_and(|v|v.iter().any(|r|ordered(r)&&r["state"]=="temporally_confirmed")){return Err(err("Unconfirmed depth order; no automatic foreground selection"))}
 }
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
 let op=commands::Edit::SetTemporalMask{id:item.into(),source_sha256:m.source_sha256,source_start:m.source_start,track_id:track,association:association.into(),evidence_sha256:format!("{:x}",evidence.finalize()),mask};
 let req=commands::Request{expected_revision:m.revision,request_id:format!("track:{}",key(&(m.revision,&op))?),change:commands::Action::Edit{ops:vec![op]}};
 let receipt=commands::preview(j,&req)?;save_new(out,&req)?;Ok(json!({"preview":receipt,"frames":fs.len(),"estimated_frames":estimates,"alpha_mode":alpha,"depth_mode":depth_report.is_some(),"association":association,"applied":false,"scope":"review then commit; report bound to actual source rasters, not a proof of neural correctness"}))
}

 /// Explicitly reviewed projected graphic placement. Binds the reference
 /// raster hashes and the overlay source and timing, using existing journal
 /// transactions. No implicit interpolation or placement through gaps.
 pub fn request_projective(j:&Path,reference:&str,overlay:&str,track:u64,report:&Path,out:&Path,r:&Runner)->Result<Value>{request_projective_impl(j,reference,overlay,track,report,out,r,None)}
 fn request_projective_impl(j:&Path,reference:&str,overlay:&str,track:u64,report:&Path,out:&Path,r:&Runner,expected:Option<&Manifest>)->Result<Value>{
 if track==0||fs::metadata(report)?.len()>16*1024*1024{return Err(err("Projective evidence budget"))}
 let bytes=fs::read(report)?;let v:Value=serde_json::from_slice(&bytes)?;let(m,_)=collect(j,reference,r)?;
 if expected.is_some_and(|v|v!=&m){return Err(err("Composition manifest stale"))}
 if v["applied"]!=false||v["source_sha256"]!=m.source_sha256||v["track"]!=track||v["anchor_frame"]!=0||douno_linear_render::tracking_adaptive_masks::association_profile(v["association"].as_str().unwrap_or("")).is_none(){return Err(err("Invalid projective evidence binding"))}
 let rows=v["frames"].as_array().ok_or("Missing projective frames")?;
 if rows.len()!=m.raster_sha256.len(){return Err(err("Complete trajectory required"))}
 let mut frames=vec![];
 for(i,f)in rows.iter().enumerate(){
 if f["frame"]!=i||f["raster_sha256"]!=m.raster_sha256[i]{return Err(err("Projective raster mismatch"))}
 let state=f["state"].as_str().ok_or("Missing projective state")?;
 if (i==0&&state!="explicit_anchor")||(i>0&&!matches!(state,"exact_reuse"|"projective_review_candidate")){return Err(err("Unresolved projective trajectory"))}
 if state=="exact_reuse"&&(i==0||m.raster_sha256[i]!=m.raster_sha256[0]||f["polygon_px"]!=rows[0]["polygon_px"]){return Err(err("Invalid projective reuse"))}
 if state=="projective_review_candidate"&&(!f["validation_rmse_px"].as_f64().is_some_and(|v|(0.0..=2.).contains(&v))||!f["validation_p90_px"].as_f64().is_some_and(|v|(0.0..=2.5).contains(&v))||!f["validation_samples"].as_u64().is_some_and(|v|v>=4)){return Err(err("Projective held-out evidence"))}
 let q:[[f64;2];4]=serde_json::from_value(f["polygon_px"].clone())?;let mut norm=[[0;2];4];
 for k in 0..4{for a in 0..2{let size=if a==0{m.width}else{m.height}as f64;let z=q[k][a]/size;if !(0.0..1.).contains(&z){return Err(err("Projective corner outside source"))}norm[k][a]=(z*1e6).round()as u32;}}frames.push(norm);
 }
 let quad=douno_linear_render::projective_placement::TemporalQuad{frames};if !quad.valid(){return Err(err("Invalid projective quad"))}
 let v=commands::view(j)?;if v.status.revision!=m.revision||v.status.document_sha256!=m.document_sha256{return Err(err("Journal changed during projective proof"))}
 let item=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|x|x.id==overlay).ok_or("Unknown overlay")?;
 let Source::Media(sha)=&item.source else{return Err(err("Expected overlay media"))};
 let op=commands::Edit::SetProjectivePlacement{id:overlay.into(),source_sha256:sha.clone(),source_start:item.source_range.start.ticks,reference_id:reference.into(),reference_sha256:m.source_sha256,reference_start:m.source_start,track_id:track,evidence_sha256:format!("{:x}",Sha256::digest(&bytes)),quad};
 let req=commands::Request{expected_revision:m.revision,request_id:format!("projective:{}",key(&(m.revision,&op))?),change:commands::Action::Edit{ops:vec![op]}};
 let receipt=commands::preview(j,&req)?;save_new(out,&req)?;Ok(json!({"preview":receipt,"frames":rows.len(),"applied":false,"scope":"source-bound projective candidate; explicit review; no metric claim"}))
 }

 /// R4 explicit review bridge. The native journal validators remain authority.
 /// A crop or audio cue is not an edit; only supported mask/depth/projective
 /// effects can be prepared. No automatic commit.
 pub fn request_composition(j:&Path,bundle:&Path,review:&Path,masks:&Path,mode:&str,aux:&str,target:&str,out:&Path,r:&Runner)->Result<Value>{
 fn bytes(p:&Path,limit:u64)->Result<Vec<u8>>{let mut b=vec![];File::open(p)?.take(limit+1).read_to_end(&mut b)?;if b.len()as u64>limit{return Err(err("Composition evidence budget"))}Ok(b)}
 fn hash(b:&[u8])->String{format!("{:x}",Sha256::digest(b))}
 let mb=bytes(&bundle.join("manifest.json"),2*1024*1024)?;let m:Manifest=serde_json::from_slice(&mb)?;
 if !(16..=192).contains(&m.width)||!(16..=192).contains(&m.height){return Err(err("Composition grid"))}
 let rb=bytes(review,32*1024*1024)?;let v:Value=serde_json::from_slice(&rb)?;
 let sb=bytes(masks,16*1024*1024)?;let z:Value=serde_json::from_slice(&sb)?;
 if v["applied"]!=false||v["manifest_sha256"]!=hash(&mb)||v["mask_report_sha256"]!=hash(&sb)||v["source_sha256"]!=m.source_sha256||v["association"]!=z["association"]||z["source_sha256"]!=m.source_sha256||v["grid"]!=json!([m.width,m.height])||z["raster_sha256"]!=json!(m.raster_sha256){return Err(err("Composition source or evidence mismatch"))}
 let roles=v["intent"]["roles"].as_array().ok_or("Missing editorial intent")?;let mut primary=roles.iter().filter(|x|x["role"]=="primary");
 let p=primary.next().ok_or("Missing primary identity")?;let id=p["id"].as_u64().filter(|&x|x>0).ok_or("Invalid primary")?;
 if primary.next().is_some()||p["protect"]!=true{return Err(err("Ambiguous primary"))}
 let rows=v["frames"].as_array().ok_or("Missing composition frames")?;let raw=z["frames"].as_array().ok_or("Missing masks")?;
 if rows.len()!=m.raster_sha256.len()||raw.len()!=rows.len()||!(1..=120).contains(&rows.len()){return Err(err("Incomplete composition"))}
 for(i,(f,g))in rows.iter().zip(raw).enumerate(){
 if f["frame"]!=i||g["frame"]!=i||f["raster_sha256"]!=m.raster_sha256[i]||f["primary_observed"]!=true||f["focus_rank"]["state"]!="explicit_identity_review"||f["focus_rank"]["primary"]["track_id"]!=id{return Err(err("Unresolved composition focus"))}
 let observations=z["measured"][i]["observations"].as_array().ok_or("Missing measured observations")?;
 let mut items=g["items"].as_array().ok_or("Missing mask items")?.iter().filter(|x|x["id"]==id);let x=items.next().ok_or("Missing primary mask")?;
 if items.next().is_some()||x["measured_index"].is_null()||!matches!(x["state"].as_str(),Some("semantic_anchor"|"measured_supported_mask_estimate"|"partial_visible_estimate"))||!x["uncertainty"].as_f64().is_some_and(|x|(0.0..=0.38).contains(&x)){return Err(err("Unmeasured primary mask"))}
 if z["measured"][i]["frame"]!=i||observations.iter().filter(|o|o["id"]==id&&o["detection_index"]==x["measured_index"]).count()!=1{return Err(err("Primary observation binding"))}
 let rs:Vec<[usize;2]>=serde_json::from_value(x["mask_runs"].clone())?;
 let bin=from_binary_runs(m.width,m.height,&rs).ok_or("Primary intervals")?.decode().ok_or("Primary mask decode")?;
 let bin:Vec<u8>=bin.iter().map(|&x|u8::from(x!=0)).collect();
 if !bin.contains(&1)||f["focus_rank"]["primary"]["mask_sha256"]!=hash(&bin){return Err(err("Primary mask hash"))}
 }
 // Snapshot reviewed bytes into private temporary files; native validators
 // consume those exact bytes, not mutable input paths.
 let tmp=Temp::new(parent(out))?;let mask_path=tmp.0.join("masks.json");fs::write(&mask_path,&sb)?;
 let req=tmp.0.join("request.json");
 let receipt=match mode{
 "primary" if aux=="-"&&target=="-"=>request_impl(j,&m.item,id,&mask_path,&req,r,false,None,Some(&m))?,
 "depth"=>{
 let b=bytes(Path::new(aux),16*1024*1024)?;if v["depth_report_sha256"]!=hash(&b){return Err(err("Unreviewed depth"))}
 let far:u64=target.parse()?;let p=tmp.0.join("depth.json");fs::write(&p,&b)?;
 request_impl(j,&m.item,id,&mask_path,&req,r,false,Some((&p,far)),Some(&m))?
 },
 "projective"=>{
 let b=bytes(Path::new(aux),16*1024*1024)?;let g:Value=serde_json::from_slice(&b)?;
 if v["geometry_report_sha256"]!=hash(&b)||g["mask_report_sha256"]!=hash(&sb)||g["track"]!=id{return Err(err("Unreviewed geometry"))}
 let p=tmp.0.join("geometry.json");fs::write(&p,&b)?;
 request_projective_impl(j,&m.item,target,id,&p,&req,r,Some(&m))?
 },_=>return Err(err("Unsupported composition action; crop and AV cues remain review-only"))};
 let request=commands::read_request(&req)?;save_new(out,&request)?;
 Ok(json!({"review_sha256":hash(&rb),"primary":id,"mode":mode,"applied":false,"native_review":receipt}))
 }
pub mod guided;

// E12.2: recompute identity and camera evidence on the current decoded clip.
// Explicit stable ID, full measured coverage, preview only. No fabricated gap alpha.
pub fn request_e12(j:&Path,item:&str,stable:u64,tracking:&Path,masks:&Path,out:&Path,r:&Runner)->Result<Value>{
    fn bounded(p:&Path)->Result<Vec<u8>>{let mut b=Vec::new();File::open(p)?.take(16*1024*1024+1).read_to_end(&mut b)?;if b.len()>16*1024*1024{return Err(err("E12 evidence budget"))}Ok(b)}
    if stable==0{return Err(err("E12 stable identity"))}
    let(m,rgb)=collect(j,item,r)?;
    let tb=bounded(tracking)?;let mb=bounded(masks)?;
    let q:douno_linear_render::spatial_e12::Request=serde_json::from_slice(&tb)?;
    if q.tracking.source_sha256!=m.source_sha256||q.width!=m.width||q.height!=m.height||q.raster_sha256!=m.raster_sha256{return Err(err("E12 stale tracking input"))}
    let s=douno_linear_render::spatial_e12::run(q,&rgb[..])?;
    let v:Value=serde_json::from_slice(&mb)?;
    if v["applied"]!=false||v["source_sha256"]!=m.source_sha256||v["width"]!=m.width||v["height"]!=m.height||v["raster_sha256"]!=json!(m.raster_sha256)||douno_linear_render::tracking_adaptive_masks::association_profile(v["association"].as_str().unwrap_or("")).is_none(){return Err(err("E12 stale mask report"))}
    let f=v["frames"].as_array().ok_or("E12 frames")?;let measured=v["measured"].as_array().ok_or("E12 measurements")?;
    if f.len()!=s.frames.len()||measured.len()!=f.len(){return Err(err("E12 complete frames required"))}
    let mut result=Vec::new();
    for(i,row)in s.frames.iter().enumerate(){
        if row.frame!=i as u64||f[i]["frame"]!=i||measured[i]["frame"]!=i{return Err(err("E12 frame order"))}
        let x=row.items.iter().find(|x|x.stable_id==stable).ok_or("E12 selected identity absent")?;
        let idx=x.detection_index.ok_or("E12 unresolved gap; review or split clip")?;
        let b=x.observed.ok_or("E12 missing measured box")?;
        let obs=measured[i]["observations"].as_array().ok_or("E12 observations")?;
        let mut matches=obs.iter().filter(|o|o["detection_index"]==idx);
        let mo=matches.next().ok_or("E12 mask measurement absent")?;
        if matches.next().is_some()||mo["bbox"]!=json!(b){return Err(err("E12 ambiguous or changed measurement"))}
        let id=mo["id"].as_u64().filter(|&v|v>0).ok_or("E12 mask id")?;
        let items=f[i]["items"].as_array().ok_or("E12 mask items")?;
        let mut matches=items.iter().filter(|o|o["id"]==id);
        let z=matches.next().ok_or("E12 missing visible mask")?;
        if matches.next().is_some()||z["measured_index"]!=idx||!matches!(z["state"].as_str(),Some("semantic_anchor"|"measured_supported_mask_estimate"|"partial_visible_estimate"))||!z["uncertainty"].as_f64().is_some_and(|u|(0.0..=0.38).contains(&u))||(i==0&&z["state"]!="semantic_anchor"){return Err(err("E12 insufficient mask evidence"))}
        let runs:Vec<[usize;2]>=serde_json::from_value(z["mask_runs"].clone())?;
        let others=items.iter().filter(|o|o["id"]!=id&&!o["mask_runs"].is_null()).map(|o|serde_json::from_value::<Vec<[usize;2]>>(o["mask_runs"].clone())).collect::<std::result::Result<Vec<_>,_>>()?;
        result.push(douno_linear_render::spatial_e12::validate_mask(x,m.width,m.height,&runs,&others)?);
    }
    let mask=TemporalMask{frames:result};if !mask.valid(){return Err(err("E12 temporal mask budget"))}
    let current=commands::view(j)?;if current.status.revision!=m.revision||current.status.document_sha256!=m.document_sha256{return Err(err("E12 journal changed"))}
    let evidence=key(&(m.revision,&m.document_sha256,stable,format!("{:x}",Sha256::digest(&tb)),format!("{:x}",Sha256::digest(&mb)),&s))?;
    let op=commands::Edit::SetTemporalMask{id:item.into(),source_sha256:m.source_sha256,source_start:m.source_start,track_id:stable,association:v["association"].as_str().unwrap().into(),evidence_sha256:evidence,mask};
    let req=commands::Request{expected_revision:m.revision,request_id:format!("e12:{}",key(&(m.revision,&op))?),change:commands::Action::Edit{ops:vec![op]}};
    let receipt=commands::preview(j,&req)?;save_new(out,&req)?;
    Ok(json!({"preview":receipt,"stable_id":stable,"frames":f.len(),"applied":false,"scope":"E12 measured mask review; no automatic commit"}))
}
pub mod roto;
