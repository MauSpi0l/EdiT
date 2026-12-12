//! Verified offline nodal frame CLI. Sources are explicitly linear premultiplied RGBA FP32LE.
use super::*;
use douno_linear_render::{nodal::{self,Graph},compositor::Pixel};
use std::{collections::BTreeMap,io::BufWriter};
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct Manifest{pub graph:Graph,pub frame:u64,pub pixel_budget_bytes:u64,pub sources:BTreeMap<String,Source>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct Source{pub path:PathBuf,pub sha256:String}
fn read_manifest(p:&Path)->Result<Manifest>{if fs::metadata(p)?.len()>4*1024*1024{return Err(err("nodal manifest too large"))}Ok(serde_json::from_reader(BufReader::new(File::open(p)?))?)}
pub fn plan(p:&Path)->Result<Value>{let m=read_manifest(p)?;Ok(serde_json::to_value(m.graph.plan(m.frame,m.pixel_budget_bytes)?)?)}
pub fn run(p:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists(){return Err(err("new nodal output required"))}let manifest_sha=hash(p)?;let m=read_manifest(p)?;if hash(p)?!=manifest_sha{return Err(err("manifest changed"))}let plan=m.graph.plan(m.frame,m.pixel_budget_bytes)?;
 if m.sources.len()!=plan.source_ids.len()||plan.source_ids.iter().any(|id|!m.sources.contains_key(id)){return Err(err("source bindings must match reachable source IDs"))}
 let root=parent(p).canonicalize()?;let n=m.graph.width*m.graph.height;let mut inputs=BTreeMap::new();let mut leases=vec![];let mut ids=BTreeMap::new();
 for id in &plan.source_ids{r.check()?;let s=&m.sources[id];if s.path.is_absolute()||s.sha256.len()!=64||!s.sha256.bytes().all(|v|v.is_ascii_hexdigit()){return Err(err("relative source path and SHA256 required"))}
 let path=root.join(&s.path).canonicalize()?;if !path.starts_with(&root)||fs::metadata(&path)?.len()!=n as u64*16{return Err(err("source outside manifest directory or extent mismatch"))}
 let sha=s.sha256.to_ascii_lowercase();let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(&path,&sha,&||r.check().is_err())?;let mut f=BufReader::new(File::open(&path)?);let mut pixels=Vec::new();pixels.try_reserve_exact(n).map_err(|_|err("source allocation failed"))?;for i in 0..n{if i%4096==0{r.check()?}let mut b=[0u8;16];f.read_exact(&mut b)?;let v=|j:usize|f32::from_le_bytes(b[4*j..4*j+4].try_into().unwrap());pixels.push(Pixel{rgb:[v(0),v(1),v(2)],a:v(3)});}inputs.insert(id.clone(),pixels);leases.push(lease);ids.insert(id.clone(),sha);}
 let timer=std::time::Instant::now();let (pixels,plan)=nodal::render(&m.graph,m.frame,&inputs,m.pixel_budget_bytes,&||r.check().is_err())?;let render_us=timer.elapsed().as_micros();drop(inputs);
 let t=Temp::new(parent(out))?;let raw=t.0.join("frame.rgba32f");let mut w=BufWriter::new(File::create(&raw)?);
 for(i,p)in pixels.iter().enumerate(){if i%4096==0{r.check()?}for v in p.rgb.into_iter().chain(std::iter::once(p.a)){w.write_all(&v.to_le_bytes())?;}}w.flush()?;w.get_ref().sync_all()?;drop(w);
 for l in leases{l.verify(&||r.check().is_err())?;}if hash(p)?!=manifest_sha{return Err(err("manifest changed during render"))}
 let receipt=json!({"engine":"e16_typed_nodal_cpu_v1","manifest_sha256":manifest_sha,"source_sha256":ids,"output_sha256":hash(&raw)?,"width":m.graph.width,"height":m.graph.height,"frame":m.frame,"domain":m.graph.domain,"encoding":"premultiplied_rgba_f32le","render_us":render_us,"plan":plan,"applied":false,"scope":"one full-frame CPU relative-linear composition; no display transform, GPU, timeline mutation, PTS or audio graph execution"});
 save_new(&t.0.join("receipt.json"),&receipt)?;fs::create_dir(out)?;let publish=(||->Result<()>{for name in ["frame.rgba32f","receipt.json"]{fs::hard_link(t.0.join(name),out.join(name))?;}Ok(())})();if publish.is_err(){let _=fs::remove_dir_all(out);}publish?;Ok(receipt)
}

use douno_linear_render::nodal::incremental::{self,Session,Options,Rect,Template,Instance};
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct Batch{pub options:Options,pub jobs:Vec<Job>,#[serde(default)]pub templates:BTreeMap<String,Template>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct Job{pub graph:Graph,pub frame:u64,pub roi:Rect,pub sources:BTreeMap<String,TemporalSource>,#[serde(default)]pub instances:Vec<Instance>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct TemporalSource{pub offset:i64,pub frames:BTreeMap<u64,Source>}
pub fn batch(p:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists()||fs::metadata(p)?.len()>8*1024*1024{return Err(err("new output and bounded batch required"))}let manifest_sha=hash(p)?;let b:Batch=serde_json::from_reader(BufReader::new(File::open(p)?))?;if b.jobs.is_empty()||b.jobs.len()>32{return Err(err("batch needs 1..32 jobs"))}
 let root=parent(p).canonicalize()?;let temp=Temp::new(parent(out))?;let mut session=Session::new(b.options.clone())?;let mut receipts=vec![];let mut files=vec![];
 for(i,j)in b.jobs.iter().enumerate(){r.check()?;let graph=incremental::expand(&j.graph,&b.templates,&j.instances)?;
  // Admission before allocating decoded source buffers. Region planner performs
  // stronger working/cache bound before evaluation.
  if graph.width==0||graph.height==0||graph.width>8192||graph.height>8192||j.sources.len()>128{return Err(err("invalid source geometry"))}
  let active=incremental::active_sources(&graph,j.frame)?;let n=graph.width*graph.height;if n as u64*16*active.len()as u64>b.options.pixel_budget_bytes{return Err(err("source budget"))}
  let mut inputs=BTreeMap::new();let mut leases=vec![];let mut provenance=BTreeMap::new();
  for id in &active{let src=j.sources.get(id).ok_or("missing active temporal source")?;let at=j.frame.checked_add_signed(src.offset).ok_or("temporal frame out of range")?;let s=src.frames.get(&at).ok_or("missing explicit temporal source frame")?;
   if s.path.is_absolute()||s.sha256.len()!=64||!s.sha256.bytes().all(|v|v.is_ascii_hexdigit()){return Err(err("relative source and SHA required"))}
   let path=root.join(&s.path).canonicalize()?;if !path.starts_with(&root)||fs::metadata(&path)?.len()!=n as u64*16{return Err(err("source path/extent"))}
   let sha=s.sha256.to_ascii_lowercase();let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(&path,&sha,&||r.check().is_err())?;let mut f=BufReader::new(File::open(&path)?);let mut pixels=Vec::new();pixels.try_reserve_exact(n).map_err(|_|err("source allocation"))?;for k in 0..n{if k%4096==0{r.check()?}let mut b=[0u8;16];f.read_exact(&mut b)?;let v=|j:usize|f32::from_le_bytes(b[j*4..j*4+4].try_into().unwrap());pixels.push(Pixel{rgb:[v(0),v(1),v(2)],a:v(3)});}inputs.insert(id.clone(),pixels);leases.push(lease);provenance.insert(id.clone(),json!({"frame":at,"sha256":sha}));
  }
  let (pixels,report)=session.render(&graph,j.frame,j.roi,&inputs,&||r.check().is_err())?;drop(inputs);let file=format!("frame-{i}.rgba32f");let raw=temp.0.join(&file);let mut w=BufWriter::new(File::create(&raw)?);for (k,p)in pixels.iter().enumerate(){if k%4096==0{r.check()?}for v in p.rgb.into_iter().chain(std::iter::once(p.a)){w.write_all(&v.to_le_bytes())?;}}w.flush()?;w.get_ref().sync_all()?;drop(w);for l in leases{l.verify(&||r.check().is_err())?;}
  receipts.push(json!({"job":i,"frame":j.frame,"source_frames":provenance,"file":file,"sha256":hash(&raw)?,"report":report}));files.push(file);
 }
 if hash(p)?!=manifest_sha{return Err(err("batch manifest changed"))}let receipt=json!({"engine":"e16_incremental_region_v2","manifest_sha256":manifest_sha,"options":b.options,"jobs":receipts,"encoding":"premultiplied_rgba_f32le","applied":false,"scope":"session cache only, explicit temporal source indices, no timeline PTS, CPU region operators and optional existing GPU merge"});
 save_new(&temp.0.join("receipt.json"),&receipt)?;fs::create_dir(out)?;let publish=(||->Result<()>{for file in files{fs::hard_link(temp.0.join(&file),out.join(&file))?;}fs::hard_link(temp.0.join("receipt.json"),out.join("receipt.json"))?;Ok(())})();if publish.is_err(){let _=fs::remove_dir_all(out);}publish?;Ok(receipt)
}

pub fn benchmark(out:&Path,r:&Runner,provider:douno_linear_render::tiles::Provider)->Result<Value>{
 use douno_linear_render::nodal::{Node,Op,Domain};use douno_linear_render::compositor::{Mask,Shape};
 if out.exists(){return Err(err("new benchmark receipt required"))}
 fn summary(v:&mut [u128])->Value{v.sort_unstable();let n=v.len();json!({"samples":n,"p50_us":v[(n*50).div_ceil(100)-1],"p95_us":v[(n*95).div_ceil(100)-1],"p99_us":v[(n*99).div_ceil(100)-1],"max_us":v[n-1]})}
 fn parity(a:&[Pixel],b:&[Pixel])->Result<f64>{if a.len()!=b.len(){return Err(err("parity extent"))}let mut max=0f64;for(a,b)in a.iter().zip(b){for(x,y)in a.rgb.into_iter().chain([a.a]).zip(b.rgb.into_iter().chain([b.a])){max=max.max((f64::from(x)-f64::from(y)).abs());}}Ok(max)}
 let mut cases=vec![];let gpu=provider==douno_linear_render::tiles::Provider::Gpu;
 let sizes=if gpu{vec![(320,180)]}else{vec![(1920,1080),(3840,2160)]};
 for(w,h)in sizes{r.check()?;let n=w*h;let source=(0..n).map(|i|{let x=(i%w)as f32/w as f32;let y=(i/w)as f32/h as f32;Pixel::from_straight([x*2.-0.2,y*1.5,0.18],1.)}).collect();let src=BTreeMap::from([("a".into(),source)]);
 let program=serde_json::from_value(json!({"primaries":{"controls":[{"influence":{"kind":"all"},"strength":1.0,"operations":[{"kind":"exposure","ev":0.25}]}]}}))?;
 let mut g=Graph{schema:1,width:w,height:h,domain:Domain::Linear2020,output:"out".into(),nodes:vec![Node{id:"source".into(),op:Op::Source{source:"a".into()}},Node{id:"grade".into(),op:Op::Grade{input:"source".into(),program:Box::new(program)}},Node{id:"shift".into(),op:Op::Translate{input:"grade".into(),offset:[0.013,-0.019],x_keys:vec![],y_keys:vec![]}},Node{id:"bg".into(),op:Op::Solid{rgb:[0.1,0.2,0.3],alpha:1.}},Node{id:"mask".into(),op:Op::Shape{mask:Mask{shape:Shape::Ellipse,center:[0.5,0.5],size:[0.7,0.8],feather:0.2,invert:false},centers:vec![]}},Node{id:"out".into(),op:Op::Merge{background:"bg".into(),foreground:"shift".into(),mask:Some("mask".into()),opacity:0.8,keys:vec![]}}]};
 let budget=2*1024*1024*1024u64;let start=std::time::Instant::now();let oracle=nodal::render(&g,0,&src,budget,&||r.check().is_err())?.0;let full_ref_us=start.elapsed().as_micros();
 let mut s=Session::new(Options{tile:128,workers:if gpu{1}else{4},cache_bytes:if gpu{32*1024*1024}else{768*1024*1024},pixel_budget_bytes:budget,provider})?;
 let full=Rect{x:0,y:0,w,h};let (first,cold)=s.render(&g,0,full,&src,&||r.check().is_err())?;let err=parity(&first,&oracle)?;drop(first);if err>if gpu{1e-5}else{0.}{return Err(super::err("full nodal parity"))}
 let (second,warm)=s.render(&g,1,full,&src,&||r.check().is_err())?;if parity(&second,&oracle)?>if gpu{1e-5}else{0.}{return Err(super::err("warm parity"))}drop(second);drop(oracle);
 let roi=Rect{x:w/4,y:h/4,w:w/2,h:h/2};let (_,roi_cold)=s.render(&g,0,roi,&src,&||r.check().is_err())?;let mut repeats=vec![];let mut edits=vec![];let mut edit_pixels=vec![];let count=if gpu{4}else{20};
 for i in 0..count{let (_,a)=s.render(&g,0,roi,&src,&||r.check().is_err())?;repeats.push(a.elapsed_us);if let Op::Merge{opacity,..}=&mut g.nodes[5].op{*opacity=0.31+i as f32*0.01;}let (_,a)=s.render(&g,0,roi,&src,&||r.check().is_err())?;edits.push(a.elapsed_us);edit_pixels.push(a.cache.evaluated_pixels);}
 let (last,last_report)=s.render(&g,0,roi,&src,&||r.check().is_err())?;drop(s);let oracle=nodal::render(&g,0,&src,budget,&||r.check().is_err())?.0;let mut e=0f64;for y in 0..roi.h{e=e.max(parity(&last[y*roi.w..(y+1)*roi.w],&oracle[(roi.y+y)*w+roi.x..(roi.y+y)*w+roi.x+roi.w])?);}if e>if gpu{1e-5}else{0.}{return Err(super::err("edited ROI parity"))}
 if gpu&&(cold.cache.gpu_dispatches==0||cold.cache.gpu_fallbacks!=0){return Err(super::err("explicit GPU did not dispatch"))}
 cases.push(json!({"width":w,"height":h,"reference_full_us":full_ref_us,"full_cold":cold,"full_warm":warm,"roi_initial":roi_cold,"roi_repeat_latency":summary(&mut repeats),"roi_edit_latency":summary(&mut edits),"roi_edit_evaluated_pixels":edit_pixels,"final_roi":last_report,"full_max_error":err,"edited_roi_max_error":e}));
 }
 let v=json!({"scope":"synthetic CPU FP32 full-frame and 50%-axis ROI; 20 ROI samples per CPU case, nearest-rank P99, source already decoded, source hash included, no physical playback; optional GPU 320x180 only","provider":provider,"cases":cases});save_new(out,&v)?;Ok(v)
}

/// Save an immutable audition sidecar, never inside the transactional journal.
pub fn save_audition(journal:&Path,revision:u64,digest:&str,frame:u64,graph:&Graph,out:&Path)->Result<()>{
 if out.exists(){return Err(err("new audition file required"))}let root=journal.canonicalize()?;let dest=parent(out).canonicalize()?;if dest.starts_with(&root){return Err(err("audition sidecar must be outside journal"))}
 let v=commands::view(&root)?;if v.status.revision!=revision||v.status.document_sha256!=digest||frame>=v.document.sequence.frames as u64{return Err(err("stale audition identity"))}
 if !matches!(graph.domain,nodal::Domain::Linear709){return Err(err("journal audition requires SDR linear709"))}let plan=graph.plan(frame,512*1024*1024)?;if plan.source_ids!=vec!["journal".to_owned()]{return Err(err("audition must use exactly the journal source"))}
 save_new(out,&json!({"schema":1,"journal":root,"revision":revision,"document_sha256":digest,"frame":frame,"graph":graph,"applied":false}))
}

pub fn reconstruct(p:&Path,out:&Path,r:&Runner,camera:bool)->Result<Value>{
 if out.exists()||fs::metadata(p)?.len()>16*1024*1024{return Err(err("new output and bounded reconstruction request required"))}
 use sha2::Digest;let raw=fs::read(p)?;let digest=format!("{:x}",sha2::Sha256::digest(&raw));
 use douno_linear_render::nodal::reconstruction as rec;
 let report=if camera{let q:rec::CameraRequest=serde_json::from_slice(&raw)?;serde_json::to_value(rec::camera(&q)?)?}else{let q:rec::Request=serde_json::from_slice(&raw)?;serde_json::to_value(rec::run(&q,&||r.check().is_err())?)?};
 r.check()?;if hash(p)?!=digest{return Err(err("reconstruction input changed"))}let receipt=json!({"engine":"e17_calibrated_reconstruction_v1","request_sha256":digest,"report":report,"applied":false});save_new(out,&receipt)?;Ok(receipt)
}

#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct AutoSpatial{request:douno_linear_render::nodal::automatic::Request,rasters:BTreeMap<u64,Source>}
pub fn auto_spatial(p:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists()||fs::metadata(p)?.len()>8*1024*1024{return Err(err("bounded automatic reconstruction and new receipt required"))}let request_sha=hash(p)?;let q:AutoSpatial=serde_json::from_reader(BufReader::new(File::open(p)?))?;let root=parent(p).canonicalize()?;let w=q.request.width;let h=q.request.height;if !(16..=384).contains(&w)||!(16..=384).contains(&h)||q.rasters.len()>16{return Err(err("automatic raster budget"))}
 let mut rasters=BTreeMap::new();let mut leases=vec![];for (&id,s)in &q.rasters{r.check()?;if s.path.is_absolute()||s.sha256.len()!=64||!s.sha256.bytes().all(|b|b.is_ascii_hexdigit()){return Err(err("relative verified raster required"))}let path=root.join(&s.path).canonicalize()?;if !path.starts_with(&root)||fs::metadata(&path)?.len()!=(w*h*3)as u64{return Err(err("RGB8 raster path/extent"))}let sha=s.sha256.to_ascii_lowercase();let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(&path,&sha,&||r.check().is_err())?;let bytes=fs::read(&path)?;rasters.insert(id,bytes);leases.push(lease);}
 let report=douno_linear_render::nodal::automatic::run(&q.request,&rasters,&||r.check().is_err())?;for l in leases{l.verify(&||r.check().is_err())?;}if hash(p)?!=request_sha{return Err(err("automatic request changed"))}let receipt=json!({"engine":"e17_automatic_calibrated_v1","request_sha256":request_sha,"report":report,"applied":false,"input_encoding":"undistorted sRGB RGB8"});save_new(out,&receipt)?;Ok(receipt)
}

pub fn refine_camera(p:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists()||fs::metadata(p)?.len()>4*1024*1024{return Err(err("bounded pose request and new receipt required"))}let digest=hash(p)?;let q:douno_linear_render::nodal::reconstruction::RefineRequest=serde_json::from_reader(BufReader::new(File::open(p)?))?;let report=douno_linear_render::nodal::reconstruction::refine(&q,&||r.check().is_err())?;if hash(p)?!=digest{return Err(err("pose request changed"))}let v=json!({"engine":"e17_pose_refine","request_sha256":digest,"report":report,"applied":false});save_new(out,&v)?;Ok(v)
}

#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct JournalSpatial{revision:u64,document_sha256:String,side:u32,request:douno_linear_render::nodal::automatic::Request}
/// Only explicitly selected journal frames; audit sidecar, never a timeline mutation.
pub fn journal_spatial(journal:&Path,p:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists()||fs::metadata(p)?.len()>4*1024*1024{return Err(err("new bounded journal spatial request required"))}
 let root=journal.canonicalize()?;if parent(out).canonicalize()?.starts_with(&root){return Err(err("spatial sidecar must be outside journal"))}
 let input_sha=hash(p)?;let mut cfg:JournalSpatial=serde_json::from_reader(BufReader::new(File::open(p)?))?;
 let q=&mut cfg.request;if !(64..=384).contains(&cfg.side)||!(2..=16).contains(&q.views.len()){return Err(err("journal spatial selection budget"))}
 let status=commands::status(&root)?;if status.revision!=cfg.revision||status.document_sha256!=cfg.document_sha256{return Err(err("stale spatial journal revision"))}
 let mut rasters=BTreeMap::new();for v in &mut q.views{r.check()?;let(w,h,pixels,_)=sequence::nodal_source(&root,cfg.revision,&cfg.document_sha256,v.frame,cfg.side,r)?;if (w as usize,h as usize)!=(q.width,q.height)||pixels.iter().any(|p|p.a!=1.){return Err(err("opaque SDR source and exact calibration extent required"))}
 let bytes:Vec<u8>=pixels.iter().flat_map(|p|p.rgb.map(|x|(douno_linear_render::compositor::encode_srgb(x)*255.).round()as u8)).collect();use sha2::Digest;v.raster_sha256=format!("{:x}",sha2::Sha256::digest(&bytes));if rasters.insert(v.frame,bytes).is_some(){return Err(err("duplicate journal view"))}}
 q.source_sha256=cfg.document_sha256.clone();let report=douno_linear_render::nodal::automatic::run(q,&rasters,&||r.check().is_err())?;
 let graph=report.dense.as_ref().and_then(|d|d.mesh.as_ref()).map(|mesh|json!({"schema":1,"width":q.width,"height":q.height,"domain":"linear709","output":"switch","nodes":[{"id":"source","op":"source","source":"journal"},{"id":"geometry","op":"mesh3d","mesh":mesh},{"id":"preview","op":"merge","background":"source","foreground":"geometry","opacity":1.},{"id":"switch","op":"frame_switch","base":"source","spatial":"preview","ranges":[[q.reference_frame,q.reference_frame.saturating_add(1)]]}]}));
 let now=commands::status(&root)?;if now.revision!=cfg.revision||now.document_sha256!=cfg.document_sha256||hash(p)?!=input_sha{return Err(err("journal spatial evidence changed"))}
 let receipt=json!({"engine":"e17_journal_spatial_audition","journal":root,"revision":cfg.revision,"document_sha256":cfg.document_sha256,"request_sha256":input_sha,"side":cfg.side,"selected_frames":q.views.iter().map(|v|v.frame).collect::<Vec<_>>(),"view_raster_sha256":q.views.iter().map(|v|(&v.frame,&v.raster_sha256)).collect::<Vec<_>>(),"report":report,"graph":graph,"applied":false,"scope":"read-only composed SDR snapshot; supplied calibrated camera geometry, not arbitrary footage or timeline delivery"});
 save_new(out,&receipt)?;Ok(receipt)
}
