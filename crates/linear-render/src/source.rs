//! Sequential decode with per-frame PTS verification. No full-resolution proxy is written.
use douno_core::{Asset,Result,SR};
use douno_color::Transfer;
use douno_media_io::{vfr::Index,provider::{self,Kind,NativeReader}};
use serde_json::Value;
use std::{io::{BufRead,BufReader,Read},path::{Path,PathBuf},process::{Child,ChildStdout,Command,Stdio},sync::mpsc::{self,Receiver},thread::{self,JoinHandle},time::Duration};

#[derive(Clone)]pub struct CameraLogRaster{pub table:Vec<f32>,pub matrix:[[f32;3];3],pub native:Option<crate::camera_raster::NativeCamera>}
#[derive(Clone)]pub struct Source {pub camera_log:Option<CameraLogRaster>,pub path:PathBuf,pub index:Index,pub w:usize,pub h:usize,original_w:usize,original_h:usize,pub transfer:Transfer,pub color_authority:ColorReceipt,pub audio_aligned:bool,pub hash:String,pub allow_seek:bool,pub hdr_signal:Option<crate::hdr_pipeline::Signal>,hdr_filter:Option<String>,pub provider:Kind,pub(crate) d3d11:bool,pub(crate) hardware_eligible:bool,pub(crate) hevc_eligible:bool}
#[derive(Clone,Debug,serde::Serialize)]pub struct ColorReceipt{pub source_sha256:String,pub original_tags:Value,pub raster:douno_color::authority::RasterDomain,pub route:&'static str,pub assumption_allowed:bool}
impl ColorReceipt{fn new(id:&str,tags:Value,raster:douno_color::authority::RasterDomain,route:&'static str,assume:bool)->Self{Self{source_sha256:id.into(),original_tags:tags,raster,route,assumption_allowed:assume}}}
fn integer(v:&Value)->Option<i64>{v.as_i64().or_else(||v.as_str()?.parse().ok())}
fn time(v:&Value)->Option<(i128,i128)>{let(n,d)=v["time_base"].as_str()?.split_once('/')?;let n=n.parse::<i128>().ok()?;let d=d.parse::<i128>().ok()?;if n<=0||d<=0||n>1_000_000_000||d>1_000_000_000{return None}Some((n.checked_mul(integer(&v["start_pts"])? as i128)?,d))}
fn aligned(n:i128,d:i128,vn:i128,vd:i128)->bool{n.checked_mul(vd).and_then(|a|vn.checked_mul(d).and_then(|b|a.checked_sub(b))).and_then(|x|x.checked_abs()).and_then(|x|x.checked_mul(SR as i128)).zip(d.checked_mul(vd)).is_some_and(|(a,b)|a<=b)}
pub(crate) fn audio_origin_matches(index:&Index,audio:&Value)->bool{
    let Some(&first)=index.pts.first() else{return false};
    if index.num==0||index.den==0{return false}
    time(audio).is_some_and(|(n,d)|aligned(n,d,first as i128*index.num as i128,index.den as i128))
}
fn primaries_direct(v:&Value)->bool{v["color_primaries"]=="bt709"&&v["color_space"]=="bt709"&&v["color_transfer"]=="bt709"}
impl Source {
 pub fn inspect(a:&Asset,assume:bool,preview_side:Option<u32>)->Result<Self>{Self::inspect_mode(a,assume,preview_side,false)}
 pub(crate) fn inspect_mode(a:&Asset,assume:bool,preview_side:Option<u32>,hdr:bool)->Result<Self>{Self::inspect_mode_camera(a,assume,preview_side,hdr,None,None)}
 pub(crate) fn inspect_mode_camera(a:&Asset,assume:bool,preview_side:Option<u32>,hdr:bool,camera:Option<douno_color::craft_full::ColorSpace>,raw:Option<&crate::camera_raster::RawSpec>)->Result<Self>{
  if camera.is_some()&&raw.is_some(){return Err("Conflicting camera interpretations".into())}if (camera.is_some()||raw.is_some())&&(!hdr||preview_side.is_some()){return Err("Camera Log file admission requires original HDR compositor".into())}
  if douno_media_io::hash(&a.path)?!=a.id{return Err("source hash changed".into())}
  if !hdr&&assume&&douno_media_io::native::is_y4m(&a.path)&&provider::native_header(&a.path).is_ok(){
   if a.map.has_audio{return Err("Y4M cannot contain audio".into())}let(index,w,h)=provider::inspect(&a.path)?;
   if w>7680||h>7680{return Err("Native source dimensions unsupported".into())}
   let side=preview_side.map(|x|x as usize).unwrap_or(w.max(h)).min(w.max(h));let sw=(w*side/w.max(h)).max(1);let sh=(h*side/w.max(h)).max(1);
   return Ok(Self{camera_log:None,path:a.path.clone(),index,w:sw,h:sh,original_w:w,original_h:h,transfer:Transfer::Bt709,color_authority:ColorReceipt::new(&a.id,serde_json::json!({"provider":"native_y4m"}),douno_color::authority::RasterDomain::Legacy709Scene,"native_y4m",assume),audio_aligned:true,hash:a.id.clone(),allow_seek:true,hdr_signal:None,hdr_filter:None,provider:Kind::NativeY4m,d3d11:false,hardware_eligible:false,hevc_eligible:false})
  }
  let index=if preview_side.is_some()&&!hdr{douno_media_io::temporal_index::inspect(&a.path,&a.id,&||false)?}else{douno_media_io::vfr::inspect(&a.path)?};
  let o=douno_media_io::checked(Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into())).args(["-v","error","-show_streams","-of","json"]).arg(&a.path))?;let j:Value=serde_json::from_slice(&o.stdout)?;let ss=j["streams"].as_array().ok_or("missing streams")?;let v=ss.iter().find(|v|v["codec_type"]=="video").ok_or("missing video")?;
  let w=v["width"].as_u64().ok_or("missing width")?;let h=v["height"].as_u64().ok_or("missing height")?;if w==0||h==0||w>7680||h>7680{return Err("unsupported source dimensions".into())}
  if !matches!(v["sample_aspect_ratio"].as_str(),None|Some("1:1")|Some("0:1")|Some("N/A")){return Err("non-square sample aspect ratio requires explicit conform before exact rendering".into())}
  if v["tags"]["rotate"].as_str().is_some_and(|s|s!="0")||v["side_data_list"].as_array().is_some_and(|a|a.iter().any(|s|s["side_data_type"].as_str()==Some("Display Matrix"))){return Err("display matrix or rotation requires explicit conform".into())}
  if !matches!(v["field_order"].as_str(),None|Some("progressive")|Some("unknown")){return Err("interlaced video requires explicit conform".into())}
  let camera_log=if let Some(s)=camera{Some(camera_log_raster(s,v)?)}else if let Some(s)=raw{if v["pix_fmt"]!=s.format(){return Err("Bayer pixel format differs from declared pattern".into())}Some(CameraLogRaster{table:vec![],matrix:s.matrix()?,native:Some(crate::camera_raster::NativeCamera::Raw(s.clone()))})}else{None};
   let hdr_signal=if hdr&&camera_log.is_none(){Some(crate::hdr_pipeline::signal(v)?)}else{None};
  let mut hdr_filter=if let Some(c)=&camera_log{Some(format!("showinfo,format={}",c.native.as_ref().map_or("rgba64le",|n|n.format())))}else{hdr_signal.map(|s|crate::hdr_pipeline::input_filter(s,v["color_range"]=="pc"))};
  let side=preview_side.map(|x|x as u64).unwrap_or(w.max(h)).min(w.max(h));let sw=(w*side/w.max(h)).max(1);let sh=(h*side/w.max(h)).max(1);
  let transfer=if hdr{Transfer::Bt709}else{
  let unknown=|s:&str|matches!(s,"unknown"|"unspecified"|"reserved");
  let prim=v["color_primaries"].as_str().unwrap_or("unknown");let matrix=v["color_space"].as_str().unwrap_or("unknown");let t=v["color_transfer"].as_str().unwrap_or("unknown");
  // Direct SDR 601 normalization, with the original PTS/geometry observed BEFORE the conversion.
  // Do not convert alpha-bearing or ambiguous signals through a YUV-only filter.
  let pix=v["pix_fmt"].as_str().unwrap_or("");
  let standard601=matches!((prim,matrix),("smpte170m","smpte170m")|("bt470bg","bt470bg"))&&matches!(t,"bt709"|"smpte170m"|"gamma28")&&matches!(v["color_range"].as_str(),Some("tv"|"pc"))&&(pix.starts_with("yuv")&&!pix.starts_with("yuva"));
  if standard601{
    hdr_filter=Some(format!("showinfo,colorspace=all=bt709:format=yuv444p10,{}",douno_media_io::opaque709_rgba64_filter(sw as usize,sh as usize)));Transfer::Bt709
  }else{
   if !(prim=="bt709"||(assume&&unknown(prim))){return Err(format!("unsupported color_primaries={prim}; conform source to SDR Rec.709 first").into())}
   if !(matrix=="bt709"||matrix=="gbr"||(assume&&unknown(matrix))){return Err(format!("unsupported color_space={matrix}; conform source to SDR Rec.709 first").into())}
   if t=="bt709"||(assume&&unknown(t)){Transfer::Bt709}else if t=="iec61966-2-1"{Transfer::Srgb}else{return Err(format!("unsupported color transfer {t}").into())}
  }};
  // Only opaque YUV families: preserve existing RGBA/alpha and HDR contracts.
  let pix=v["pix_fmt"].as_str().unwrap_or("");
  if hdr_filter.is_none()&&((pix.starts_with("yuv")&&!pix.starts_with("yuva"))||matches!(pix,"nv12"|"nv21"|"p010le"|"p016le")){
   hdr_filter=Some(format!("showinfo,{}",douno_media_io::opaque709_rgba64_filter(sw as usize,sh as usize)));
  }
  let mut audio_aligned=!a.map.has_audio;if let Some(audio)=ss.iter().find(|s|s["codec_type"]=="audio"){audio_aligned=audio_origin_matches(&index,audio);}
  let raster=if raw.is_some(){douno_color::authority::RasterDomain::CameraRawBayer}else if camera_log.as_ref().is_some_and(|c|c.native.is_some()){douno_color::authority::RasterDomain::CameraLogYuv}else if camera_log.is_some(){douno_color::authority::RasterDomain::CameraLogRgb}else{match hdr_signal{Some(crate::hdr_pipeline::Signal::Sdr709)=>douno_color::authority::RasterDomain::Linear2020Relative,Some(crate::hdr_pipeline::Signal::Pq2020)=>douno_color::authority::RasterDomain::Pq2020,Some(crate::hdr_pipeline::Signal::Hlg2020)=>douno_color::authority::RasterDomain::Hlg2020,None=>douno_color::authority::RasterDomain::legacy(transfer)}};
  let tags=serde_json::json!({"primaries":v["color_primaries"],"matrix":v["color_space"],"transfer":v["color_transfer"],"range":v["color_range"],"pixel_format":v["pix_fmt"],"codec_name":v["codec_name"],"sample_aspect_ratio":v["sample_aspect_ratio"],"field_order":v["field_order"],"bits_per_raw_sample":v["bits_per_raw_sample"],"chroma_location":v["chroma_location"],"side_data":v["side_data_list"]});
  let mut tags=tags;if let Some(s)=camera{tags["explicit_camera_space"]=serde_json::to_value(s)?;}if let Some(s)=raw{tags["explicit_bayer_calibration"]=serde_json::to_value(s)?;}
   let color_authority=ColorReceipt::new(&a.id,tags,raster,if raw.is_some(){"explicit_camera_bayer16"}else if camera_log.as_ref().is_some_and(|c|c.native.is_some()){"explicit_camera_log_planar"}else if camera_log.is_some(){"explicit_camera_log_rgb64"}else{"external_rgba64"},assume);
  Ok(Self{camera_log,path:a.path.clone(),index,w:sw as usize,h:sh as usize,original_w:w as usize,original_h:h as usize,transfer,color_authority,audio_aligned,hash:a.id.clone(),allow_seek:preview_side.is_some(),hdr_signal,hdr_filter,provider:Kind::External,d3d11:false,hardware_eligible:!hdr&&v["codec_name"]=="h264"&&v["pix_fmt"]=="yuv420p"&&primaries_direct(&v),hevc_eligible:!hdr&&v["codec_name"]=="hevc"&&v["pix_fmt"]=="yuv420p"&&primaries_direct(&v)})
 }
 pub fn ordinal(&self,sample:u64)->Result<usize>{let i=&self.index;let origin=i.pts[0]as i128;let scale=i.num as i128*SR as i128;let t=sample as i128*i.den as i128;if (i.end as i128-origin)*scale<=t{return Err("source time outside indexed presentation".into())}Ok(i.pts.partition_point(|&p|(p as i128-origin)*scale<=t).saturating_sub(1))}
 pub(crate) fn original_geometry_within_hardware_budget(&self)->bool{self.original_w<=3840&&self.original_h<=2160}
 pub(crate) fn craft_geometry(&self)->(usize,usize){(self.original_w,self.original_h)}
 pub(crate) fn craft_eligible(&self)->bool{self.hardware_eligible&&!self.d3d11&&self.hdr_signal.is_none()&&self.original_w<=1920&&self.original_h<=1080&&self.path.extension().and_then(|x|x.to_str()).is_some_and(|x|x.eq_ignore_ascii_case("mp4")||x.eq_ignore_ascii_case("mov"))}
 pub fn bytes(&self)->usize{self.w*self.h*if self.native_camera().is_some(){16}else{8}}
 fn native_camera(&self)->Option<&crate::camera_raster::NativeCamera>{self.camera_log.as_ref().and_then(|c|c.native.as_ref())}
 fn wire_bytes(&self)->usize{self.native_camera().map_or(self.bytes(),|c|c.wire_bytes(self.w,self.h))}
 pub fn working_bytes(&self)->u64{self.bytes()as u64+if self.native_camera().is_some(){self.wire_bytes()as u64}else{0}+if self.provider==Kind::NativeY4m{self.original_w as u64*self.original_h as u64*3/2+self.index.pts.len()as u64*8}else{0}}
}
#[derive(Debug)]enum Event{Base(String),Pts(i64,usize,usize,bool)}
struct Guard(Child);impl Drop for Guard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
struct ExternalDecoder{child:Guard,stdout:Option<ChildStdout>,events:Receiver<Event>,logger:Option<JoinHandle<()>>,next:usize,loaded:Option<usize>,base:bool,seek_pending:bool,pub raw:Vec<u8>}
impl ExternalDecoder{
 pub fn start(s:&Source)->Result<Self>{Self::start_at(s,0)}
 pub fn start_at(s:&Source,anchor:usize)->Result<Self>{
  let mut vf=s.hdr_filter.clone().unwrap_or_else(||format!("showinfo,scale={}:{}:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=rgba64le",s.w,s.h));
  let mut cmd=douno_media_io::ffmpeg();cmd.args(["-hide_banner","-loglevel","info","-nostdin","-copyts","-noautorotate","-threads","1"]);if s.d3d11{if !cfg!(windows)||!(s.hardware_eligible||s.hevc_eligible){return Err("D3D11 preview requires Windows SDR H264/HEVC 8-bit source".into())}cmd.args(["-hwaccel","d3d11va","-hwaccel_output_format","d3d11"]);vf=format!("hwdownload,format=nv12,{vf}");}if anchor>0{let ts=s.index.pts[anchor] as i128*s.index.num as i128*1_000_000;let us=ts.div_euclid(s.index.den as i128);if us<0{return Err("negative seek timestamp unsupported".into())}let ss=format!("{}.{:06}",us/1_000_000,us%1_000_000);cmd.args(["-seek_timestamp","1","-noaccurate_seek","-ss",&ss]);}let mut child=Guard(cmd.arg("-i").arg(&s.path).args(["-map","0:v:0","-an","-sn","-dn","-filter_threads","1","-vf",&vf,"-fps_mode","passthrough","-threads","1","-f","rawvideo","pipe:1"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?);
  let stdout=child.0.stdout.take().ok_or("decoder stdout unavailable")?;let stderr=child.0.stderr.take().ok_or("decoder stderr unavailable")?;let(tx,rx)=mpsc::sync_channel(32);let logger=thread::spawn(move||{for l in BufReader::new(stderr).lines(){let Ok(l)=l else{break};if !l.contains("Parsed_showinfo"){continue}if let Some((_,r))=l.split_once("config in time_base: "){let base=r.split(',').next().unwrap_or("").trim().to_string();if tx.send(Event::Base(base)).is_err(){break}}else if l.contains(" n:"){if let Some((_,r))=l.split_once("pts:"){if let Some(p)=r.split_whitespace().next().and_then(|s|s.parse::<i64>().ok()){let geom=l.split_once(" s:").and_then(|(_,r)|r.split_whitespace().next()).and_then(|v|v.split_once('x')).and_then(|(w,h)|Some((w.parse::<usize>().ok()?,h.parse::<usize>().ok()?)));let(w,h)=geom.unwrap_or((0,0));let sar=l.split_once(" sar:").and_then(|(_,r)|r.split_whitespace().next()).unwrap_or("");let progressive=l.contains(" i:P ")&&matches!(sar,"1/1"|"0/1");if tx.send(Event::Pts(p,w,h,progressive)).is_err(){break}}}}}});
  Ok(Self{child,stdout:Some(stdout),events:rx,logger:Some(logger),next:0,loaded:None,base:false,seek_pending:anchor>0,raw:vec![0;s.wire_bytes()]})
 }
 fn load_observed(&mut self,s:&Source,target:usize,cancel:&dyn Fn()->bool,observe:&mut dyn FnMut(usize,&[u8]))->Result<()> {if self.loaded==Some(target){return Ok(())}if target<self.next{return Err("backward request requires a new decoder".into())}while self.next<=target{if cancel(){return Err("frame request cancelled".into())}self.stdout.as_mut().ok_or("decoder closed")?.read_exact(&mut self.raw)?;loop{match self.events.recv_timeout(Duration::from_secs(10))?{Event::Base(b)=>{if b!=format!("{}/{}",s.index.num,s.index.den){return Err("decoder time base differs from probe".into())}self.base=true;},Event::Pts(p,w,h,progressive)=>{if self.seek_pending{self.next=s.index.pts.binary_search(&p).map_err(|_|"seek returned unindexed PTS")?;self.seek_pending=false;if self.next>target{return Err("seek landed after target".into())}}if !self.base||s.index.pts.get(self.next).copied()!=Some(p){return Err("decoder presentation timestamp mismatch".into())}if w!=s.original_w||h!=s.original_h||!progressive{return Err("decoder geometry, SAR or field order changed or unsupported".into())}break}}}observe(self.next,&self.raw);self.loaded=Some(self.next);self.next+=1;}Ok(())}
 pub fn backward(&self,target:usize)->bool{self.loaded!=Some(target)&&target<self.next}
}
impl Drop for ExternalDecoder{fn drop(&mut self){
 // Close raw output FIRST: a child behind a Windows shim may otherwise keep the
 // pipe open and block while the logger is joined. The bounded logger sender is
 // released when the receiver is dropped, even if FFmpeg has not closed stderr.
 drop(self.stdout.take());let _=self.child.0.kill();let _=self.child.0.wait();
 if let Some(j)=self.logger.take(){if j.is_finished(){let _=j.join();}}
}}
/// Same decoded frame contract, selectable provider. Native random access does not spawn a child.
enum DecodeInner{Native(NativeReader),External(ExternalDecoder)}
pub struct Decoder{inner:DecodeInner,pub raw:Vec<u8>,next:usize,loaded:Option<usize>}
impl Decoder{
 pub fn start(s:&Source)->Result<Self>{Self::start_at(s,0)}
 pub fn start_at(s:&Source,anchor:usize)->Result<Self>{
  let inner=if s.provider==Kind::NativeY4m{DecodeInner::Native(NativeReader::open(&s.path)?)}else{DecodeInner::External(ExternalDecoder::start_at(s,anchor)?)};
  Ok(Self{inner,raw:Vec::new(),next:0,loaded:None})
 }
 pub fn load(&mut self,s:&Source,target:usize,cancel:&dyn Fn()->bool)->Result<()>{self.load_observed(s,target,cancel,&mut |_,_|{})}
 fn load_observed(&mut self,s:&Source,target:usize,cancel:&dyn Fn()->bool,observe:&mut dyn FnMut(usize,&[u8]))->Result<()>{
  if target>=s.index.pts.len(){return Err("Decoder ordinal outside index".into())}
  if self.loaded==Some(target){return Ok(())}self.loaded=None;
  match &mut self.inner{
   DecodeInner::Native(d)=>d.read(target,s.w,s.h,&mut self.raw,cancel)?,
   DecodeInner::External(d) if s.native_camera().is_some()=>{d.raw.resize(s.wire_bytes(),0);d.load_observed(s,target,cancel,&mut |_,_|{})?;s.native_camera().unwrap().decode(&d.raw,s.w,s.h,&mut self.raw)?;observe(target,&self.raw);}
   DecodeInner::External(d)=>{std::mem::swap(&mut self.raw,&mut d.raw);d.raw.resize(s.bytes(),0);let result=d.load_observed(s,target,cancel,observe);std::mem::swap(&mut self.raw,&mut d.raw);result?;}
  }
  self.loaded=Some(target);self.next=target+1;Ok(())
 }
 pub fn backward(&self,target:usize)->bool{match &self.inner{DecodeInner::Native(_)=>false,DecodeInner::External(d)=>d.backward(target)}}
}
pub fn aligned_audio_only(path:&Path)->Result<bool>{let o=douno_media_io::checked(Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into())).args(["-v","error","-show_streams","-of","json"]).arg(path))?;let j:Value=serde_json::from_slice(&o.stdout)?;let streams=j["streams"].as_array().ok_or("missing streams")?;let v=streams.iter().find(|s|s["codec_type"]=="video").ok_or("no video")?;let a=streams.iter().find(|s|s["codec_type"]=="audio").ok_or("no audio")?;if let(Some((n,d)),Some((vn,vd)))=(time(a),time(v)){Ok(aligned(n,d,vn,vd))}else{Ok(false)}}

/// Reopen at an earlier indexed keyframe for distant or backward access; retry sequentially if the seek contract fails.
pub fn load_at(decoders:&mut std::collections::BTreeMap<u64,Decoder>,id:u64,s:&Source,target:usize,opens:&mut u64,cancel:&dyn Fn()->bool)->Result<()>{load_at_observed(decoders,id,s,target,opens,cancel,&mut |_,_|{})}
/// Observe only validated PTS/geometry samples actually decoded; no disposable-frame assumptions.
pub(crate) fn load_at_observed(decoders:&mut std::collections::BTreeMap<u64,Decoder>,id:u64,s:&Source,target:usize,opens:&mut u64,cancel:&dyn Fn()->bool,observe:&mut dyn FnMut(usize,&[u8]))->Result<()>{let i=s.index.key_ordinals.partition_point(|&k|k<=target);let anchor=if s.allow_seek&&i>0{s.index.key_ordinals[i-1]}else{0};let reopen=decoders.get(&id).is_none_or(|d|s.provider!=Kind::NativeY4m&&(d.backward(target)||anchor>d.next.saturating_add(120)));if reopen{decoders.remove(&id);let start=Decoder::start_at(s,anchor).or_else(|_|Decoder::start(s))?;decoders.insert(id,start);*opens+=1;}let r=decoders.get_mut(&id).unwrap().load_observed(s,target,cancel,observe);if r.is_err()&&!cancel()&&s.provider!=Kind::NativeY4m{decoders.remove(&id);decoders.insert(id,Decoder::start(s)?);*opens+=1;decoders.get_mut(&id).unwrap().load_observed(s,target,cancel,observe)}else{r}}

fn camera_log_raster(space:douno_color::craft_full::ColorSpace,v:&Value)->Result<CameraLogRaster>{
 use douno_color::craft_full::{Gamut,Range,spaces::{gamut_matrix,to_f32},transform::decode_channel};
 if v["pix_fmt"].as_str().is_some_and(|p|p.starts_with("yuv")){let native=crate::camera_raster::NativeCamera::from_yuv(space,v)?;return Ok(CameraLogRaster{table:vec![],matrix:to_f32(&gamut_matrix(space.gamut(),Gamut::Bt2020)),native:Some(native)})}if !space.is_log()||v["color_range"]!="pc"||v["color_space"]!="gbr"||!matches!(v["pix_fmt"].as_str(),Some("gbrp10le"|"gbrp12le"|"gbrp16le"|"rgb48le")){return Err("Camera Log requires explicit full-range opaque high-depth RGB; YUV/RAW need separate adapters".into())}
 let table=(0..=65535).map(|i|decode_channel(i as f64/65535.,space.curve(),Range::Full)as f32).collect::<Vec<_>>();
 if table.iter().any(|v|!v.is_finite()){return Err("Camera Log table overflow".into())}
 Ok(CameraLogRaster{table,matrix:to_f32(&gamut_matrix(space.gamut(),Gamut::Bt2020)),native:None})
}
#[cfg(test)]mod camera_log_tests{use super::*;use douno_color::craft_full::ColorSpace;
 #[test]fn declared_rgb_admission(){let tags=serde_json::json!({"color_range":"pc","color_space":"gbr","pix_fmt":"gbrp10le"});let p=camera_log_raster(ColorSpace::SLog3SGamut3,&tags).unwrap();assert!(p.table[0]<0.&&p.table[65535]>1.);let mut wrong=tags;wrong["pix_fmt"]=serde_json::json!("yuv420p10le");assert!(camera_log_raster(ColorSpace::SLog3SGamut3,&wrong).is_err());}
}
