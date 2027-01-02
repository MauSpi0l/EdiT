use douno_core::{Command,Project,Result};
use douno_media_io::preview::{self,Preview,Spec};
use douno_session::Session;
use std::{collections::BTreeMap,path::{Path,PathBuf},io::Write,time::Instant};
pub(crate) fn option<'a>(o:&'a BTreeMap<String,String>,k:&str)->Result<&'a str>{o.get(k).map(String::as_str).ok_or_else(||format!("missing {k}").into())}
pub(crate) fn project(o:&BTreeMap<String,String>)->Result<Project>{let p:Project=serde_json::from_slice(&std::fs::read(option(o,"--project")?)?)?;douno_timeline::validate(&p)?;Ok(p)}
fn commands(path:&str)->Result<Vec<Command>>{let v:serde_json::Value=serde_json::from_slice(&std::fs::read(path)?)?;Ok(if v.is_array(){serde_json::from_value(v)?}else{vec![serde_json::from_value(v)?]})}
pub(crate) fn spec(p:&Project,o:&BTreeMap<String,String>)->Result<Spec>{let limit=o.get("--max-side").map(|v|v.parse::<u32>()).transpose()?.unwrap_or(320);if !(2..=1280).contains(&limit){return Err("max-side must be 2..1280".into())}let longest=p.profile.width.max(p.profile.height);let w=((p.profile.width as u64*limit.min(longest) as u64/longest as u64)as u32&!1).max(2);let h=((p.profile.height as u64*limit.min(longest) as u64/longest as u64)as u32&!1).max(2);Ok(Spec{width:w,height:h,fps:p.profile.fps.num})}
pub(crate) fn mib(o:&BTreeMap<String,String>,key:&str,default:u64)->Result<u64>{let n=o.get(key).map(|v|v.parse::<u64>()).transpose()?.unwrap_or(default);n.checked_mul(1024*1024).ok_or_else(||"budget overflow".into())}
pub fn run(mode:&str,o:&BTreeMap<String,String>)->Result<bool>{
 match mode {
  "session-create"=>{let s=Session::create(Path::new(option(o,"--session")?),project(o)?)?;println!("{}",serde_json::to_string_pretty(&s.status())?);}
  "session-edit"|"session-undo"|"session-redo"|"session-status"|"session-export"|"session-snapshot"=>{let mut s=Session::open(Path::new(option(o,"--session")?))?;match mode{"session-edit"=>s.edit(commands(option(o,"--command")?)?)?,"session-undo"=>s.undo()?,"session-redo"=>s.redo()?,"session-snapshot"=>s.snapshot()?,"session-export"=>super::write_new(Path::new(option(o,"--out")?),&serde_json::to_vec_pretty(s.project())?)?,_=>{}}println!("{}",serde_json::to_string_pretty(&s.status())?);}
  "proxy"=>{let p=project(o)?;let spec=spec(&p,o)?;let root=Path::new(option(o,"--cache")?);let budget=mib(o,"--disk-mib",2048)?;for a in &p.assets{println!("{}",preview::build_proxy(root,a,spec,budget)?.display());}}
  "preview"=>{
   let p=project(o)?;let spec=spec(&p,o)?;let root=o.get("--proxy-dir").map(|v|PathBuf::from(v.as_str()));let mem=usize::try_from(mib(o,"--memory-mib",64)?)?;let mut engine=Preview::new(spec,root,mem)?;
   let frames=option(o,"--frames")?.split(',').map(str::parse::<u64>).collect::<std::result::Result<Vec<_>,_>>()?;if frames.is_empty()||frames.len()>1000{return Err("preview accepts 1..1000 frame requests".into())}
   let end=p.tracks.iter().flat_map(|t|t.clips.iter()).map(|c|c.start_frame+c.frames).max().ok_or("empty timeline")?;if frames.iter().any(|&f|f>=end){return Err("preview frame outside timeline".into())}
   let out=Path::new(option(o,"--out")?);std::fs::create_dir(out)?;let mut timings=Vec::new();let black=vec![0u8;spec.bytes()];
   for (i,frame) in frames.into_iter().enumerate(){let start=Instant::now();let result=match douno_timeline::visible_at(&p,frame)?{Some((c,sample))=>{let a=p.assets.iter().find(|a|a.id==c.asset_id).ok_or("missing asset")?;Some(engine.frame(a,sample)?)},None=>None};let elapsed=start.elapsed().as_micros();let bytes=result.as_ref().map(|v|v.as_slice()).unwrap_or(&black);let path=out.join(format!("{i:04}-{frame}.ppm"));let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;write!(f,"P6\n{} {}\n255\n",spec.width,spec.height)?;f.write_all(bytes)?;timings.push(serde_json::json!({"frame":frame,"decode_us":elapsed}));}
   let s=engine.stats();let report=serde_json::json!({"width":spec.width,"height":spec.height,"hits":s.hits,"misses":s.misses,"evictions":s.evictions,"resident_frame_bytes":s.bytes,"requests":timings});super::write_new(&out.join("report.json"),&serde_json::to_vec_pretty(&report)?)?;println!("{report}");
  }
  _=>return Ok(false)
 }
 Ok(true)
}
