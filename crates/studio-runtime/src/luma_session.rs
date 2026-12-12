//! Local native journal session. The caller chooses exactly one journal and
//! provides a fresh 256-bit token. No arbitrary paths, shell, CORS or remote bind.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::BTreeMap,io::BufRead,net::{TcpListener,TcpStream}};
use douno_core::project_v2::{Role,Source};
const HTML:&str=include_str!("../../../frontend/luma/studio/native-session/index.html");
const JS:&str=include_str!("../../../frontend/luma/studio/native-session/app.js");
const CSS:&str=include_str!("../../../frontend/luma/studio/native-session/style.css");
const STUDIO_CSS:&str=include_str!("../../../frontend/luma/studio/src/studio.css");
const HEAD_LIMIT:usize=8192;
const BODY_LIMIT:usize=65536;
const SPATIAL_BODY_LIMIT:usize=2*1024*1024+65536;
const CHUNK_LIMIT:usize=1024*1024;
#[derive(Deserialize)]
#[serde(tag="method",rename_all="snake_case",deny_unknown_fields)]
enum Rpc{View{},SceneTrack{revision:u64,document_sha256:String,start:u64,end:u64,seed:[f32;2]},SceneInteractive{revision:u64,document_sha256:String,frame:u64,side:u32,program:douno_linear_render::scene_program::SceneProgram,gpu:bool},SceneInteractiveClear{},SceneConstraints{revision:u64,document_sha256:String,program:douno_linear_render::scene_program::SceneProgram,goal:douno_linear_render::color_constraints::Goal,train:Vec<u64>,holdout:Vec<u64>,hdr:bool,#[serde(default)]fixed_camera:bool},SceneSurfaceSamples{grid:douno_linear_render::scene_program::GridSpec,count:usize},SceneAudit{program:douno_linear_render::scene_program::SceneProgram,frame:u64,lo:f32,hi:f32,count:usize},SceneEffectiveSamples{control:douno_linear_render::scene_program::CurveControl,frame:u64,u:f32,v:f32,lo:f64,hi:f64,count:usize},SceneInspect{revision:u64,document_sha256:String,frame:u64,u:f64,v:f64},SceneCurveSamples{curve:douno_linear_render::scene_program::CurveSpec,lo:f64,hi:f64,count:usize},HdrPrepare{revision:u64,document_sha256:String,start:u64,count:u32,mix:Option<sequence_audio::Mix>},HdrPresent{revision:u64,document_sha256:String,frame:u64},HdrClose{},HdrStats{},HdrAsyncStart{revision:u64,document_sha256:String,generation:String,start:u64},HdrAsyncSubmit{generation:String,start:u64,count:u32,release_before:u64,mix:sequence_audio::Mix},HdrAsyncStatus{generation:String},HdrAsyncTake{generation:String,start:u64},HdrAsyncShow{generation:String,frame:u64,ttl_ms:u32},HdrAsyncTakeShow{generation:String,frame:u64},HdrAsyncStop{generation:String},ColorPreview{request:commands::Request,frame:u64,#[serde(default)]visual:bool},ColorRead{revision:u64,document_sha256:String,id:String},ColorCalibrate{},SpatialPropagate{revision:u64,document_sha256:String,id:String,local:u64,count:u32,seed_sha256:String,mask:douno_linear_render::raster_mask::RasterMask,invert:bool},ColorAuditDelivery{revision:u64,document_sha256:String,request_id:String,sha256:String},ColorIntelligence{revision:u64,document_sha256:String,id:String,reference:Option<String>,base:douno_linear_render::color_program::Program,recipe:Option<douno_linear_render::creative_color::Recipe>,window:Option<(u64,u32)>,strength:u32},RegionalMatch{revision:u64,document_sha256:String,id:String,local:u64,roi:douno_linear_render::color_calibration::Region,reference:String,reference_local:u64,reference_roi:Option<douno_linear_render::color_calibration::Region>,target_srgb:Option<[u8;3]>,program:douno_linear_render::color_program::Program},SemanticSelect{revision:u64,document_sha256:String,id:String,local:u64,class:String,point:[u32;2],hold:bool,invert:bool},HdrColorPreview{request:commands::Request,frame:u64},CalibrationFit{revision:u64,document_sha256:String,id:String,reference:String,local:u64,reference_local:u64,pairs:Vec<sequence::CalibrationPair>},BrandMeasure{revision:u64,document_sha256:String,id:String,local:u64,roi:douno_linear_render::color_calibration::Region,target_srgb:[u8;3],program:douno_linear_render::color_program::Program},SpatialSource{revision:u64,document_sha256:String,id:String,local:u64},SpatialSelect{revision:u64,document_sha256:String,id:String,local:u64,count:u32,seed_sha256:String,trimap:Vec<u8>,hold:bool,invert:bool},SpatialImportTrack{revision:u64,document_sha256:String,id:String,track:u64,report:Value,alpha:bool,invert:bool},SpatialImport{revision:u64,document_sha256:String,id:String,local:u64,report:Value,hold:bool,invert:bool},CreativePropose{revision:u64,document_sha256:String,id:String,base:douno_linear_render::color_program::Program,recipe:douno_linear_render::creative_color::Recipe},ColorCompareSources{revision:u64,document_sha256:String,left:String,right:String,#[serde(default)]frame:Option<u64>},ColorAdvise{revision:u64,document_sha256:String,id:String,reference:Option<String>,strength:u32,protect_hue:Option<u32>},ImportBegin{revision:u64,document_sha256:String,request_id:String,name:String,kind:media_ingestion::Kind,size:u64,image_frames:u64},ImportFinish{request_id:String},ImportAbort{request_id:String},Deliver{revision:u64,document_sha256:String,request_id:String,mix:sequence_audio::Mix},Preview{request:commands::Request},PreviewImpact{request:commands::Request},Commit{request:commands::Request},Proof{revision:u64,document_sha256:String,frame:u64},PreviewBatch{revision:u64,document_sha256:String,start:u64,count:u32},AvBatch{revision:u64,document_sha256:String,start:u64,count:u32,mix:sequence_audio::Mix},AvStats{},CompositionInspect{revision:u64,document_sha256:String,frame:u64},SemanticCues{revision:u64,document_sha256:String},AgentDiscover{},AgentExecute{packet:Value},AgentNegotiate{digest:String,ids:Vec<u16>},AudioAnalyze{revision:u64,document_sha256:String,start:u64,count:u32,mix:sequence_audio::Mix,voice:bool,track:Option<String>},Close{}}
pub(super) struct Http{pub(super) method:String,pub(super) path:String,pub(super) headers:BTreeMap<String,String>,pub(super) body:Vec<u8>}
fn read_http(r:&mut impl BufRead)->Result<Http>{read_http_bounded(r,None)}
pub(super) fn read_http_bounded(r:&mut impl BufRead,body_cap:Option<usize>)->Result<Http>{
 let mut head=vec![];
 while head.len()<HEAD_LIMIT{
  let mut b=[0];r.read_exact(&mut b)?;head.push(b[0]);
  if head.ends_with(b"\r\n\r\n"){break}
 }
 if !head.ends_with(b"\r\n\r\n"){return Err(err("Header limit"))}
 let raw=std::str::from_utf8(&head)?;let mut lines=raw[..raw.len()-4].split("\r\n");
 let mut first=lines.next().ok_or("Missing request")?.split(' ');
 let method=first.next().ok_or("Missing method")?.to_string();let path=first.next().ok_or("Missing path")?.to_string();
 if first.next()!=Some("HTTP/1.1")||first.next().is_some()||!matches!(method.as_str(),"GET"|"POST"){return Err(err("Unsupported request"))}
 let mut headers=BTreeMap::new();
 for line in lines{
  let (k,v)=line.split_once(':').ok_or("Invalid header")?;
  if k.is_empty()||!k.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')||v.bytes().any(|b|b<32&&b!=9||b==127)||headers.insert(k.to_ascii_lowercase(),v.trim().to_owned()).is_some(){return Err(err("Invalid or duplicate header"))}
 }
 if headers.contains_key("transfer-encoding")||headers.contains_key("expect"){return Err(err("Unsupported request framing"))}
 let len=match headers.get("content-length"){Some(v) if !v.is_empty()&&v.bytes().all(|b|b.is_ascii_digit())=>v.parse::<usize>()?,Some(_)=>return Err(err("Invalid content length")),None=>0};
 let limit=body_cap.unwrap_or_else(||if method=="POST"&&path=="/import-chunk"{CHUNK_LIMIT}else if method=="POST"&&path=="/spatial-rpc"{SPATIAL_BODY_LIMIT}else{BODY_LIMIT});
 if len>limit||(method=="GET"&&len!=0)||(method=="POST"&&!headers.contains_key("content-length")){return Err(err("Body limit/framing"))}
 let mut body=vec![0;len];r.read_exact(&mut body)?;Ok(Http{method,path,headers,body})
}
pub(super) fn token_ok(expected:&str,provided:Option<&String>)->bool{
 let Some(p)=provided else{return false};if p.len()!=expected.len(){return false}
 p.bytes().zip(expected.bytes()).fold(0u8,|x,(a,b)|x|(a^b))==0
}
pub(super) fn reply(s:&mut impl Write,status:&str,mime:&str,body:&[u8])->Result<()>{
 write!(s,"HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'\r\n\r\n",body.len())?;
 s.write_all(body)?;s.flush()?;Ok(())
}
fn public_view(j:&Path)->Result<Value>{
 let v=commands::view(j)?;let seq=&v.document.sequence;
 let tracks:Vec<_>=seq.tracks.iter().map(|t|{
  let items:Vec<_>=t.items.iter().map(|i|{
    let name=match &i.source{Source::Media(id)|Source::Loop(id)=>seq.assets.get(id).and_then(|a|Path::new(&a.path).file_name()).map(|s|s.to_string_lossy().into_owned()).unwrap_or_default(),Source::Composition(id)=>seq.compositions.get(id).map(|c|c.text.clone()).unwrap_or_default()};
    let source_id=match &i.source{Source::Media(id)|Source::Loop(id)|Source::Composition(id)=>id};
    json!({"id":i.id,"source_id":source_id,"name":name,"start":i.timeline.start.ticks,"end":i.timeline.end_exclusive.ticks,"source_start":i.source_range.start.ticks,"locked":i.locked,"linked_group":i.linked_group})
  }).collect();json!({"id":t.id,"role":t.role,"items":items})
 }).collect();
 let imports=media_ingestion::list(&v.document)?;
 let library:Vec<_>=seq.assets.iter().map(|(id,a)|{let m=imports.get(id);let name=Path::new(m.map_or(a.path.as_str(),|m|m.source_path.as_str())).file_name().map(|s|s.to_string_lossy().into_owned()).unwrap_or_default();json!({"id":id,"name":name,"kind":m.map(|m|&m.kind),"available_samples":a.available_samples,"audio":a.audio})}).collect();
 Ok(json!({"status":v.status,"frames":seq.frames,"profile":seq.profile,"tracks":tracks,"library":library,"camera_groups":timeline_color::cameras(&v.document)?,"film_finish":timeline_color::film(&v.document)?,"color_adjustments":timeline_color::read(&v.document)?,"editable_video":seq.tracks.iter().any(|t|t.role==Role::Video)}))
}
fn proof(j:&Path,rev:u64,digest:&str,frame:u64)->Result<Vec<u8>>{
 let before=commands::status(j)?;
 if before.revision!=rev||before.document_sha256!=digest{return Err(err("Stale proof request; reload"))}
 let tmp=Temp::new(&env::temp_dir())?;let path=tmp.0.join("proof.ppm");
 let rep=sequence::proof(j,frame,480,&path,&Runner::default())?;
 let after=commands::status(j)?;
 if after.revision!=rev||after.document_sha256!=digest||rep["revision"].as_u64()!=Some(rev)||rep["document_sha256"].as_str()!=Some(digest){return Err(err("Journal changed during proof"))}
 if fs::metadata(&path)?.len()>2*MIB{return Err(err("Proof exceeds byte limit"))}
 Ok(fs::read(path)?)
}
fn composition_inspect(j:&Path,rev:u64,digest:&str,frame:u64)->Result<Value>{
 let before=commands::status(j)?;if before.revision!=rev||before.document_sha256!=digest{return Err(err("Stale composition request"))}
 let tmp=Temp::new(&env::temp_dir())?;let path=tmp.0.join("composition.ppm");
 let receipt=sequence::proof(j,frame,192,&path,&Runner::default())?;
 if receipt["revision"].as_u64()!=Some(rev)||receipt["document_sha256"].as_str()!=Some(digest){return Err(err("Composition proof revision mismatch"))}
 if fs::metadata(&path)?.len()>196800{return Err(err("Composition proof byte limit"))}
 let raw=fs::read(path)?;let (w,h,bytes)=spatial_evidence::proof_pixels(&raw).ok_or("Unexpected composition proof geometry")?;
 let detail=spatial_evidence::detailed(bytes,w,h).ok_or("Invalid composition proof")?;
 let after=commands::status(j)?;if after.revision!=rev||after.document_sha256!=digest{return Err(err("Journal changed during composition analysis"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"frame":frame,"grid":[w,h],"analysis":detail.base,"geometry":{"lines":detail.lines,"convergence":detail.convergence},"scales":detail.scales,"hierarchy":detail.hierarchy,"atlas":detail.atlas,"scope":"native composed reference; no proxy; contrast not semantic identity"}))
}
fn reject_local_import(request:&commands::Request)->Result<()>{if matches!(&request.change,commands::Action::Edit{ops} if ops.iter().any(|o|matches!(o,commands::Edit::RegisterMedia{..}))){return Err(err("Register media using explicit local media-ingest CLI"))}Ok(())}
fn dispatch(j:&Path,req:Rpc,batch:&mut super::luma_preview::Batch,audio:&mut super::luma_av::Audio,agent:&mut super::local_agent::SessionCache,files:&mut studio_io::Session,hdr:&mut super::native_hdr_monitor::Monitor,transport:&mut super::hdr_async::Transport,interactive:&mut douno_linear_render::interactive_color::Cache)->Result<(Vec<u8>,&'static str,bool)>{
 // Do not let unrelated heavy synchronous RPCs block active HDR control.
 if transport.active()&&!matches!(&req,Rpc::HdrAsyncStart{..}|Rpc::HdrAsyncSubmit{..}|Rpc::HdrAsyncStatus{..}|Rpc::HdrAsyncTake{..}|Rpc::HdrAsyncShow{..}|Rpc::HdrAsyncTakeShow{..}|Rpc::HdrAsyncStop{..}|Rpc::HdrClose{}|Rpc::Close{}){return Err(err("Stop HDR generation before another Studio operation"))}
 let value=match req{
 Rpc::SceneTrack{revision,document_sha256,start,end,seed}=>sequence::scene_track(j,revision,&document_sha256,start,end,seed,&Runner::default())?,
 Rpc::SceneInteractive{revision,document_sha256,frame,side,program,gpu}=>{let bytes=sequence::scene_interactive(j,revision,&document_sha256,frame,side,program,gpu,interactive,&Runner::default())?;if bytes.len()>4*MIB as usize{return Err(err("Interactive response budget"))}return Ok((bytes,"application/octet-stream",false))},
 Rpc::SceneInteractiveClear{}=>{interactive.clear();json!({"cleared":true})},
 Rpc::SceneSurfaceSamples{grid,count}=>json!({"samples":douno_linear_render::scene_program::surface_samples(&grid,count)?}),
 Rpc::SceneConstraints{revision,document_sha256,program,goal,train,holdout,hdr,fixed_camera}=>sequence::scene_constraints(j,revision,&document_sha256,program,goal,train,holdout,hdr,fixed_camera,&Runner::default())?,
 Rpc::SceneAudit{program,frame,lo,hi,count}=>{let mut value=program.audit_neutral_709(frame,lo,hi,count)?;value["analytic_sufficient_certificate"]=json!(program.monotone_certificate(frame)?);value},
 Rpc::SceneInspect{revision,document_sha256,frame,u,v}=>sequence::scene_inspect(j,revision,&document_sha256,frame,u,v,&Runner::default())?,
 Rpc::SceneEffectiveSamples{control,frame,u,v,lo,hi,count}=>json!({"samples":control.effective_samples(frame,u,v,lo,hi,count)?}),
 Rpc::SceneCurveSamples{curve,lo,hi,count}=>json!({"samples":curve.prepare()?.samples(lo,hi,count)?}),
 Rpc::View{}=>{let mut v=public_view(j)?;let(doc,_,_)=commands::render_snapshot(j)?;v["scene_program"]=json!(super::timeline_color::scene(&doc)?);v["preview_provider"]=json!(batch.provider());v["av_scheduler"]=audio.policy();let w=v["profile"]["width"].as_u64().unwrap_or(0)as usize;let h=v["profile"]["height"].as_u64().unwrap_or(0)as usize;v["native_hdr"]=json!({"installed":super::native_hdr_monitor::available()&&batch.provider()=="original","primary_hdr_candidate":batch.provider()=="original"&&super::native_hdr_monitor::primary_hdr_candidate(),"batch_limit":super::native_hdr_monitor::Monitor::batch_limit(w,h),"async_transport":true,"chromium_scene_configured":env::var_os("EDIT_HDR_CHROMIUM_SCENE").is_some()||env::var_os("EDIT_HDR_CHROMIUM_EXE").is_some(),"surface_requested":if super::resident_hdr::requested(){"d3d11_resident_texture"}else{"cpu_pq10_pipe"},"requested_route":super::resident_hdr::route_name(),"scope":"PQ10 native window; actual HDR admission at open"});v["studio_io"]=json!({"max_upload_bytes":studio_io::MAX_FILE,"chunk_bytes":CHUNK_LIMIT,"managed_import":batch.provider()=="original","delivery":true});v},
 Rpc::HdrAsyncStart{revision,document_sha256,generation,start}=>{if batch.provider()!="original"{return Err(err("HDR requires original sources"))}hdr.clear();transport.start(j,revision,document_sha256,generation,start)?},
 Rpc::HdrAsyncSubmit{generation,start,count,release_before,mix}=>transport.submit(&generation,start,count,release_before,mix)?,
 Rpc::HdrAsyncStatus{generation}=>transport.status(&generation)?,
 Rpc::HdrAsyncTake{generation,start}=>return Ok((transport.take(&generation,start)?,"application/octet-stream",false)),
 Rpc::HdrAsyncShow{generation,frame,ttl_ms}=>transport.show(&generation,frame,ttl_ms)?,
 Rpc::HdrAsyncTakeShow{generation,frame}=>transport.take_show(&generation,frame)?,
 Rpc::HdrAsyncStop{generation}=>transport.stop(&generation)?,
 Rpc::HdrPrepare{revision,document_sha256,start,count,mix}=>{
  if transport.active(){return Err(err("HDR generation active or draining"))}
  if batch.provider()!="original"{return Err(err("HDR requires original sources"))}
  let(_,doc)=luma_preview::verified_state(j,revision,&document_sha256)?;
  let scene=chromium_layers::Configured::from_env(&doc,revision,&document_sha256)?;
  if scene.is_some()&&!resident_hdr::requested(){return Err(err("Interactive Chromium requires EDIT_HDR_SURFACE=resident"))}hdr.set_scene(scene);
  if let Some(mix)=mix{
   let(total,doc)=luma_preview::verified_state(j,revision,&document_sha256)?;
   let clock=timebase::Clock::new(doc.sequence.profile.fps)?;let(w,h)=(doc.sequence.profile.width as usize,doc.sequence.profile.height as usize);
   let (video,pcm)=std::thread::scope(|scope|{
    let lane=scope.spawn(||audio.hdr_pcm_verified(j,revision,&document_sha256,start,count,mix,total,clock));
    let video=hdr.prepare_verified(j,revision,&document_sha256,start,count,total,w,h);
    let pcm=lane.join().map_err(|_|err("HDR audio lane panicked")).and_then(|r|r);
    (video,pcm)
   });
   if let Err(e)=video{hdr.clear();return Err(e)}let pcm=match pcm{Ok(v)=>v,Err(e)=>{hdr.clear();return Err(e)}};
   match luma_preview::verified(j,revision,&document_sha256){Ok(n) if n==total=>{},_=>{hdr.clear();audio.clear();return Err(err("HDR A/V publication identity changed"))}}
   return Ok((pcm,"application/octet-stream",false))
  }
  hdr.prepare(j,revision,&document_sha256,start,count)?
 },
 Rpc::HdrPresent{revision,document_sha256,frame}=>{if transport.active(){return Err(err("HDR generation active or draining"))}hdr.present(j,revision,&document_sha256,frame)?},
 Rpc::HdrClose{}=>{transport.cancel();hdr.clear();json!({"closed":true})},
 Rpc::HdrStats{}=>hdr.stats(),
 Rpc::ImportBegin{revision,document_sha256,request_id,name,kind,size,image_frames}=>{
  if batch.provider()!="original"{return Err(err("Import requires original session; rebuild proxies afterward"))}
  files.begin(j,revision,&document_sha256,request_id,name,kind,size,image_frames)?
 },
 Rpc::ImportFinish{request_id}=>{transport.cancel();let v=files.finish(j,&request_id)?;batch.clear();audio.clear();hdr.clear();v},
 Rpc::ImportAbort{request_id}=>files.abort(&request_id)?,
 Rpc::Deliver{revision,document_sha256,request_id,mix}=>studio_io::deliver(j,revision,&document_sha256,&request_id,mix)?,
 Rpc::Preview{request}=>{reject_local_import(&request)?;serde_json::to_value(commands::preview(j,&request)?)?},
 Rpc::PreviewImpact{request}=>{reject_local_import(&request)?;serde_json::to_value(commands::preview_impact(j,&request)?)?},
 Rpc::Commit{request}=>{reject_local_import(&request)?;transport.cancel();let receipt=commands::commit(j,request)?;audio.clear();hdr.clear();serde_json::to_value(receipt)?},
 Rpc::Proof{revision,document_sha256,frame}=>return Ok((proof(j,revision,&document_sha256,frame)?,"application/octet-stream",false)),
 Rpc::PreviewBatch{revision,document_sha256,start,count}=>return Ok((batch.render(j,revision,&document_sha256,start,count)?,"application/octet-stream",false)),
 Rpc::AvBatch{revision,document_sha256,start,count,mix}=>return Ok((audio.render(j,batch,revision,&document_sha256,start,count,mix)?,"application/octet-stream",false)),
 Rpc::AvStats{}=>{let mut v=audio.stats();v["video_decode"]=batch.decoder_stats();v},
 Rpc::ColorPreview{request,frame,visual}=>if visual{sequence::color_preview_visual(j,&request,frame,&Runner::default())?}else{sequence::color_preview(j,&request,frame,&Runner::default())?},
 Rpc::CreativePropose{revision,document_sha256,id,base,recipe}=>sequence::creative_propose(j,revision,&document_sha256,&id,&base,&recipe,&Runner::default())?,
 Rpc::ColorCompareSources{revision,document_sha256,left,right,frame}=>sequence::color_compare_sources(j,revision,&document_sha256,&left,&right,frame,&Runner::default())?,
 Rpc::SpatialSource{revision,document_sha256,id,local}=>sequence::spatial_source(j,revision,&document_sha256,&id,local,&Runner::default())?,
 Rpc::SpatialSelect{revision,document_sha256,id,local,count,seed_sha256,trimap,hold,invert}=>sequence::spatial_select(j,revision,&document_sha256,&id,local,count,&seed_sha256,trimap,hold,invert,&Runner::default())?,
 Rpc::SpatialImportTrack{revision,document_sha256,id,track,report,alpha,invert}=>sequence::spatial_import_track(j,revision,&document_sha256,&id,track,report,alpha,invert,&Runner::default())?,
 Rpc::SpatialImport{revision,document_sha256,id,local,report,hold,invert}=>sequence::spatial_import(j,revision,&document_sha256,&id,local,report,hold,invert,&Runner::default())?,
 Rpc::CalibrationFit{revision,document_sha256,id,reference,local,reference_local,pairs}=>sequence::calibration_fit(j,revision,&document_sha256,&id,&reference,local,reference_local,&pairs,&Runner::default())?,
 Rpc::BrandMeasure{revision,document_sha256,id,local,roi,target_srgb,program}=>sequence::brand_measure(j,revision,&document_sha256,&id,local,&roi,target_srgb,&program,&Runner::default())?,
 Rpc::HdrColorPreview{request,frame}=>sequence::hdr_color_preview(j,&request,frame,&Runner::default())?,
 Rpc::SemanticSelect{revision,document_sha256,id,local,class,point,hold,invert}=>sequence::semantic_select(j,revision,&document_sha256,&id,local,&class,point,hold,invert,&Runner::default())?,
 Rpc::RegionalMatch{revision,document_sha256,id,local,roi,reference,reference_local,reference_roi,target_srgb,program}=>sequence::regional_match(j,revision,&document_sha256,&id,local,&roi,&reference,reference_local,reference_roi.as_ref(),target_srgb,&program,&Runner::default())?,
 Rpc::ColorIntelligence{revision,document_sha256,id,reference,base,recipe,window,strength}=>sequence::color_intelligence(j,revision,&document_sha256,&id,reference.as_deref(),&base,recipe.as_ref(),window,strength,&Runner::default())?,
 Rpc::ColorAuditDelivery{revision,document_sha256,request_id,sha256}=>studio_io::audit_delivery(j,revision,&document_sha256,&request_id,&sha256)?,
 Rpc::SpatialPropagate{revision,document_sha256,id,local,count,seed_sha256,mask,invert}=>sequence::spatial_propagate(j,revision,&document_sha256,&id,local,count,&seed_sha256,&mask,invert,&Runner::default())?,
 Rpc::ColorCalibrate{}=>timeline_scopes::calibrate()?,
 Rpc::ColorAdvise{revision,document_sha256,id,reference,strength,protect_hue}=>sequence::color_advise(j,revision,&document_sha256,&id,reference.as_deref(),strength,protect_hue,&Runner::default())?,
 Rpc::ColorRead{revision,document_sha256,id}=>{
  let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=revision||status.document_sha256!=document_sha256{return Err(err("Stale color read"))}
  let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Unknown video clip")?;
  if item.locked{return Err(err("Locked grade clip"))}
  let source=match &item.source{Source::Media(sha)=>sha,_=>return Err(err("Not a media clip"))};
  let mut program=None;
  for fx_id in &item.effects{let fx=doc.effects.get(fx_id).ok_or("Missing grade effect")?;if fx.domain=="color_program_v1"{
   if program.is_some()||fx.owner!=id||fx.digest!=key(&fx.parameters)?{return Err(err("Grade effect integrity"))}
   let op:commands::Edit=serde_json::from_value(fx.parameters.clone())?;
   match op{commands::Edit::SetColorProgram{id:owner,source_sha256,program:p} if owner==id&&source_sha256==*source=>program=Some(p),_=>return Err(err("Grade effect binding"))}
  }}
  json!({"revision":revision,"document_sha256":document_sha256,"id":id,"source_sha256":source,"program":program})
 },
 Rpc::CompositionInspect{revision,document_sha256,frame}=>composition_inspect(j,revision,&document_sha256,frame)?,
 Rpc::SemanticCues{revision,document_sha256}=>super::aesthetic::journal_cues(j,revision,&document_sha256,&Runner::default())?,
 Rpc::AgentDiscover{}=>super::local_agent::discover(json!({}))?,
 Rpc::AgentExecute{packet}=>super::local_agent::compact_session(packet,agent)?,
 Rpc::AgentNegotiate{digest,ids}=>super::local_agent::negotiation(json!({"digest":digest,"ids":ids}))?,
 Rpc::AudioAnalyze{revision,document_sha256,start,count,mix,voice,track}=>serde_json::to_value(audio.analyze(j,revision,&document_sha256,start,count,mix,voice,track)?)?,
 Rpc::Close{}=>{transport.cancel();return Ok((b"{\"closed\":true}".to_vec(),"application/json",true))}
 };
 let bytes=serde_json::to_vec(&value)?;if bytes.len()>4*MIB as usize{return Err(err("Response limit"))}
 Ok((bytes,"application/json",false))
}
fn handle(s:&mut TcpStream,j:&Path,host:&str,token:&str,batch:&mut super::luma_preview::Batch,audio:&mut super::luma_av::Audio,agent:&mut super::local_agent::SessionCache,files:&mut studio_io::Session,hdr:&mut super::native_hdr_monitor::Monitor,transport:&mut super::hdr_async::Transport,interactive:&mut douno_linear_render::interactive_color::Cache)->Result<bool>{
 s.set_read_timeout(Some(Duration::from_secs(5)))?;s.set_write_timeout(Some(Duration::from_secs(5)))?;
 let h=match read_http(&mut BufReader::new(&mut *s)){Ok(h)=>h,Err(_)=>{reply(s,"400 Bad Request","text/plain",b"Invalid request")?;return Ok(false)}};
 if h.headers.get("host").map(String::as_str)!=Some(host){reply(s,"403 Forbidden","text/plain",b"Host rejected")?;return Ok(false)}
 if h.method=="GET"{
  let (mime,body)=match h.path.as_str(){"/"=>("text/html; charset=utf-8",HTML),"/app.js"=>("text/javascript; charset=utf-8",JS),"/style.css"=>("text/css; charset=utf-8",CSS),"/studio.css"=>("text/css; charset=utf-8",STUDIO_CSS),_=>{reply(s,"404 Not Found","text/plain",b"Not found")?;return Ok(false)}};
  reply(s,"200 OK",mime,body.as_bytes())?;return Ok(false)
 }
 let origin=format!("http://{host}");
 if h.headers.get("origin").map(String::as_str)!=Some(origin.as_str())||!token_ok(token,h.headers.get("x-luma-token")){
   reply(s,"403 Forbidden","text/plain",b"Session credentials rejected")?;return Ok(false)
 }
 if h.path=="/import-chunk"{
  if h.headers.get("content-type").map(String::as_str)!=Some("application/octet-stream"){reply(s,"403 Forbidden","text/plain",b"Import content type rejected")?;return Ok(false)}
  let result=(||->Result<Value>{let id=h.headers.get("x-edit-upload").ok_or("Missing upload ID")?;let offset=h.headers.get("x-edit-offset").ok_or("Missing offset")?.parse::<u64>()?;files.chunk(id,offset,&h.body)})();
  match result{Ok(v)=>reply(s,"200 OK","application/json",&serde_json::to_vec(&v)?)?,Err(e)=>reply(s,"409 Conflict","application/json",&serde_json::to_vec(&json!({"error":e.to_string()}))?)?}return Ok(false)
 }
 if !matches!(h.path.as_str(),"/rpc"|"/spatial-rpc")||h.headers.get("content-type").map(String::as_str)!=Some("application/json"){reply(s,"403 Forbidden","text/plain",b"RPC framing rejected")?;return Ok(false)}
 match serde_json::from_slice::<Rpc>(&h.body).map_err(|e|->Box<dyn std::error::Error+Send+Sync>{Box::new(e)}).and_then(|req|{if h.path=="/spatial-rpc"&&!matches!(&req,Rpc::SpatialSelect{..}|Rpc::SpatialImport{..}|Rpc::SpatialImportTrack{..}){return Err(err("Spatial RPC route restricted"))}dispatch(j,req,batch,audio,agent,files,hdr,transport,interactive)}){
 Ok((body,mime,close))=>{reply(s,"200 OK",mime,&body)?;Ok(close)},
 Err(e)=>{let mut msg=e.to_string();if msg.len()>8192{msg=msg.chars().take(2000).collect()}reply(s,"409 Conflict","application/json",&serde_json::to_vec(&json!({"error":msg}))?)?;Ok(false)}
 }
}
pub fn serve(listener:TcpListener,journal:&Path,token:&str)->Result<()>{serve_inner(listener,journal,token,None)}
 pub fn serve_proxies(listener:TcpListener,journal:&Path,token:&str,root:&Path)->Result<()>{let set=Arc::new(luma_proxy::Set::open(journal,root,&Runner::default())?);serve_inner(listener,journal,token,Some(set))}
 fn serve_inner(listener:TcpListener,journal:&Path,token:&str,proxies:Option<Arc<luma_proxy::Set>>)->Result<()>{
 if token.len()!=64||!token.bytes().all(|b|b.is_ascii_hexdigit())||!listener.local_addr()?.ip().is_loopback(){return Err(err("Loopback listener and fresh 256-bit hex token required"))}
 let journal=fs::canonicalize(journal)?;commands::status(&journal)?;
 let host=listener.local_addr()?.to_string();let mut batch=super::luma_preview::Batch::with_proxies(proxies);let mut audio=super::luma_av::Audio::default();let mut agent=super::local_agent::SessionCache::default();let mut files=studio_io::Session::default();let mut hdr=super::native_hdr_monitor::Monitor::default();let mut transport=super::hdr_async::Transport::default();let mut interactive=douno_linear_render::interactive_color::Cache::default();
 for incoming in listener.incoming(){
   let mut s=incoming?;if !s.peer_addr()?.ip().is_loopback(){continue}
   if matches!(handle(&mut s,&journal,&host,token,&mut batch,&mut audio,&mut agent,&mut files,&mut hdr,&mut transport,&mut interactive),Ok(true)){break}
 }
 Ok(())
}
pub fn launch(journal:&Path)->Result<()>{launch_mode(journal,None)}
 pub fn launch_mode(journal:&Path,root:Option<&Path>)->Result<()>{launch_config(journal,root,false)}
 pub fn launch_hardware(journal:&Path,root:&Path)->Result<()>{launch_config(journal,Some(root),true)}
 fn launch_config(journal:&Path,root:Option<&Path>,hardware:bool)->Result<()>{
 let token=env::var("DOUNO_LUMA_TOKEN").map_err(|_|err("Use Start-NativeSession.ps1 to generate a fresh token"))?;
 if token.len()!=64||!token.bytes().all(|b|b.is_ascii_hexdigit()){return Err(err("Invalid session token"))}
 commands::status(journal)?;let proxies=root.map(|p|->Result<Arc<luma_proxy::Set>>{let set=luma_proxy::Set::open(journal,p,&Runner::default())?;Ok(Arc::new(if hardware{set.enable_hardware()?}else{set}))}).transpose()?;let listener=TcpListener::bind(("127.0.0.1",0))?;
 // Correct canonical path; the fragment never reaches the HTTP server.
 println!("Open http://{}/#{} in your browser. Ctrl+C stops the session.",listener.local_addr()?,token);
 io::stdout().flush()?;
 serve_inner(listener,journal,&token,proxies)
}
#[cfg(test)]mod tests{
 use super::*;use std::io::Cursor;
 #[test]fn strict_http_framing(){let h=read_http(&mut Cursor::new(b"POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:123\r\nContent-Length: 2\r\n\r\n{}")).unwrap();assert_eq!(h.body,b"{}");assert!(read_http(&mut Cursor::new(b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n")).is_err());assert!(read_http(&mut Cursor::new(b"POST /rpc HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n")).is_err());assert!(read_http(&mut Cursor::new(b"POST /rpc HTTP/1.1\r\nContent-Length: 65537\r\n\r\n")).is_err());assert!(read_http(&mut Cursor::new(b"POST /rpc HTTP/1.1\r\nContent-Length: +2\r\n\r\n{}")).is_err());}
 #[test]fn token_and_rpc_are_restricted(){assert!(token_ok("abcd",Some(&"abcd".into())));assert!(!token_ok("abcd",Some(&"abce".into())));assert!(serde_json::from_str::<Rpc>(r#"{"method":"view","path":"C:/secret"}"#).is_err());assert!(serde_json::from_str::<Rpc>(r#"{"method":"shell"}"#).is_err());assert!(serde_json::from_str::<Rpc>(r#"{"method":"close","extra":true}"#).is_err());assert!(serde_json::from_str::<Rpc>(r#"{"method":"view"}"#).is_ok());assert!(serde_json::from_str::<Rpc>(r#"{"method":"close"}"#).is_ok());assert!(serde_json::from_str::<Rpc>(r#"{"method":"proof","revision":0,"document_sha256":"x","frame":1,"path":"other"}"#).is_err());}
}

#[cfg(test)]mod spatial_framing_tests{use super::*;use std::io::Cursor;
 #[test]fn spatial_upload_budget_does_not_expand_regular_rpc(){
  let body=vec![b' ';BODY_LIMIT+1];let request=|path:&str|{let mut p=format!("POST {path} HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n",body.len()).into_bytes();p.extend(&body);p};
  assert!(read_http(&mut Cursor::new(request("/rpc"))).is_err());
  assert_eq!(read_http(&mut Cursor::new(request("/spatial-rpc"))).unwrap().body.len(),BODY_LIMIT+1);
 }
}
