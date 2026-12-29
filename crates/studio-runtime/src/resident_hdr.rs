//! Opt-in same-device D3D11 HDR compositor/presenter. CPU prepares existing
//! geometry/color tiles, GPU blends and maps into resident PQ10 textures.
#![forbid(unsafe_code)]
use super::*;
use douno_linear_render::{self as linear,tiles::{HdrSurfaceSink,Region,NativeCandidate,NativeLayer},compositor::Pixel};
use std::{collections::VecDeque,process::{Child,ChildStdin,ChildStdout},sync::mpsc,time::Instant};
const CACHE_BYTES:usize=64*1024*1024;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum HdrRoute{Reference,Resident,Unified}
impl HdrRoute{
 pub(crate) fn parse(value:Option<&str>)->Result<Self>{match value{
  None|Some("reference")=>Ok(Self::Reference),Some("resident")=>Ok(Self::Resident),Some("unified")=>Ok(Self::Unified),
  _=>Err(err("Invalid EDIT_HDR_SURFACE; use reference, resident or unified"))
 }}
 pub(crate) fn configured()->Result<Self>{match env::var("EDIT_HDR_SURFACE"){
  Ok(v)=>Self::parse(Some(&v)),Err(env::VarError::NotPresent)=>Self::parse(None),Err(_)=>Err(err("Invalid HDR route encoding"))
 }}
 pub(crate) fn name(self)->&'static str{match self{Self::Reference=>"cpu_pq10_pipe",Self::Resident=>"d3d11_resident_texture",Self::Unified=>"d3d11_mf_unified"}}
}
pub(crate) fn route_name()->&'static str{HdrRoute::configured().map(HdrRoute::name).unwrap_or("invalid")}
pub(crate) fn requested()->bool{matches!(HdrRoute::configured(),Ok(HdrRoute::Resident|HdrRoute::Unified))}
fn unified_requested()->Result<bool>{Ok(HdrRoute::configured()?==HdrRoute::Unified&&cfg!(windows))}

fn slots(w:usize,h:usize)->usize{w.checked_mul(h).and_then(|n|n.checked_mul(4)).filter(|n|*n>0).map_or(0,|n|(CACHE_BYTES/n).min(16))}
fn header(tag:&[u8;4],frame:u64,len:usize)->Result<[u8;16]>{
 let mut h=[0;16];h[..4].copy_from_slice(tag);h[4..8].copy_from_slice(&u32::try_from(len)?.to_le_bytes());h[8..].copy_from_slice(&frame.to_le_bytes());Ok(h)
}
fn response(input:&mut impl Read,tag:&[u8;4],frame:Option<u64>)->Result<()>{
 let mut h=[0;4];input.read_exact(&mut h)?;if &h!=tag{return Err(err("Resident GPU acknowledgement mismatch"))}
 if let Some(frame)=frame{let mut f=[0;8];input.read_exact(&mut f)?;if u64::from_le_bytes(f)!=frame{return Err(err("Resident GPU frame acknowledgement mismatch"))}}
 Ok(())
}
struct NativeSlot{last_used:u64,ordinal:Option<usize>,clip_id:u64,sha:String,bits:u8,lease:douno_media_io::verified_lease::VerifiedMediaLease,_plan:Temp}
struct NativeState{slots:[Option<NativeSlot>;2],active:Vec<u64>,clock:u64,opens:usize,evictions:u64,hits:u64,declines:u64,advance_us:u64,blocked:HashMap<u64,u64>,cancel:Arc<AtomicBool>,layers:u64,advances:u64,command_bytes:u64,logical_gpu_bytes:u64}
fn choose_slot(slots:[Option<(u64,u64)>;2],active:&[u64],clip:u64)->Option<usize>{
 if let Some(i)=slots.iter().position(|s|s.is_some_and(|(id,_)|id==clip)){return Some(i)}
 if let Some(i)=slots.iter().position(Option::is_none){return Some(i)}
 slots.iter().enumerate().filter_map(|(i,s)|s.filter(|(id,_)|!active.contains(id)).map(|(_,last)|(last,i))).min().map(|(_,i)|i)
}
fn get_u64(input:&mut impl Read)->Result<u64>{let mut p=[0;8];input.read_exact(&mut p)?;Ok(u64::from_le_bytes(p))}
fn admission(input:&mut impl Read,tag:&[u8;4],frame:u64)->Result<Option<u32>>{
 let mut h=[0;4];input.read_exact(&mut h)?;if get_u64(input)?!=frame{return Err(err("native admission stale frame"))}
 if &h==tag{return Ok(None)}
 if &h!=b"NCPU"{return Err(err("native admission invalid tag"))}
 let mut v=[0;4];input.read_exact(&mut v)?;let reason=u32::from_le_bytes(v);
 if !(1..=3).contains(&reason){return Err(err("native admission invalid reason"))}Ok(Some(reason))
}
fn native_ticks(i:&douno_media_io::vfr::Index,p:i64)->Option<i64>{
 let n=i128::from(p)*i128::from(i.num)*10_000_000;let d=i128::from(i.den);
 if n<0||d<=0{return None}i64::try_from((n+d/2)/d).ok()
}
fn native_index(i:&douno_media_io::vfr::Index)->Option<Vec<i64>>{
 if i.validate().is_err()||i.pts.len()>216000||i.key_ordinals.first()!=Some(&0){return None}
 let t=i.pts.iter().map(|&p|native_ticks(i,p)).collect::<Option<Vec<_>>>()?;
 if t.windows(2).any(|p|p[1]-p[0]<=2){return None}Some(t)
}
fn native_open_packet(slot:u32,bits:u8,source:&Path,plan:&Path)->Result<Vec<u8>>{
 let s=source.to_str().ok_or("native source UTF8")?.as_bytes();let p=plan.to_str().ok_or("native plan UTF8")?.as_bytes();
 if s.is_empty()||p.is_empty()||s.len()>32768||p.len()>32768||s.contains(&0)||p.contains(&0){return Err(err("native path bounds"))}
 let mut v=Vec::with_capacity(12+s.len()+p.len());for n in [slot,bits as u32,s.len()as u32]{v.extend(n.to_le_bytes())}v.extend(s);v.extend(p);Ok(v)
}
fn native_receipt(input:&mut impl Read,frame:u64,pts:i64,bits:u8,opens:usize)->Result<u64>{
 response(input,b"NRDY",Some(frame))?;native_receipt_body(input,pts,bits,opens)
}
fn native_receipt_body(input:&mut impl Read,pts:i64,bits:u8,opens:usize)->Result<u64>{let mut a=[0u8;56];input.read_exact(&mut a)?;
 let word=|i:usize|u64::from_le_bytes(a[i..i+8].try_into().unwrap());
 let c:Vec<_>=a[24..].chunks_exact(4).map(|p|u32::from_le_bytes(p.try_into().unwrap())).collect();
 if (word(0)as i64).abs_diff(pts)>1||word(8)==0||word(8)>768*1024*1024||word(16)!=opens as u64||c[0]!=0||c[3]>3||c.iter().any(|&x|x>((1u32<<bits)-1))||[(1,2),(4,5),(6,7)].iter().any(|&(x,y)|c[x]>c[y]){return Err(err("native timeline receipt mismatch"))}
 Ok(word(8))
}
struct Pipe{out:ChildStdin,input:ChildStdout,frame:u64,raw:Vec<u8>,uploads:u64,layers:u64,uniform:u64,native:Option<NativeState>,last_scope:Option<Instant>,scope_interval:Duration}
impl Pipe{
 fn packet(&mut self,tag:&[u8;4],data:&[u8])->Result<()>{self.out.write_all(&header(tag,self.frame,data.len())?)?;self.out.write_all(data)?;Ok(())}
 fn prepare(&mut self,e:&mut linear::Engine<'_>,frame:u64,slot:u32,cfg:&linear::hdr_delivery::Settings,cancel:&AtomicBool,bands:Option<(&[(usize,&[u8])],&linear::hdr_pipeline::BrowserTransform)>)->Result<Value>{
  let t=Instant::now();self.frame=frame;self.uploads=0;self.layers=0;self.uniform=0;
  if let Some(n)=&mut self.native{n.layers=0;n.advances=0;n.command_bytes=0;n.hits=0;n.declines=0;n.advance_us=0;}
  let mut p=[0;12];p[..4].copy_from_slice(&slot.to_le_bytes());p[4..8].copy_from_slice(&(cfg.knee_nits as f32).to_le_bytes());p[8..].copy_from_slice(&(cfg.peak_nits as f32).to_le_bytes());
  self.packet(b"GBEG",&p)?;if let Some((bands,transform))=bands{e.hdr_surface_bands(frame,bands,transform,self,&||cancel.load(Ordering::Acquire))?}else{e.hdr_surface(frame,self,&||cancel.load(Ordering::Acquire))?}
  if let Some(n)=&self.native{for slot in n.slots.iter().flatten(){slot.lease.verify(&||cancel.load(Ordering::Acquire))?;}}
  self.packet(b"GEND",&[])?;self.out.flush()?;response(&mut self.input,b"RDY8",Some(frame))?;
  let native=if self.native.is_some(){
   self.packet(b"NINF",&[])?;self.out.flush()?;response(&mut self.input,b"NSTA",Some(frame))?;
   let logical=get_u64(&mut self.input)?;let usage=get_u64(&mut self.input)?;let budget=get_u64(&mut self.input)?;let opens=get_u64(&mut self.input)?;let issued=get_u64(&mut self.input)?;let hits=get_u64(&mut self.input)?;let discarded=get_u64(&mut self.input)?;
   if hits.checked_add(discarded).is_none_or(|v|v>issued){return Err(err("native prefetch counter mismatch"))}
   let n=self.native.as_ref().unwrap();if opens!=n.opens as u64||logical>768*1024*1024{return Err(err("native resource statistics mismatch"))}
   Some(json!({"native_layers":n.layers,"native_advances":n.advances,"native_command_bytes":n.command_bytes+16,"logical_gpu_bytes":logical,"native_decoder_opens":opens,"resident_sources":n.slots.iter().flatten().count(),"source_evictions":n.evictions,"source_ordinal_hits":n.hits,"prefetch_issued":issued,"prefetch_consumed":hits,"prefetch_discarded":discarded,"native_declines":n.declines,"advance_us":n.advance_us,"dxgi_local_usage_bytes":(usage!=u64::MAX).then_some(usage),"dxgi_local_budget_bytes":(budget!=u64::MAX).then_some(budget),"physical":"NOT_MEASURED"}))
  }else{None};
  Ok(json!({"native":native,"frame":frame,"slot":slot,"source_tile_upload_bytes":self.uploads,"layer_dispatches":self.layers,"uniform_tile_layers":self.uniform,"compositor_gpu_readback_bytes":0,"packed_frame_pipe_bytes":0,"decoder_opens":e.opens,"prepare_ms":t.elapsed().as_millis(),"scope":"GPU texture ready, not physical presentation"}))
 }
 fn show(&mut self,frame:u64,slot:u32,scopes:bool,draft:bool)->Result<Value>{
  let t=Instant::now();self.frame=frame;self.packet(b"SHOW",&slot.to_le_bytes())?;self.out.flush()?;response(&mut self.input,b"DONE",Some(frame))?;
  let mut receipt=json!({"frame":frame,"present_ack_ms":t.elapsed().as_millis(),"packed_frame_pipe_bytes":0,"scope":"same-device GPU CopyResource then DXGI Present S_OK; not actual display event"});
  if scopes&&self.last_scope.is_none_or(|at|at.elapsed()>=self.scope_interval){
   self.last_scope=Some(Instant::now());let scope_start=Instant::now();let mut packet=[0u8;8];packet[..4].copy_from_slice(&slot.to_le_bytes());packet[4..].copy_from_slice(&u32::from(draft).to_le_bytes());self.packet(b"SCOP",&packet)?;self.out.flush()?;response(&mut self.input,b"SC03",Some(frame))?;
   let mut status=[0u8;4];self.input.read_exact(&mut status)?;match u32::from_le_bytes(status){
    0=>{receipt["scope_sample"]=json!({"ready":false,"readback_bytes":0});},
    1=>{let sampled=get_u64(&mut self.input)?;let compile=get_u64(&mut self.input)?;let issue=get_u64(&mut self.input)?;let map=get_u64(&mut self.input)?;let gpu=get_u64(&mut self.input)?;let kind=get_u64(&mut self.input)?;if kind>1{return Err(err("Invalid scope sample kind"))}let mut raw=[0u8;(64*36+257)*4];self.input.read_exact(&mut raw)?;
     let words:Vec<u32>=raw[..9216].chunks_exact(4).map(|p|u32::from_le_bytes(p.try_into().unwrap())).collect();let histogram:Vec<u32>=raw[9216..10240].chunks_exact(4).map(|p|u32::from_le_bytes(p.try_into().unwrap())).collect();let pixels=histogram.iter().map(|v|u64::from(*v)).sum::<u64>();let max=f32::from_bits(u32::from_le_bytes(raw[10240..].try_into().unwrap()));if pixels==0||pixels>3840*2160||!max.is_finite()||!(0.0..=10001.).contains(&max){return Err(err("Invalid GPU reduction"))}
     receipt["scope_sample"]=json!({"ready":true,"frame":sampled,"width":64,"height":36,"readback_bytes":raw.len(),"draft":kind==1,"compile_and_setup_us":compile,"issue_us":issue,"map_us":map,"dispatch_gpu_ns":(gpu!=u64::MAX).then_some(gpu),"words":words,"full_histogram":histogram,"full_pixels":pixels,"full_max_nits":max});},
    _=>return Err(err("Invalid scope mailbox status"))
   }
   let elapsed=scope_start.elapsed();receipt["scope_sample"]["pipe_roundtrip_us"]=json!(elapsed.as_micros());
   let gpu=receipt["scope_sample"]["dispatch_gpu_ns"].as_u64().map(Duration::from_nanos).unwrap_or_default();self.scope_interval=elapsed.max(gpu).saturating_mul(16).clamp(Duration::from_millis(125),Duration::from_secs(2));receipt["scope_sample"]["next_interval_ms"]=json!(self.scope_interval.as_millis());
  }Ok(receipt)
 }
}
impl HdrSurfaceSink for Pipe{
 fn begin_native_frame(&mut self,active:&[u64])->Result<()>{
  if let Some(n)=&mut self.native{n.clock=n.clock.checked_add(1).ok_or("native clock overflow")?;n.active=active.to_vec();n.blocked.retain(|id,until|active.contains(id)&&*until>n.clock);}
  Ok(())
 }
 fn prepare_native(&mut self,c:&NativeCandidate<'_>,layer:&NativeLayer)->Result<bool>{
  let Some(n)=&self.native else{return Ok(false)};
  if n.blocked.contains_key(&c.clip_id){self.native.as_mut().unwrap().declines+=1;return Ok(false)}
  let slots=std::array::from_fn(|i|n.slots[i].as_ref().map(|s|(s.clip_id,s.last_used)));
  let Some(slot)=choose_slot(slots,&n.active,c.clip_id)else{self.native.as_mut().unwrap().declines+=1;return Ok(false)};
  let stop=n.cancel.clone();let cancel=||stop.load(Ordering::Acquire);
  let existing=n.slots[slot].as_ref().is_some_and(|s|s.clip_id==c.clip_id);
  if existing{
   let s=n.slots[slot].as_ref().unwrap();if s.sha!=c.sha||s.bits!=c.bits{return Err(err("native slot identity changed"))}s.lease.verify(&cancel)?;
  }else{
   let Some(ticks)=native_index(c.index)else{return Ok(false)};
   let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(c.path,c.sha,&cancel)?;
   if !lease.uses_share_denial(){return Ok(false)}
   let tmp=Temp::new(&env::temp_dir())?;let plan=tmp.0.join("index.txt");
   let mut f=io::BufWriter::new(OpenOptions::new().write(true).create_new(true).open(&plan)?);
   writeln!(f,"R13I2 {} {} {} {}",c.signal,u8::from(c.full),ticks.len(),c.chroma)?;
   for(i,t)in ticks.iter().enumerate(){writeln!(f,"{} {} {}",i,u8::from(c.index.key_ordinals.binary_search(&i).is_ok()),t)?}
   f.flush()?;f.get_ref().sync_all()?;drop(f);
   let p=native_open_packet(slot as u32,c.bits,&c.path.canonicalize()?,&plan.canonicalize()?)?;
   if self.native.as_ref().unwrap().slots[slot].is_some(){
    self.packet(b"NREL",&(slot as u32).to_le_bytes())?;self.out.flush()?;response(&mut self.input,b"NEND",Some(self.frame))?;
    let bytes=get_u64(&mut self.input)?;if bytes>768*1024*1024{return Err(err("native release budget"))}
    let n=self.native.as_mut().unwrap();n.slots[slot]=None;n.evictions+=1;n.logical_gpu_bytes=bytes;n.command_bytes+=20;
   }
   self.packet(b"NSET",&p)?;self.out.flush()?;let reason=admission(&mut self.input,b"NACK",self.frame)?;
   let n=self.native.as_mut().unwrap();n.command_bytes+=16+p.len()as u64;
   if let Some(reason)=reason{n.declines+=1;n.blocked.insert(c.clip_id,if reason==1{u64::MAX}else{n.clock.saturating_add(30)});return Ok(false)}
   n.opens+=1;n.slots[slot]=Some(NativeSlot{last_used:n.clock,ordinal:None,clip_id:c.clip_id,sha:c.sha.into(),bits:c.bits,lease,_plan:tmp});
  }
  let pts=native_ticks(c.index,*c.index.pts.get(layer.ordinal).ok_or("native ordinal")?).ok_or("native timestamp")?;
  let mut p=[0;8];p[..4].copy_from_slice(&(slot as u32).to_le_bytes());p[4..].copy_from_slice(&u32::try_from(layer.ordinal)?.to_le_bytes());
  let t=Instant::now();self.packet(b"NADV",&p)?;self.out.flush()?;let reason=admission(&mut self.input,b"NRDY",self.frame)?;
  let n=self.native.as_mut().unwrap();n.command_bytes+=24;n.advance_us+=t.elapsed().as_micros().min(u64::MAX as u128)as u64;
  if let Some(reason)=reason{n.slots[slot]=None;n.declines+=1;n.blocked.insert(c.clip_id,if reason==3{u64::MAX}else{n.clock.saturating_add(30)});return Ok(false)}
  let bytes=native_receipt_body(&mut self.input,pts,c.bits,n.opens)?;
  let s=n.slots[slot].as_mut().unwrap();s.lease.verify(&cancel)?;if s.ordinal==Some(layer.ordinal){n.hits+=1}s.ordinal=Some(layer.ordinal);s.last_used=n.clock;
  n.advances+=1;n.logical_gpu_bytes=bytes;Ok(true)
 }
 fn native_layer(&mut self,l:&NativeLayer)->Result<()>{
  let n=self.native.as_ref().ok_or("native sink disabled")?;let slot=n.slots.iter().position(|s|s.as_ref().is_some_and(|s|s.clip_id==l.clip_id)).ok_or("native slot missing")?;
  let mut p=[0u8;64];p[..4].copy_from_slice(&(slot as u32).to_le_bytes());p[4..8].copy_from_slice(&u32::try_from(l.ordinal)?.to_le_bytes());
  for(i,v)in l.params.iter().enumerate(){p[8+i*4..12+i*4].copy_from_slice(&v.to_le_bytes())}
  self.packet(b"NLYR",&p)?;let n=self.native.as_mut().unwrap();n.layers+=1;n.command_bytes+=80;self.layers+=1;Ok(())
 }
 fn begin_tile(&mut self,r:Region)->Result<()>{let mut p=[0;16];for(i,v)in [r.x,r.y,r.w,r.h].into_iter().enumerate(){p[i*4..i*4+4].copy_from_slice(&u32::try_from(v)?.to_le_bytes())}self.packet(b"TILE",&p)}
 fn layer(&mut self,pixels:&[Pixel])->Result<()>{
  if let Some(first)=pixels.first(){
   let values=[first.rgb[0],first.rgb[1],first.rgb[2],first.a];let bits=values.map(f32::to_bits);
   if values.iter().all(|v|v.is_finite())&&pixels.iter().all(|p|[p.rgb[0],p.rgb[1],p.rgb[2],p.a].map(f32::to_bits)==bits){
    let mut raw=[0;16];for(i,v)in values.into_iter().enumerate(){raw[i*4..i*4+4].copy_from_slice(&v.to_le_bytes())}self.packet(b"SOLI",&raw)?;self.uploads+=16;self.layers+=1;self.uniform+=1;return Ok(())
   }
  }
  self.raw.clear();
  for p in pixels{for v in [p.rgb[0],p.rgb[1],p.rgb[2],p.a]{if !v.is_finite(){return Err(err("Nonfinite HDR tile"))}self.raw.extend(v.to_le_bytes())}}
  self.out.write_all(&header(b"LAYR",self.frame,self.raw.len())?)?;self.out.write_all(&self.raw)?;
  self.uploads+=self.raw.len()as u64;self.layers+=1;Ok(())
 }
 fn supports_scene_passes(&self)->bool{true}
 fn scene_pass(&mut self,pass:&linear::scene_program::GpuPass,scale:f32)->Result<()>{
  use linear::scene_program::GpuPass;
  match pass{
   GpuPass::Affine{data}=>{let mut d=*data;d[8][1]=scale;let mut b=Vec::with_capacity(144);for row in d{for v in row{b.extend(v.to_le_bytes())}}self.packet(b"GAFF",&b)},
   GpuPass::Exposure(g,s)=>{let mut b=Vec::with_capacity(8);for v in [*g,*s]{b.extend(v.to_le_bytes())}self.packet(b"GEXP",&b)},
   GpuPass::Curve{data,axis,strength,extra}=>{if data.len()<3||data.len()>511||(data.len()-1)%2!=0{return Err("Resident curve coefficient budget".into())}let mut b=Vec::with_capacity(16+data.len()*16);for v in [*axis,*extra,strength.to_bits(),scale.to_bits()]{b.extend(v.to_le_bytes())}for row in data{for v in row{b.extend(v.to_le_bytes())}}self.packet(b"GCRV",&b)}
  }
 }
 fn end_tile(&mut self)->Result<()>{self.packet(b"TEND",&[])}
}
enum Work{Graphic{edit:Option<commands::Edit>,reply:mpsc::SyncSender<Result<Value>>},Render{frame:u64,slot:u32,reply:mpsc::SyncSender<Result<Value>>},Show{frame:u64,slot:u32,scopes:bool,draft:bool,reply:mpsc::SyncSender<Result<Value>>}}
#[derive(Debug)]pub(crate) struct DeviceLost;
impl std::fmt::Display for DeviceLost{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{write!(f,"native HDR device lost")}}
impl std::error::Error for DeviceLost{}
pub(crate) fn device_lost(e:&(dyn std::error::Error+Send+Sync+'static))->bool{e.is::<DeviceLost>()}
fn classify_child(child:&mut Child,e:Box<dyn std::error::Error+Send+Sync>)->Box<dyn std::error::Error+Send+Sync>{
 // Pipe EOF can arrive just before the child exit status. Never classify a
 // timeout, unknown code, source mismatch or arbitrary text as device loss.
 if !e.downcast_ref::<io::Error>().is_some_and(|v|matches!(v.kind(),io::ErrorKind::UnexpectedEof|io::ErrorKind::BrokenPipe|io::ErrorKind::ConnectionReset|io::ErrorKind::ConnectionAborted|io::ErrorKind::NotConnected|io::ErrorKind::WriteZero)){return e}
 let until=Instant::now()+Duration::from_millis(300);
 loop{match child.try_wait(){
  Ok(Some(s))=>return if s.code()==Some(6){Box::new(DeviceLost)}else{e},
  Ok(None) if Instant::now()<until=>std::thread::sleep(Duration::from_millis(5)),
  _=>return e
 }}
}
pub(crate) struct Session{child:Child,tx:Option<mpsc::SyncSender<Work>>,thread:Option<std::thread::JoinHandle<()>>,cancel:Arc<AtomicBool>,lru:VecDeque<(u64,u32)>,capacity:usize,frame_bytes:usize,unified:bool,draft_key:Option<String>}
impl Session{
 pub(crate) fn new(exe:&Path,j:&Path,rev:u64,digest:&str,w:usize,h:usize,scene:Option<chromium_layers::Configured>)->Result<Self>{
  Self::new_mode(exe,j,rev,digest,w,h,scene,unified_requested()?)
 }
 pub(crate) fn new_compatible(exe:&Path,j:&Path,rev:u64,digest:&str,w:usize,h:usize,scene:Option<chromium_layers::Configured>)->Result<Self>{Self::new_mode(exe,j,rev,digest,w,h,scene,false)}
 fn new_mode(exe:&Path,j:&Path,rev:u64,digest:&str,w:usize,h:usize,scene:Option<chromium_layers::Configured>,unified:bool)->Result<Self>{
  let capacity=slots(w,h);if capacity==0||w>3840||h>2160{return Err(err("GPU resident surface outside budget"))}
  let mut cmd=Command::new(exe);if unified{cmd.arg("--unified");}cmd.arg(w.to_string()).arg(h.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
  #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
  let mut child=cmd.spawn()?;let out=child.stdin.take().ok_or("Missing resident input")?;let input=child.stdout.take().ok_or("Missing resident output")?;
  let(tx,rx)=mpsc::sync_channel::<Work>(1);let(ready,init)=mpsc::sync_channel::<Result<()>>(1);let cancel=Arc::new(AtomicBool::new(false));let stop=cancel.clone();let journal=j.to_path_buf();let hash=digest.to_owned();
  let thread=std::thread::spawn(move||{
   let mut pipe=Pipe{out,input,frame:0,raw:vec![],uploads:0,layers:0,uniform:0,last_scope:None,scope_interval:Duration::from_millis(125),native:unified.then(||NativeState{slots:[None,None],active:vec![],clock:0,opens:0,evictions:0,hits:0,declines:0,advance_us:0,blocked:HashMap::new(),cancel:stop.clone(),layers:0,advances:0,command_bytes:0,logical_gpu_bytes:0})};
   let cfg=linear::hdr_delivery::Settings::default();
   let prepared=(||->Result<_>{response(&mut pipe.input,b"OKAY",None)?;let(lease,t,mut style,_,_)=sequence::GraphicLease::open(&journal,rev,&hash,true)?;style.render.provider=linear::tiles::Provider::Cpu;style.render.tile_size=style.render.tile_size.min(512);Ok((lease,t,style))})();
   let(lease,t,style)=match prepared{Ok(v)=>v,Err(e)=>{let _=ready.send(Err(e));return}};
   let mut engine=match linear::Engine::new_hdr_monitor(&t,&style,linear::budget_default(),&cfg){Ok(e)=>e,Err(e)=>{let _=ready.send(Err(e));return}};
   if engine.width as usize!=w||engine.height as usize!=h{let _=ready.send(Err(err("Resident monitor geometry changed")));return}
   let mut browser=match scene.as_ref().map(chromium_layers::DeliveryWindows::interactive).transpose(){Ok(v)=>v,Err(e)=>{let _=ready.send(Err(e));return}};
   let transform=match linear::hdr_pipeline::BrowserTransform::new(cfg.white_nits){Ok(v)=>v,Err(e)=>{let _=ready.send(Err(e));return}};
   let runner=Runner{cancel:stop.clone(),..Default::default()};
   if ready.send(Ok(())).is_err(){return}
   while !stop.load(Ordering::Acquire){let Ok(work)=rx.recv()else{break};let(reply,result)=match work{
    Work::Graphic{edit,reply}=>(reply,(||->Result<Value>{let(st,_)=lease.draft(edit.as_ref())?;let scene_changed=serde_json::to_value(&engine.graphics_style().scene_program)?!=serde_json::to_value(&st.scene_program)?;if scene_changed{engine.replace_scene_program(st.scene_program.clone())?;}if serde_json::to_value((&engine.graphics_style().motion,&engine.graphics_style().graphic_mattes,&engine.graphics_style().spatial_titles))?!=serde_json::to_value((&st.motion,&st.graphic_mattes,&st.spatial_titles))?{engine.replace_graphics(st.motion,st.graphic_mattes,st.spatial_titles)?;}Ok(json!({"revision":rev,"draft":edit.is_some(),"scene_changed":scene_changed,"graphics_updates":engine.graphics_stats().updates}))})()),
    Work::Render{frame,slot,reply}=>(reply,(||->Result<Value>{
     lease.check()?;
     if let (Some(browser),Some(scene))=(&mut browser,&scene){
      let t=Instant::now();let raw=browser.frame(frame,&runner)?;
      let bands:Vec<_>=scene.anchors.iter().map(|(anchor,index)|(*anchor,raw[*index].as_slice())).collect();
      let capture_ms=t.elapsed().as_millis();
      let mut v=pipe.prepare(&mut engine,frame,slot,&cfg,&stop,Some((&bands,&transform)))?;
      v["chromium"]=browser.receipt();v["chromium"]["scene_sha256"]=json!(scene.scene_sha);v["chromium"]["capture_ms"]=json!(capture_ms);Ok(v)
     }else{pipe.prepare(&mut engine,frame,slot,&cfg,&stop,None)}
    })()),
    Work::Show{frame,slot,scopes,draft,reply}=>(reply,pipe.show(frame,slot,scopes,draft))
   };let ok=result.is_ok();if reply.send(result).is_err()||!ok{break}}
  });
  let mut s=Self{child,tx:Some(tx),thread:Some(thread),cancel,lru:VecDeque::new(),capacity,frame_bytes:w*h*4,unified,draft_key:None};
  match init.recv_timeout(Duration::from_secs(90)){
   Ok(Ok(()))=>Ok(s),Ok(Err(e))=>Err(classify_child(&mut s.child,e)),Err(_)=>Err(err("Resident GPU startup timeout"))
  }
 }
 fn call(&mut self,work:impl FnOnce(mpsc::SyncSender<Result<Value>>)->Work,timeout:Duration)->Result<Value>{
  let(tx,rx)=mpsc::sync_channel(1);self.tx.as_ref().ok_or("Resident GPU closed")?.try_send(work(tx)).map_err(|_|err("Resident GPU queue unavailable"))?;match rx.recv_timeout(timeout){
   Ok(Ok(v))=>Ok(v),Ok(Err(e))=>Err(classify_child(&mut self.child,e)),
   Err(mpsc::RecvTimeoutError::Disconnected)=>Err(classify_child(&mut self.child,io::Error::new(io::ErrorKind::UnexpectedEof,"Resident GPU response disconnected").into())),
   Err(mpsc::RecvTimeoutError::Timeout)=>Err(err("Resident GPU deadline"))
  }
 }
 fn install_graphic(&mut self,edit:Option<commands::Edit>)->Result<()> {let key=edit.as_ref().map(serde_json::to_string).transpose()?;if self.draft_key==key{return Ok(())}self.lru.clear();self.call(|reply|Work::Graphic{edit,reply},Duration::from_secs(90))?;self.draft_key=key;Ok(())}
 pub(crate) fn prepare_graphic_draft(&mut self,frame:u64,edit:commands::Edit)->Result<Value>{if !matches!(&edit,commands::Edit::SetTitleStyle{..}|commands::Edit::SetSceneProgram{..}){return Err(err("Resident HDR accepts one title-style or CE2 scene draft"))}self.install_graphic(Some(edit))?;let mut v=self.prepare_current(frame,1)?;v["draft"]=json!(true);Ok(v)}
 pub(crate) fn prepare(&mut self,start:u64,count:u32)->Result<Value>{self.install_graphic(None)?;self.prepare_current(start,count)}
 fn prepare_current(&mut self,start:u64,count:u32)->Result<Value>{
  let t=Instant::now();if count as usize>self.capacity{return Err(err("Resident window exceeds slots"))}
  let end=start.checked_add(count as u64).ok_or("Resident interval overflow")?;let mut hits=0;let mut records=vec![];
  for frame in start..end{
   if let Some(i)=self.lru.iter().position(|e|e.0==frame){let entry=self.lru.remove(i).unwrap();self.lru.push_back(entry);hits+=1;continue}
   let slot=if self.lru.len()<self.capacity{(0..self.capacity as u32).find(|s|!self.lru.iter().any(|x|x.1==*s)).ok_or("Missing free slot")?}else{
    let i=self.lru.iter().position(|e|e.0<start||e.0>=end).ok_or("Resident protected window full")?;self.lru.remove(i).unwrap().1
   };
   let receipt=self.call(|reply|Work::Render{frame,slot,reply},Duration::from_secs(90))?;self.lru.push_back((frame,slot));records.push(receipt);
  }
  Ok(json!({"format":"pq10_rec2020","surface":"d3d11_resident_texture","active_route":self.provider(),"start":start,"count":count,"cache_bytes":self.lru.len()*self.frame_bytes,"cache_hits":hits,"prepare_ms":t.elapsed().as_millis(),"frames":records,"scope":"GPU surface prepared; physical display not measured"}))
 }
 pub(crate) fn provider(&self)->&'static str{if self.unified{HdrRoute::Unified.name()}else{HdrRoute::Resident.name()}}
 pub(crate) fn cached_frames(&self)->Vec<u64>{self.lru.iter().map(|(f,_)|*f).collect()}
 pub(crate) fn show_graphic_draft(&mut self,frame:u64)->Result<Value>{if self.draft_key.is_none(){return Err(err("No resident HDR draft"))}self.show_current(frame,env::var("EDIT_HDR_SCOPES").ok().as_deref()==Some("1"),true)}
 pub(crate) fn show(&mut self,frame:u64)->Result<Value>{if self.draft_key.is_some(){return Err(err("Cannot present draft as committed HDR frame"))}self.show_current(frame,env::var("EDIT_HDR_SCOPES").ok().as_deref()==Some("1"),false)}
 fn show_current(&mut self,frame:u64,scopes:bool,draft:bool)->Result<Value>{let slot=self.lru.iter().find(|e|e.0==frame).ok_or("Resident frame not prepared")?.1;self.call(|reply|Work::Show{frame,slot,scopes,draft,reply},Duration::from_secs(4))}
}
impl Drop for Session{fn drop(&mut self){self.cancel.store(true,Ordering::Release);let _=self.child.kill();let _=self.child.wait();drop(self.tx.take());if let Some(t)=self.thread.take(){if t.is_finished(){let _=t.join();}}}}
#[cfg(test)]mod tests{use super::*;#[test]fn wire_and_budget(){assert_eq!(slots(3840,2160),2);assert_eq!(slots(1920,1080),8);assert_eq!(slots(320,180),16);let h=header(b"TILE",27,16).unwrap();assert_eq!(&h[..4],b"TILE");assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()),16);assert_eq!(u64::from_le_bytes(h[8..].try_into().unwrap()),27);assert!(response(&mut &b"DONE\x1b\0\0\0\0\0\0\0"[..],b"DONE",Some(28)).is_err());}}

#[cfg(test)]mod native_timeline_tests{
 use super::*;
 fn index()->douno_media_io::vfr::Index{douno_media_io::vfr::Index{version:1,source:String::new(),width:8,height:6,num:1,den:30000,pts:vec![0,1001,3003,4004],key_ordinals:vec![0,2],end:5005,rgb_hash:String::new(),transfer:"smpte2084".into(),primaries:"bt2020".into(),matrix:"bt2020nc".into(),range:"tv".into()}}
 #[test]fn confirmed_child_exit_classification(){
  for code in [2,6,7]{
   let mut command=if cfg!(windows){let mut c=Command::new("cmd.exe");c.args(["/d","/c",&format!("exit /b {code}")]);c}else{let mut c=Command::new("sh");c.args(["-c",&format!("exit {code}")]);c};
   let mut child=command.spawn().unwrap();let _=child.wait().unwrap();
   let e=classify_child(&mut child,io::Error::new(io::ErrorKind::UnexpectedEof,"pipe closed").into());assert_eq!(device_lost(e.as_ref()),code==6);
   let e=classify_child(&mut child,err("source identity mismatch"));assert!(!device_lost(e.as_ref()));
  }
 }
 #[test]fn device_loss_type_not_message(){assert!(device_lost(&DeviceLost));assert!(!device_lost(err("native HDR device lost").as_ref()));}
 #[test]fn eviction_and_pinning(){
  assert_eq!(choose_slot([Some((7,2)),Some((8,9))],&[7,9],9),Some(1));
  assert_eq!(choose_slot([Some((7,2)),Some((8,9))],&[7,8,9],9),None);
  assert_eq!(choose_slot([Some((7,2)),Some((8,9))],&[9],9),Some(0));
  assert_eq!(choose_slot([Some((7,2)),None],&[7,9],9),Some(1));
  assert_eq!(choose_slot([Some((7,2)),None],&[7],7),Some(0));
 }
 #[test]fn typed_admission_is_strict(){
  let mut b=b"NCPU".to_vec();b.extend(17u64.to_le_bytes());b.extend(2u32.to_le_bytes());assert_eq!(admission(&mut b.as_slice(),b"NRDY",17).unwrap(),Some(2));assert!(admission(&mut b.as_slice(),b"NRDY",18).is_err());b[12]=4;assert!(admission(&mut b.as_slice(),b"NRDY",17).is_err());
 }
 #[test]fn independent_vfr_index_rounding(){
  let mut i=index();assert_eq!(native_index(&i).unwrap(),[0,333667,1001000,1334667]);i.key_ordinals=vec![2];assert!(native_index(&i).is_none());i.key_ordinals=vec![0];i.pts[0]=-1;assert!(native_index(&i).is_none());
 }
 #[test]fn native_timeline_packet_and_receipt(){
  let p=native_open_packet(1,10,Path::new("media.mp4"),Path::new("index.txt")).unwrap();assert_eq!(&p[..4],&1u32.to_le_bytes());assert_eq!(&p[4..8],&10u32.to_le_bytes());
  let mut b=b"NRDY".to_vec();for x in [17u64,333667,64*1024,2]{b.extend(x.to_le_bytes())}for x in [0u32,64,940,3,512,512,512,512]{b.extend(x.to_le_bytes())}
  assert_eq!(native_receipt(&mut b.as_slice(),17,333666,10,2).unwrap(),65536);assert!(native_receipt(&mut b.as_slice(),18,333666,10,2).is_err());assert!(native_receipt(&mut b.as_slice(),17,333665,10,2).is_err());assert!(native_receipt(&mut b.as_slice(),17,333666,10,1).is_err());b[36]=1;assert!(native_receipt(&mut b.as_slice(),17,333666,10,2).is_err());
 }
}

#[cfg(test)]mod e13_route_tests{use super::*;#[test]fn route_is_explicit(){assert_eq!(HdrRoute::parse(None).unwrap(),HdrRoute::Reference);assert_eq!(HdrRoute::parse(Some("unified")).unwrap().name(),"d3d11_mf_unified");assert_eq!(HdrRoute::parse(Some("resident")).unwrap().name(),"d3d11_resident_texture");assert!(HdrRoute::parse(Some("typo")).is_err());}}
