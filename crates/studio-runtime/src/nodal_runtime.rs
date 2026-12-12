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
  let n=graph.width*graph.height;if n as u64*16*j.sources.len()as u64>b.options.pixel_budget_bytes{return Err(err("source budget"))}
  let mut inputs=BTreeMap::new();let mut leases=vec![];let mut provenance=BTreeMap::new();
  for(id,src)in &j.sources{let at=j.frame.checked_add_signed(src.offset).ok_or("temporal frame out of range")?;let s=src.frames.get(&at).ok_or("missing explicit temporal source frame")?;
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
