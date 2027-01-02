//! Native production runtime, compatible with Studio schema 1 (0.8.8).
//! FFmpeg is a replaceable process provider; no Python in the execution path.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, HashSet}, env, fs::{self, File, OpenOptions}, io::{self, Read, Write, BufReader, Seek, SeekFrom}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}}, time::{Duration, SystemTime, UNIX_EPOCH}};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub mod connector;
pub mod migration;
pub mod commands;
pub mod conexiones;
pub mod analisis_edicion;
pub mod web_relieve;
pub mod sequence;
pub mod timeline_effects;
pub mod cut_room;
pub mod transitions;
pub mod roles;
pub mod timeline_plan;
pub mod timeline_tracking;
pub mod editorial_correlation;
pub mod timeline_scopes;
pub mod timeline_color;
pub mod primitivas;
pub mod panel;
pub mod superficie_asistentes;
pub mod superficie_profesional;
pub mod ingenieria_compositiva;
pub mod panel3d;
pub mod morph_formas;
pub mod grafo_web3d;
pub mod imagen_web;
pub mod comp_espacial;
pub mod panel_motor;
pub mod raw_editor;
pub mod cuentagotas;
pub mod pila;
pub mod interop;
pub mod aep;
pub mod superficie_importar;
pub mod catalogo_aplicar;
pub mod entrega_gui;
pub mod entrega_cli;
pub mod corrientes_medir;
pub mod entrega_propia;
pub mod superficie_entrega;
mod filmcraft_xml;
pub mod timeline_interchange;
pub mod certificacion_formatos;
pub mod automation;
pub mod agent_contract;
pub mod aesthetic;
pub mod spatial_evidence;
pub mod region_rank;
pub mod local_agent;
pub mod ecap_nativo;
pub mod mcp_percepcion;
pub mod superficie_mcp;
pub mod paridad;
pub mod preview;
pub mod preview_upload;
pub mod graphic_pick;
pub mod audio_mix;
pub mod audio_graph;
pub mod nodal_runtime;
pub use douno_audio_analysis::audio_dsp;
pub mod pcm_native;
pub mod audio_separation;
pub mod dialogue_restore;
pub mod audio_intelligence;
pub mod audio_loudness;
pub mod audio_cleanup;
pub use douno_audio_analysis::audio_stretch;
mod audio_hum;
mod dsp_checkpoint;
pub use dsp_checkpoint::Stats as DspCheckpointStats;
mod audio_block_cache;
pub use audio_block_cache::Stats as AudioBlockCacheStats;
pub mod sequence_audio;
pub mod mezcla_cues;
pub mod params_ecap;
pub mod luma_bridge;
pub mod luma_session;
mod luma_preview;
mod luma_av;
mod native_hdr_monitor;
mod resident_hdr;
mod hdr_async;
mod av_scheduler;
pub mod luma_proxy;
#[cfg(feature="native-audio")] pub mod playback;
#[cfg(feature="native-audio")] pub mod scrub;
#[cfg(feature="native-audio")] pub mod native_av;
#[cfg(feature="native-audio")] pub mod audio_meter;
pub mod typography;
/// Controles vivos de la interfaz (spring interrumpible, FLIP, gesto,
/// Live Physics vs Deterministic Scrub). Puro: sin egui ni reloj, la GUI
/// lo consume como `douno_studio::ui::motion`.
pub mod ui;
mod audio_native;
pub use connector::VideoBackend;
pub const FPS: u64 = 30;
const SPF: u64 = 1600;
const MAX_FRAMES: u64 = 54_000;
const MIB: u64 = 1_048_576;
static SERIAL: AtomicU64 = AtomicU64::new(0);
fn err(s: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> { io::Error::other(s.into()).into() }
fn nonce() -> String { format!("{}-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos(), SERIAL.fetch_add(1, Ordering::Relaxed)) }
struct Temp(PathBuf);
impl Temp { fn new(parent: &Path) -> Result<Self> { fs::create_dir_all(parent)?; let p=parent.join(format!(".bym-{}",nonce())); fs::create_dir(&p)?; Ok(Self(p)) } }
impl Drop for Temp { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
struct Lock(PathBuf);
impl Lock { fn new(dir:&Path)->Result<Self>{fs::create_dir_all(dir)?;let p=dir.join(".render.lock");let mut f=OpenOptions::new().write(true).create_new(true).open(&p).map_err(|e|err(format!("Cache locked (verify no live writer before removing .render.lock): {e}")))?;let lock=Self(p);writeln!(f,"{}",std::process::id())?;Ok(lock)} }
impl Drop for Lock {fn drop(&mut self){let _=fs::remove_file(&self.0);}}
pub fn hash(path:&Path)->Result<String>{let mut f=File::open(path)?;let mut h=Sha256::new();let mut b=vec![0;MIB as usize];loop{let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}Ok(format!("{:x}",h.finalize()))}
pub fn key(v:&impl Serialize)->Result<String>{Ok(format!("{:x}",Sha256::digest(serde_json::to_vec(v)?)))}
fn parent(p:&Path)->&Path{p.parent().filter(|x|!x.as_os_str().is_empty()).unwrap_or(Path::new("."))}
/// Explicit unbuffered reference for paired performance audits; not the default.
/// Durability of the directory entry itself, not only the file:
/// without it a power cut can lose a published journal event whose
/// bytes were synced. Unix only; Windows has no std equivalent.
fn sync_parent(p:&Path)->Result<()> {#[cfg(unix)]{File::open(parent(p))?.sync_all()?;}Ok(())}
#[doc(hidden)]pub fn save_new_unbuffered(p:&Path,v:&impl Serialize)->Result<()> {let t=Temp::new(parent(p))?;let f=t.0.join("document");let mut w=File::create(&f)?;serde_json::to_writer_pretty(&mut w,v)?;w.sync_all()?;drop(w);fs::hard_link(f,p)?;sync_parent(p)}
/// Shared runtime R8: bounded buffering of the exact same pretty JSON format.
 /// Preserve flush, durable file sync, temp cleanup and no-overwrite publication.
pub fn save_new(p:&Path,v:&impl Serialize)->Result<()> {save_new_buffered(p,v)}
pub fn save_new_buffered(p:&Path,v:&impl Serialize)->Result<()> {
 let t=Temp::new(parent(p))?;let f=t.0.join("document");
 let mut w=io::BufWriter::with_capacity(64*1024,File::create(&f)?);
 serde_json::to_writer_pretty(&mut w,v)?;w.flush()?;w.get_ref().sync_all()?;drop(w);
 fs::hard_link(f,p)?;sync_parent(p)
}
#[cfg(test)]mod buffered_tracking_tests{use super::*;
 #[test]fn exact_bytes_and_no_overwrite(){
  let t=Temp::new(&env::temp_dir()).unwrap();let a=t.0.join("a.json");let b=t.0.join("b.json");
  let v=json!({"frames":(0..1000).map(|i|json!({"id":i,"bbox":[0.1,0.2,0.3,0.4]})).collect::<Vec<_>>()});
  save_new_unbuffered(&a,&v).unwrap();save_new(&b,&v).unwrap();
  assert_eq!(fs::read(&a).unwrap(),fs::read(&b).unwrap());
  assert!(save_new_buffered(&b,&json!({"overwrite":true})).is_err());
  assert_eq!(fs::read(&a).unwrap(),fs::read(&b).unwrap());
 }
}
fn resolve(base:&Path,p:&Path)->Result<PathBuf>{Ok(fs::canonicalize(base.join(p))?)}
fn strpath(p:&Path)->Result<String>{p.to_str().map(str::to_owned).ok_or_else(||err("Non-Unicode path unsupported by Studio JSON"))}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub struct Shot { pub path:String,pub available:u64,pub has_audio:bool,pub sha256:String,pub id:String,pub start:u64,pub frames:u64,pub locked:bool,pub dialogue:bool,pub title:String,pub template:String,pub reason:String, #[serde(default)] pub native_style:String }
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
pub struct Project {pub schema:u32,pub profile:String,pub tone:String,pub music:String,pub font:String,pub look:String,pub fit:String,pub music_gain:f64,pub normalize:bool,#[serde(default="yes")]pub clean_dialogue:bool,pub shots:Vec<Shot>, #[serde(default)]pub video_backend:VideoBackend, #[serde(default)]pub assume_sdr:bool, #[serde(default)] pub room_tone:String, #[serde(default="noise_default")] pub noise_db:f32}
fn yes()->bool{true}
fn noise_default()->f32{10.}
impl Default for Project {fn default()->Self{Self{schema:1,profile:"16:9".into(),tone:"cine".into(),music:String::new(),font:String::new(),look:"neutral".into(),fit:"contain".into(),music_gain:0.22,normalize:true,clean_dialogue:true,shots:vec![],video_backend:VideoBackend::Compatible,assume_sdr:false,room_tone:String::new(),noise_db:noise_default()}}}
pub fn dimensions(p:&str)->Result<(u32,u32)>{match p{"16:9"=>Ok((1920,1080)),"9:16"=>Ok((1080,1920)),"1:1"=>Ok((1080,1080)),"720p"=>Ok((1280,720)),"4k"=>Ok((3840,2160)),"test"=>Ok((320,180)),_=>Err(err("Unknown profile"))}}
fn tone(t:&str)->Result<(f64,f64,f64)>{match t{"cine"=>Ok((2.,4.8,7.5)),"balanced"=>Ok((1.4,3.2,5.8)),"hype"=>Ok((0.8,1.8,3.8)),"calm"=>Ok((2.5,5.5,9.)),_=>Err(err("Unknown tone"))}}
fn look(s:&str)->Result<&'static str>{match s{"neutral"=>Ok(""),"editorial"=>Ok("eq=contrast=1.06:saturation=1.08"),"vivid"=>Ok("eq=contrast=1.09:saturation=1.20"),"mono"=>Ok("hue=s=0"),"warm"=>Ok("colorbalance=rs=.025:bs=-.025:rm=.035:bm=-.025"),_=>Err(err("Unknown look"))}}
pub fn validate(p:&Project)->Result<u64>{dimensions(&p.profile)?;tone(&p.tone)?;look(&p.look)?;if p.schema!=1||!(0.0..=24.).contains(&p.noise_db)||!matches!(p.fit.as_str(),"contain"|"cover")||!(0.0..=1.).contains(&p.music_gain)||p.shots.is_empty()||p.shots.len()>500{return Err(err("Invalid project settings or shot count"))}let mut ids=HashSet::new();let mut total=0u64;for s in &p.shots{if (!s.native_style.is_empty()&&p.video_backend!=VideoBackend::Native)||s.id.is_empty()||!ids.insert(&s.id)||s.available>MAX_FRAMES||s.frames==0||s.start.checked_add(s.frames).is_none_or(|v|v>s.available)||s.sha256.len()!=64||!s.sha256.bytes().all(|b|b.is_ascii_hexdigit())||s.path.is_empty()||!matches!(s.template.as_str(),"none"|"rise"|"slide"|"center")||s.title.chars().count()>80||s.title.chars().any(char::is_control)||(!s.title.is_empty()&&(s.frames<read_frames(&s.title)||s.template=="none"))||(s.dialogue&&!s.has_audio){return Err(err(format!("Invalid shot {} (source range, title reading time, audio or identity)",s.id)))}total=total.checked_add(s.frames).ok_or_else(||err("Timeline overflow"))?;}if total>MAX_FRAMES{return Err(err("30 minute sequence limit"))}Ok(total)}
/// Reading budget: 2.6 s minimum; ~18 characters per second plus entry/exit.
pub fn read_frames(text:&str)->u64{if text.is_empty(){0}else{78.max(21+(text.chars().count() as u64 * 5).div_ceil(3))}}
/// Tope al cargar un proyecto: ≤500 planos y schema 2 con el original
/// incrustado caben de sobra; antes se leía sin límite (auditoría).
pub const MAX_PROJECT_BYTES: u64 = 16 * MIB;
fn read_bounded(path:&Path,max:u64)->Result<String>{
 if fs::metadata(path)?.len()>max{return Err(err("Project file too large"))}
 let mut bytes=Vec::new();
 File::open(path)?.take(max+1).read_to_end(&mut bytes)?;
 if bytes.len() as u64>max{return Err(err("Project file too large"))}
 Ok(String::from_utf8(bytes)?)
}
pub fn load(path:&Path)->Result<Project>{
 let path=fs::canonicalize(path)?;
 let raw=read_bounded(&path,MAX_PROJECT_BYTES)?;
 #[derive(Deserialize)] struct Header { schema:u32 }
 match serde_json::from_str::<Header>(&raw)?.schema {
  1=>resolve_v1(&raw,parent(&path)),
  2=>migration::verified(&raw,parent(&path)).map(|(_,p)|p),
  _=>Err(err("Unsupported schema"))
 }
}
fn resolve_v1(raw:&str,b:&Path)->Result<Project>{
 let mut p:Project=serde_json::from_str(raw)?;
 validate(&p)?;
 for v in [&mut p.music,&mut p.font,&mut p.room_tone]{if !v.is_empty(){*v=strpath(&resolve(b,Path::new(v))?)?;}}for s in &mut p.shots{s.path=strpath(&resolve(b,Path::new(&s.path))?)?;if !s.native_style.is_empty(){s.native_style=strpath(&resolve(b,Path::new(&s.native_style))?)?;}}Ok(p)}
/// Non-destructive transaction: locked clips retain content AND timeline position.
pub fn edit(p:&Project,mut next:Project)->Result<Project>{validate(&next)?;let mut pos=0;let mut old=HashMap::new();for s in &p.shots{if s.locked{old.insert(s.id.as_str(),(pos,s));}pos+=s.frames;}pos=0;for s in &mut next.shots{if let Some((at,prior))=old.remove(s.id.as_str()){let mut candidate=s.clone();candidate.locked=true;if pos!=at||&candidate!=prior{return Err(err("Locked shot would change; unlock it in a separate transaction"));}}pos+=s.frames;}if !old.is_empty(){return Err(err("Locked shot removed"))}Ok(next)}
/// Ejecuta procesos externos (FFmpeg/ffprobe) con cancelación, timeout
/// y topes de salida en vuelo. Antes solo había cancelación manual:
/// un FFmpeg colgado bloqueaba hasta que la persona cancelara
/// (hallazgo de auditoría). El timeout por defecto es generoso porque
/// también codifica; los probes usan uno corto vía `with_timeout`.
#[derive(Clone)]pub struct Runner{pub cancel:Arc<AtomicBool>,pub timeout:Duration}
impl Default for Runner{fn default()->Self{Self{cancel:Arc::default(),timeout:Duration::from_secs(3600)}}}
impl Runner{
 pub fn with_timeout(&self,timeout:Duration)->Self{Self{cancel:self.cancel.clone(),timeout}}
 pub fn check(&self)->Result<()>{if self.cancel.load(Ordering::Relaxed){Err(err("Cancelled"))}else{Ok(())}}
 pub fn run(&self,program:&str,args:&[String],cwd:Option<&Path>)->Result<(Vec<u8>,String)>{self.check()?;let t=Temp::new(&env::temp_dir())?;let stdout=t.0.join("stdout");let stderr=t.0.join("stderr");let mut cmd=Command::new(program);cmd.args(args).stdin(Stdio::null()).stdout(File::create(&stdout)?).stderr(File::create(&stderr)?);if let Some(p)=cwd{cmd.current_dir(p);}
 #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
 let mut child=cmd.spawn()?;let began=std::time::Instant::now();let status=loop{if let Some(s)=child.try_wait()?{break s}if self.check().is_err(){let _=child.kill();let _=child.wait();return Err(err("Cancelled"))}if began.elapsed()>self.timeout{let _=child.kill();let _=child.wait();return Err(err(format!("{program}: timed out after {}s",self.timeout.as_secs())))}if fs::metadata(&stdout).is_ok_and(|m|m.len()>16*MIB)||fs::metadata(&stderr).is_ok_and(|m|m.len()>16*MIB){let _=child.kill();let _=child.wait();return Err(err("Provider diagnostic output too large"))}std::thread::sleep(Duration::from_millis(25));};let mut ef=File::open(&stderr)?;let len=ef.metadata()?.len();ef.seek(SeekFrom::Start(len.saturating_sub(65536)))?;let mut bytes=vec![];ef.take(65536).read_to_end(&mut bytes)?;let e=String::from_utf8_lossy(&bytes).into_owned();if !status.success(){return Err(err(format!("{program}: {e}")))}if fs::metadata(&stdout)?.len()>16*MIB{return Err(err("Provider diagnostic output too large"))}Ok((fs::read(stdout)?,e))}
 pub fn ff(&self,args:Vec<String>,cwd:Option<&Path>,verbose:bool)->Result<(Vec<u8>,String)>{let mut a=ss(&["-hide_banner","-nostdin","-loglevel",if verbose{"info"}else{"error"},"-y","-filter_threads","1","-filter_complex_threads","1"]);a.extend(args);self.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&a,cwd)}
 pub fn probe(&self,p:&Path,count:bool)->Result<Value>{let mut a=ss(&["-v","error"]);if count{a.push("-count_frames".into())}a.extend(ss(&["-show_streams","-show_format","-of","json"]));a.push(strpath(p)?);let (b,_)=self.with_timeout(Duration::from_secs(if count{600}else{120})).run(&env::var("DOUNO_FFPROBE").unwrap_or_else(|_|"ffprobe".into()),&a,None)?;Ok(serde_json::from_slice(&b)?)}
}
fn ss(s:&[&str])->Vec<String>{s.iter().map(|s|s.to_string()).collect()}
fn num(v:&Value)->Option<f64>{v.as_f64().or_else(||v.as_str()?.parse().ok()).filter(|n|n.is_finite())}
fn stream<'a>(v:&'a Value,kind:&str)->Result<&'a Value>{v["streams"].as_array().and_then(|a|a.iter().find(|s|s["codec_type"]==kind&&(kind!="video"||s["disposition"]["attached_pic"].as_i64()!=Some(1)))).ok_or_else(||err(format!("Missing {kind} stream")))}
fn native_media(path:&Path,assume_sdr:bool)->bool{assume_sdr&&douno_media_io::native::is_y4m(path)&&douno_media_io::provider::native_header(path).is_ok()}
fn source_geometry(r:&Runner,path:&Path,assume_sdr:bool)->Result<[usize;2]>{if native_media(path,assume_sdr){let v=douno_media_io::native::Y4m::open_strict(path)?;Ok([v.width,v.height])}else{let info=r.probe(path,false)?;let v=stream(&info,"video")?;Ok([v["width"].as_u64().filter(|v|*v>0).ok_or("Source width unavailable")?.try_into()?,v["height"].as_u64().filter(|v|*v>0).ok_or("Source height unavailable")?.try_into()?])}}
fn inspect(r:&Runner,path:&Path)->Result<Shot>{inspect_mode(r,path,false)}
fn inspect_mode(r:&Runner,path:&Path,hdr:bool)->Result<Shot>{let path=fs::canonicalize(path)?;
 if !hdr&&douno_media_io::native::is_y4m(&path)&&douno_media_io::provider::native_header(&path).is_ok(){
  let v=douno_media_io::native::Y4m::open_strict(&path)?;let available=v.duration()/SPF;if available==0||available>MAX_FRAMES{return Err(err("Native source duration unsupported"))}
  return Ok(Shot{path:strpath(&path)?,available,has_audio:false,sha256:hash(&path)?,id:String::new(),start:0,frames:1,locked:false,dialogue:false,title:String::new(),template:"none".into(),reason:String::new(),native_style:String::new()})
 }
 let d=r.probe(&path,false)?;let v=stream(&d,"video")?;if hdr{douno_linear_render::hdr_pipeline::signal(v)?;}else if matches!(v["color_transfer"].as_str(),Some("smpte2084"|"arib-std-b67"))||matches!(v["color_primaries"].as_str(),Some("bt2020"|"smpte432"|"smpte431")){return Err(err("HDR/wide gamut requires specialized compositor; no silent SDR conversion"))}let dur=num(&v["duration"]).or_else(||num(&d["format"]["duration"])).ok_or_else(||err("Unknown source duration"))?;if !((1.0/30.0)..=1800.0).contains(&dur){return Err(err("Source duration unsupported"))}let h=hash(&path)?;Ok(Shot{path:strpath(&path)?,available:(dur*30.+1e-6).floor()as u64,has_audio:stream(&d,"audio").is_ok(),sha256:h,id:String::new(),start:0,frames:1,locked:false,dialogue:false,title:String::new(),template:"none".into(),reason:String::new(),native_style:String::new()})}
fn music_features(r:&Runner,music:&str)->Result<(Vec<f64>,Option<douno_core::MusicMap>)>{
 if music.is_empty(){return Ok((vec![],None))}
 let t=Temp::new(&env::temp_dir())?;let d=r.probe(Path::new(music),false)?;stream(&d,"audio")?;
 if !num(&d["format"]["duration"]).is_some_and(|x|x>0.&&x<=1800.){return Err(err("Music duration unsupported"))}
 let identity=hash(Path::new(music))?;let raw=t.0.join("analysis.raw");
 r.ff(ss(&["-i",music,"-vn","-ac","1","-ar","48000","-t","1800","-f","f32le",&strpath(&raw)?]),None,false)?;
 if fs::metadata(&raw)?.len()>48000*1800*4{return Err(err("PCM analysis budget exceeded"))}
 let bytes=fs::metadata(&raw)?.len();if bytes%4!=0{return Err(err("Partial PCM"))}
 let mut reader=BufReader::new(File::open(raw)?);let mut pcm=Vec::new();pcm.try_reserve_exact((bytes/4) as usize)?;let mut buf=[0u8;65536];let mut remaining=bytes;
 while remaining>0{r.check()?;let n=remaining.min(buf.len() as u64) as usize;reader.read_exact(&mut buf[..n])?;for b in buf[..n].chunks_exact(4){let x=f32::from_le_bytes(b.try_into()?);if !x.is_finite(){return Err(err("Invalid PCM"))}pcm.push(x);}remaining-=n as u64;}if reader.read(&mut buf[..1])?!=0{return Err(err("PCM grew during analysis"))}
 let map=douno_audio_analysis::analyze_adaptive(&pcm,identity.clone());r.check()?;
 if hash(Path::new(music))?!=identity{return Err(err("Music changed during analysis"))}
 let mut e:Vec<f64>=pcm.chunks(2400).map(|w|(w.iter().map(|x|(*x as f64).powi(2)).sum::<f64>()/w.len() as f64).sqrt()).collect();
 if !e.is_empty(){let mut sorted=e.clone();sorted.sort_by(f64::total_cmp);let peak=sorted[(sorted.len()-1)*9/10].max(0.001);for x in &mut e{*x=(*x/peak).min(1.);}}
 Ok((e,Some(map)))
}

pub fn plan(r:&Runner,paths:&[PathBuf],music:&str,style:&str,title:&str,protect:bool)->Result<Project>{plan_mode(r,paths,music,style,title,protect,false)}
pub fn plan_hdr(r:&Runner,paths:&[PathBuf],music:&str,style:&str,title:&str,protect:bool)->Result<Project>{plan_mode(r,paths,music,style,title,protect,true)}
fn plan_mode(r:&Runner,paths:&[PathBuf],music:&str,style:&str,title:&str,protect:bool,hdr:bool)->Result<Project>{if paths.is_empty()||paths.len()>500||title.chars().count()>80||title.chars().any(char::is_control){return Err(err("Invalid plan inputs"))}let (lo,base,hi)=tone(style)?;let music=if music.is_empty(){String::new()}else{strpath(&fs::canonicalize(music)?)?};let (energy,map)=music_features(r,&music)?;let cues=map.as_ref().map(douno_core::semantic::music_cues).unwrap_or_default();let semantic=douno_core::semantic::profile(match style{"hype"=>"music_video","calm"=>"ambient","balanced"=>"lifestyle",_=>"cinematic"}).unwrap();let mut p=Project{tone:style.into(),music,..Default::default()};if hdr{p.video_backend=VideoBackend::Native;}let mut pos=0u64;for(i,path)in paths.iter().enumerate(){r.check()?;let mut s=inspect_mode(r,path,hdr)?;let e=if energy.is_empty(){0.5}else{let start=((pos as f64/1.5).round()as usize).min(energy.len()-1);let a=&energy[start..(start+40).min(energy.len())];a.iter().sum::<f64>()/a.len()as f64};let opening=i==0&&!title.is_empty();let closing=i+1==paths.len();let keep=protect&&s.has_audio;let min=(lo*30.).round()as u64;let min=if opening{min.max(read_frames(title)).max(96)}else{min};let max=((hi*30.).round()as u64).max(min);let mut n=((base+0.7*(0.5-e)*(hi-lo))*30.).round()as u64;if closing{n=n.max((base*30.).round()as u64)}n=n.clamp(min,max).min(s.available);s.reason=format!("Permanencia adaptativa, energía {e:.2}");if keep{n=s.available;s.reason="Audio protegido, toma completa".into();}else if !opening&&!closing{if let Some(a)=douno_core::semantic::snap((pos+n)*SPF,(pos+min)*SPF,(pos+max.min(s.available))*SPF,14*SPF,&cues,&[],semantic){let f=(a.sample+SPF/2)/SPF;if f>=pos+min&&f<=pos+max.min(s.available){n=f-pos;s.reason.push_str("; acento semántico");}}}if n<min{s.reason.push_str("; fuente corta, revisar");}if opening&&n>=read_frames(title){s.title=title.into();s.template=if style=="hype"&&!cues.is_empty(){"slide"}else{"rise"}.into();s.reason.push_str("; reserva de lectura");}if closing{s.reason.push_str("; cierre");}s.frames=n;s.dialogue=keep;s.id=key(&(i,&s.sha256))?[..24].into();pos+=n;p.shots.push(s);}validate(&p)?;Ok(p)}
pub fn font(p:&Project)->Result<PathBuf>{if !p.font.is_empty(){return Ok(fs::canonicalize(&p.font)?)}for f in [PathBuf::from(env::var("WINDIR").unwrap_or_else(|_|"C:/Windows".into())).join("Fonts/segoeui.ttf"),PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf")]{if f.is_file(){return Ok(f)}}Err(err("Select local TTF/OTF font"))}
pub fn fingerprint(p:&Project)->Result<String>{let mut m=HashMap::new();let mut sources=vec![];for s in &p.shots{let h=if let Some(h)=m.get(&s.path){String::clone(h)}else{let h=hash(Path::new(&s.path))?;m.insert(s.path.clone(),h.clone());h};if h!=s.sha256{return Err(err(format!("Source changed: {}",s.path)))}sources.push(h);}key(&json!({"sources":sources,"room_tone":if p.room_tone.is_empty(){String::new()}else{hash(Path::new(&p.room_tone))?},"native_styles":p.shots.iter().map(connector::style_hash).collect::<Result<Vec<_>>>()?,"music":if p.music.is_empty(){String::new()}else{hash(Path::new(&p.music))?},"font":if p.shots.iter().any(|s|!s.title.is_empty()){hash(&font(p)?)?}else{String::new()}}))}
fn vfilter(p:&Project,s:&Shot,w:u32,h:u32,t:&Path)->Result<String>{let fit=if p.fit=="contain"{"decrease"}else{"increase"};let pad=if fit=="decrease"{format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2")}else{format!("crop={w}:{h}")};let mut f=format!("fps=30,scale={w}:{h}:force_original_aspect_ratio={fit}:force_divisible_by=2,{pad},setsar=1");let l=look(&p.look)?;if !l.is_empty(){f.push(',');f.push_str(l);}if !s.title.is_empty(){fs::write(t.join("title.txt"),&s.title)?;fs::copy(font(p)?,t.join("font.ttf"))?;let end=(s.frames as f64/30.).min(4.5_f64.max(read_frames(&s.title)as f64/30.));let fs=((h as f64*0.064).round().min(w as f64*0.76/(s.title.chars().count()as f64*0.70)))as u32;let x=format!("{}",w as f64*0.08);let y=format!("{}",h as f64*0.79);let e="(min(1,max(0,t/0.5)))* (min(1,max(0,t/0.5)))*(3-2*min(1,max(0,t/0.5)))";let (x,y)=match s.template.as_str(){"rise"=>(x,format!("{y}+{}*(1-({e}))",h as f64*0.09)),"slide"=>(format!("{x}-{}*(1-({e}))",w as f64*0.1),y),_=>("(w-tw)/2".into(),"(h-th)/2".into())};f.push_str(&format!(",drawtext=fontfile=font.ttf:textfile=title.txt:expansion=none:fontsize={}:fontcolor=white:box=1:boxcolor=black@0.5:boxborderw={}:x='{x}':y='{y}':alpha='max(0,min(1,min(t/0.35,({end}-t)/0.35)))':enable='lt(t,{end})'",fs.max(10),(h/70).max(4)));}Ok(f+",format=yuv420p")}
fn verify(r:&Runner,p:&Path,n:u64,w:u32,h:u32)->Result<Value>{let v=r.probe(p,true)?;let s=stream(&v,"video")?;if num(&s["nb_read_frames"])!=Some(n as f64)||num(&s["width"])!=Some(w as f64)||num(&s["height"])!=Some(h as f64){return Err(err("Frame count or dimensions mismatch"))}Ok(v)}
fn delay(r:&Runner)->Result<u64>{let t=Temp::new(&env::temp_dir())?;let mut a=vec![0;48000*4];a[40000..40004].copy_from_slice(&0.8f32.to_le_bytes());fs::write(t.0.join("in.raw"),a)?;r.ff(ss(&["-f","f32le","-ar","48000","-ac","1","-i","in.raw","-af","apad=pad_len=4800,afftdn=nr=10:nf=-45","-f","f32le","out.raw"]),Some(&t.0),false)?;let a=fs::read(t.0.join("out.raw"))?;let (i,x)=a.chunks_exact(4).enumerate().map(|(i,b)|(i,f32::from_le_bytes(b.try_into().unwrap()).abs())).max_by(|a,b|a.1.total_cmp(&b.1)).ok_or_else(||err("No calibration samples"))?;if !(10000..=14800).contains(&i)||x<0.1{return Err(err("Denoise latency calibration failed"))}Ok((i-10000)as u64)}
fn size(dir:&Path)->Result<u64>{let mut sum=0u64;for entry in fs::read_dir(dir)?{let e=entry?;let ty=e.file_type()?;if ty.is_symlink(){return Err(err("Symlinks are not allowed in managed cache"))}sum=sum.checked_add(if ty.is_dir(){size(&e.path())?}else{e.metadata()?.len()}).ok_or_else(||err("Cache size overflow"))?;}Ok(sum)}
// Cache entries are private, content-addressed directories. Never evict arbitrary files.
fn regular(p:&Path)->bool{fs::symlink_metadata(p).is_ok_and(|m|m.file_type().is_file())}
fn owned_entry(folder:&Path)->bool{let Some(n)=folder.file_name().and_then(|v|v.to_str())else{return false};let Some((prefix,digest))=n.split_once('-')else{return false};let media=match prefix{"v"=>"video.mp4","a"=>"audio.raw",_=>return false};if digest.len()!=64||!digest.bytes().all(|b|b.is_ascii_hexdigit())||!fs::symlink_metadata(folder).is_ok_and(|m|m.file_type().is_dir())||!regular(&folder.join(media))||!regular(&folder.join("sha256")){return false}let Ok(entries)=fs::read_dir(folder)else{return false};entries.into_iter().all(|e|e.is_ok_and(|e|e.file_type().is_ok_and(|t|t.is_file())&&e.file_name().to_str().is_some_and(|n|n==media||n=="sha256"||n=="access")))}
fn touch(folder:&Path){let p=folder.join("access");if !p.exists()||regular(&p){let _=fs::write(p,nonce());}}
fn valid_cache(folder:&Path,name:&str)->bool{if !owned_entry(folder){return false}let f=folder.join(name);let m=folder.join("sha256");let valid=regular(&f)&&matches!((fs::read_to_string(m),hash(&f)),(Ok(a),Ok(b)) if a==b);if valid{touch(folder)}valid}
fn store(folder:&Path,name:&str,src:&Path,budget:u64,cache:&Path)->Result<()>{let len=fs::metadata(src)?.len();if len.saturating_add(1024)>budget{return Err(err("Single cache entry exceeds budget"))}if folder.exists(){if !owned_entry(folder){return Err(err("Unrecognized cache entry; choose a clean cache directory"))}fs::remove_dir_all(folder)?;}let mut used=size(cache)?;if used.saturating_add(len+1024)>budget{let mut entries=vec![];for e in fs::read_dir(cache)?{let e=e?;let p=e.path();if owned_entry(&p){let age=fs::metadata(p.join("access")).and_then(|m|m.modified()).or_else(|_|e.metadata()?.modified()).unwrap_or(UNIX_EPOCH);entries.push((age,p));}}entries.sort_by(|a,b|a.0.cmp(&b.0).then(a.1.cmp(&b.1)));for (_,p) in entries{if used.saturating_add(len+1024)<=budget{break}let n=size(&p)?;fs::remove_dir_all(p)?;used=used.saturating_sub(n);}if used.saturating_add(len+1024)>budget{return Err(err("Cache budget blocked by unmanaged files"))}}
 // Write the entry in a private stage and publish the complete directory at once.
 let stage=Temp::new(cache)?;fs::copy(src,stage.0.join(name))?;fs::write(stage.0.join("sha256"),hash(src)?)?;touch(&stage.0);fs::rename(&stage.0,folder)?;Ok(())}

fn loud(r:&Runner,path:&Path)->Result<Value>{let(_,s)=r.ff(ss(&["-i",&strpath(path)?,"-vn","-af","loudnorm=I=-16:TP=-1.5:LRA=11:print_format=json","-f","null","-"]),None,true)?;let i=s.rfind('{').ok_or_else(||err("Missing loudnorm report"))?;let j=s[i..].find('}').ok_or_else(||err("Truncated loudnorm report"))?+i;Ok(serde_json::from_str(&s[i..=j])?)}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Report{pub version:String,pub frames:u64,pub dimensions:[u32;2],pub duration:f64,pub video_hits:usize,pub audio_hits:usize,pub sha256:String,pub input_fingerprint:String,pub project_key:String,pub normalization:Value}
pub fn render(p:&Project,out:&Path,cache:&Path,r:&Runner,budget_mib:u64)->Result<Report>{let total=validate(p)?;if out.exists()||out.extension().and_then(|x|x.to_str())!=Some("mp4")||!(64..=32768).contains(&budget_mib){return Err(err("Use a new .mp4 output and valid cache budget"))}let (w,h)=dimensions(&p.profile)?;let fp=fingerprint(p)?;let mut checked=HashSet::new();for s in &p.shots{if checked.insert(&s.path){let a=inspect(r,Path::new(&s.path))?;if a.sha256!=s.sha256||a.available!=s.available||a.has_audio!=s.has_audio{return Err(err("Source metadata changed"))}}}let pk=key(p)?;let budget=budget_mib*MIB;let _lock=Lock::new(cache)?;let cache=fs::canonicalize(cache)?;let scratch=Temp::new(parent(out))?;let t=&scratch.0;let version=r.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&ss(&["-version"]),None)?.0;let provider=key(&version)?;let fontsha=if p.shots.iter().any(|s|!s.title.is_empty()){hash(&font(p)?)?}else{String::new()};let noise_hash=if p.room_tone.is_empty(){String::new()}else{hash(Path::new(&p.room_tone))?};let mut hits=[0usize;2];let mut dly=None;let mut concat=File::create(t.join("concat.txt"))?;let mut audio=File::create(t.join("dialogue.raw"))?;
 for(i,s)in p.shots.iter().enumerate(){r.check()?;let video_provider=if p.video_backend==VideoBackend::Native&&native_media(Path::new(&s.path),p.assume_sdr){"native_y4m_709_v1"}else{"ffmpeg"};let vk=key(&json!([VERSION,provider,video_provider,s.sha256,s.start,s.frames,p.profile,p.look,p.fit,s.title,s.template,p.video_backend,p.assume_sdr,connector::style_hash(s)?,if s.title.is_empty(){""}else{&fontsha}]))?;let vf=cache.join(format!("v-{vk}"));let n=s.frames;let start=format!("{:.9}",s.start as f64/30.);let nstr=n.to_string();let unit=Temp::new(t)?;
 if valid_cache(&vf,"video.mp4"){hits[0]+=1}else{if p.video_backend==VideoBackend::Native{connector::render_video(p,s,w,h,&unit.0,r)?;}else{let filter=vfilter(p,s,w,h,&unit.0)?;r.ff(ss(&["-ss",&start,"-i",&s.path,"-map","0:V:0","-an","-vf",&filter,"-frames:v",&nstr,"-c:v","libx264","-preset","veryfast","-crf","18","-threads","2","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","video.mp4"]),Some(&unit.0),false)?;}verify(r,&unit.0.join("video.mp4"),n,w,h)?;store(&vf,"video.mp4",&unit.0.join("video.mp4"),budget,&cache)?;}
 let name=format!("shot{i:05}.mp4");if fs::hard_link(vf.join("video.mp4"),t.join(&name)).is_err(){fs::copy(vf.join("video.mp4"),t.join(&name))?;}writeln!(concat,"file '{name}'\nduration {:.12}",n as f64/30.)?;
 let (raw,hit)=audio_mix::cached_shot(p,s,&cache,budget,&provider,&noise_hash,&unit.0,r,&mut dly)?;if hit{hits[1]+=1}io::copy(&mut File::open(raw)?,&mut audio)?;
 }drop(concat);drop(audio);r.ff(ss(&["-f","concat","-safe","1","-i","concat.txt","-map","0:v:0","-c","copy","video.mp4"]),Some(t),false)?;verify(r,&t.join("video.mp4"),total,w,h)?;let dur=total as f64/30.;let mut norm=audio_mix::master(p,total,t,r)?;r.ff(ss(&["-i","video.mp4","-f","f32le","-ar","48000","-ac","2","-i","master.raw","-map","0:v:0","-map","1:a:0","-c:v","copy","-c:a","aac","-b:a","192k","-movflags","+faststart","final.mp4"]),Some(t),false)?;let finalp=t.join("final.mp4");let info=verify(r,&finalp,total,w,h)?;let vd=num(&stream(&info,"video")?["duration"]).ok_or_else(||err("Missing video duration"))?;let ad=num(&stream(&info,"audio")?["duration"]).ok_or_else(||err("Missing audio duration"))?;if (vd-dur).abs()>1./30.+0.002||(ad-dur).abs()>0.04{return Err(err("Audio/video duration mismatch"))}if norm["status"]=="applied"{let m=loud(r,&finalp)?;let l=num(&m["input_i"]);let tp=num(&m["input_tp"]);norm=json!({"status":if l.is_some_and(|x|(x+16.).abs()<=1.)&&tp.is_some_and(|x|x<=-1.3){"verified"}else{"outside_target"},"output_lufs":l,"output_dbtp":tp});}r.check()?;if fingerprint(p)?!=fp{return Err(err("Input changed during render"))}let sha=hash(&finalp)?;fs::hard_link(&finalp,out)?;Ok(Report{version:VERSION.into(),frames:total,dimensions:[w,h],duration:dur,video_hits:hits[0],audio_hits:hits[1],sha256:sha,input_fingerprint:fp,project_key:pk,normalization:norm})}
pub fn publish_review(p:&Project,review:&Path,report:&Report,out:&Path)->Result<String>{if out.extension().and_then(|x|x.to_str())!=Some("mp4"){return Err(err("New .mp4 destination required"))}if key(p)?!=report.project_key||fingerprint(p)?!=report.input_fingerprint||hash(review)?!=report.sha256{return Err(err("Review is stale or damaged"))}let t=Temp::new(parent(out))?;let dst=t.0.join("review.mp4");fs::copy(review,&dst)?;if hash(&dst)?!=report.sha256{return Err(err("Copy verification failed"))}fs::hard_link(dst,out)?;Ok(report.sha256.clone())}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Job{pub project:PathBuf,pub out:PathBuf,pub cache:PathBuf,#[serde(default="budget")]pub budget_mib:u64}fn budget()->u64{2048}
/// Durable per-job receipts. Successful jobs are reused only if the project, provider and output still match.
pub fn batch(jobs:&[Job],journal:&Path,r:&Runner)->Result<Vec<Value>>{if jobs.is_empty()||jobs.len()>1000{return Err(err("1–1000 jobs required"))}let _lock=Lock::new(journal)?;let provider=r.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&ss(&["-version"]),None)?.0;let mut results=vec![];for j in jobs{if r.check().is_err(){break}let result=(||->Result<Value>{let p=load(&j.project)?;let k=key(&(VERSION,&provider,j,&p,fingerprint(&p)?))?;let receipt=journal.join(format!("{k}.json"));if receipt.exists(){let old:Report=serde_json::from_reader(BufReader::new(File::open(receipt)?))?;if hash(&j.out).ok().as_ref()==Some(&old.sha256){return Ok(json!({"status":"ok","resumed":true,"report":old}))}return Err(err("Prior output missing or damaged; use new destination and job key"))}let rep=render(&p,&j.out,&j.cache,r,j.budget_mib)?;save_new(&receipt,&rep)?;Ok(json!({"status":"ok","resumed":false,"report":rep}))})();results.push(result.unwrap_or_else(|e|json!({"status":"error","project":j.project,"error":e.to_string()})));}Ok(results)}
#[cfg(test)]mod tests{use super::*;#[test]fn read_budget(){assert_eq!(read_frames("Hi"),78);assert!(read_frames(&"A".repeat(80))>120);}#[test]fn limits(){assert!(validate(&Project::default()).is_err());assert!(dimensions("8k").is_err());}#[test]fn cancellation(){let r=Runner::default();r.cancel.store(true,Ordering::Relaxed);assert!(r.check().is_err());}#[test]fn no_overwrite(){let t=Temp::new(&env::temp_dir()).unwrap();let p=t.0.join("x.json");save_new(&p,&json!(1)).unwrap();assert!(save_new(&p,&json!(2)).is_err());assert_eq!(serde_json::from_reader::<_,Value>(File::open(p).unwrap()).unwrap(),json!(1));}
#[test]fn load_rejects_oversized_project(){let t=Temp::new(&env::temp_dir()).unwrap();let p=t.0.join("big.json");fs::write(&p,vec![b' ';(MAX_PROJECT_BYTES+1)as usize]).unwrap();assert!(load(&p).unwrap_err().to_string().contains("too large"));let q=t.0.join("small.json");fs::write(&q,"{\"schema\":99}").unwrap();assert!(load(&q).unwrap_err().to_string().contains("Unsupported schema"));}
#[cfg(unix)]#[test]fn runner_times_out(){let r=Runner::default().with_timeout(Duration::from_millis(200));let began=std::time::Instant::now();let e=r.run("/bin/sh",&["-c".into(),"sleep 30".into()],None).unwrap_err();assert!(e.to_string().contains("timed out"),"{e}");assert!(began.elapsed()<Duration::from_secs(5));let (out,_)=Runner::default().run("/bin/sh",&["-c".into(),"printf hola".into()],None).unwrap();assert_eq!(out,b"hola");}}

#[cfg(test)]mod cache_budget_tests{use super::*;#[test]fn evicts_only_owned_entries(){let t=Temp::new(&env::temp_dir()).unwrap();let cache=t.0.join("cache");fs::create_dir(&cache).unwrap();let src=t.0.join("data");fs::write(&src,vec![1u8;2048]).unwrap();fs::write(cache.join("user.txt"),b"keep").unwrap();let a=cache.join(format!("a-{}","a".repeat(64)));let b=cache.join(format!("a-{}","b".repeat(64)));store(&a,"audio.raw",&src,4096,&cache).unwrap();assert!(valid_cache(&a,"audio.raw"));store(&b,"audio.raw",&src,4096,&cache).unwrap();assert!(!a.exists());assert!(valid_cache(&b,"audio.raw"));assert_eq!(fs::read(cache.join("user.txt")).unwrap(),b"keep");}}

pub mod media_conform;
pub mod media_ingestion;

pub mod timebase;

mod studio_io;

pub mod chromium_layers;
pub mod editorial;
pub mod editorial_tools;
pub mod organization;
pub mod otio;
pub mod exchange;
pub mod edl_import;
pub mod superficie_gen_audio;
pub mod paleta;
pub mod superficie_splats;
pub mod superficie_motion_vfx_3d;
pub mod plugin_wasm_journal;
pub mod banco_hdr;
pub mod controles_nativos;
pub mod strip;
pub mod captions;
pub mod subtitles;
pub mod usage;
pub mod voice;
pub mod editorial_trials;

/// Produce review copies from the same revision-bound mix as the WAV export.
pub fn audio_copies(journal: &Path, cache: &Path, first: u64, count: u64,
                    mix: &sequence_audio::Mix, room: bool, r: &Runner) -> Result<PathBuf> {
    if count == 0 || count > 48_000 * if room { 30 } else { 1800 } {
        return Err("Elige un intervalo de audio más corto".into());
    }
    let home = parent(journal);
    let stage = Temp::new(home)?;
    let wav = stage.0.join("mix.wav");
    let blocks = cache.with_extension("mix-blocks");
    sequence_audio::render_wav(journal,&wav,cache,first,count,mix,r,2048,&blocks,256)?;
    r.check()?;
    let digest = hash(&wav)?;
    let out = home.join(format!("{}-{}",if room {"Dialogo"} else {"Separacion"},nonce()));
    if room {
        let cfg = stage.0.join("room.json");
        save_new(&cfg,&serde_json::json!({"mode":"delayed_prediction","strength":0.5}))?;
        dialogue_restore::acoustic(&wav,&digest,&cfg,&out,r)?;
    } else {
        audio_separation::run(&wav,&digest,&out,r)?;
    }
    Ok(out)
}
pub mod studio_tools;
pub mod rhythm;
pub mod retime_edit;
pub mod assistant_edit;
pub mod motion_path;

pub mod av_native;
