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
