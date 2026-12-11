//! Opt-in native ingestion experiment, not the production Studio source provider.
//! Usage: cargo run --example native_ingest_r12 -- HELPER SOURCE SHA256 NEW_PLAN TARGET...
use douno_core::Result;
use douno_media_io::{craft_channel::{run_bounded,MediaChildExit},verified_lease::VerifiedMediaLease,vfr::Index};
use douno_color::authority::{Signal,Matrix,Range,Layout,Alpha,Intent,Chroma,Route};
use douno_color::craft_full::ColorSpace;
use serde_json::{Value,json};
use std::{path::{Path,PathBuf},io::Write,process::Command};
#[path="r13/client.rs"] mod unified_client;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]struct Request{ordinal:usize,seek:bool,pts:i64}
fn ticks(i:&Index,p:i64)->Result<i64>{
 let n=i128::from(p)*i128::from(i.num)*10_000_000;
 let den=i128::from(i.den);if den==0||n<0{return Err("negative/invalid MF timestamp origin; explicit conform required".into())}
 Ok(i64::try_from((n+den/2)/den)?)
}
fn plan(i:&Index,targets:&[usize],seek:bool)->Result<Vec<Request>>{
 i.validate()?;if targets.is_empty()||targets.len()>600{return Err("invalid target count".into())}
 let times:Vec<_>=i.pts.iter().map(|&p|ticks(i,p)).collect::<Result<_>>()?;
 if times.windows(2).any(|p|p[1]-p[0]<=2){return Err("PTS collide at MF clock precision".into())}
 let mut out=vec![Request{ordinal:0,seek:false,pts:times[0]}];let mut current=0;
 for &target in targets{
  if target>=times.len(){return Err("target outside presentation index".into())}
  if target==current{continue}
  if target<current||seek&&target-current>120{
   let anchor=if seek{i.key_ordinals.iter().rev().copied().find(|&k|k<=target).unwrap_or(0)}else{0};
   if out.len()>=600{return Err("decode request exceeds 600 frame budget".into())}
   out.push(Request{ordinal:anchor,seek:true,pts:times[anchor]});current=anchor;
  }
  if target-current>600-out.len(){return Err("decode request exceeds 600 frame budget".into())}
  for ordinal in current+1..=target{out.push(Request{ordinal,seek:false,pts:times[ordinal]});}
  current=target;
 }
 Ok(out)
}
fn signal(index:&Index,t:&Value)->Result<(Signal,u32,bool)>{
 let bits=match t["pix_fmt"].as_str(){Some("yuv420p")=>8,Some("yuv420p10le")=>10,_=>return Err("unsupported native 4:2:0 depth".into())};
 if !matches!((t["codec_name"].as_str(),bits),(Some("h264"|"hevc"),8)|(Some("hevc"),10)){return Err("unsupported codec/depth".into())}
 let (matrix,intent,mode)=match(index.primaries.as_str(),index.transfer.as_str(),index.matrix.as_str()){
 ("bt709","bt709","bt709")=>(Matrix::Bt709,Intent::Legacy709Scene,0),
 ("bt2020","smpte2084","bt2020nc") if bits==10=>(Matrix::Bt2020Ncl,Intent::Managed(ColorSpace::Rec2100Pq),1),
 ("bt2020","arib-std-b67","bt2020nc") if bits==10=>(Matrix::Bt2020Ncl,Intent::Managed(ColorSpace::Rec2100Hlg),2),
 _=>return Err("Color Authority: ambiguous/unsupported input signal".into())};
 let range=match index.range.as_str(){"tv"=>Range::Limited,"pc"=>Range::Full,_=>return Err("explicit range required".into())};
 let chroma=match t["chroma_location"].as_str(){Some("center")=>Chroma::Center,Some("left")=>Chroma::CoSited,_=>return Err("explicit supported chroma location required".into())};
 for (key,expected) in [("color_primaries",&index.primaries),("color_transfer",&index.transfer),("color_space",&index.matrix),("color_range",&index.range)]{
  if t[key].as_str()!=Some(expected.as_str()){return Err("inconsistent independent color tags".into())}
 }
 if t["sample_aspect_ratio"].as_str()!=Some("1:1")||t["field_order"].as_str()!=Some("progressive")||
 t["side_data_list"].as_array().is_some_and(|a|a.iter().any(|s|s["side_data_type"]=="Display Matrix")){return Err("explicit conform required for SAR/field order/rotation".into())}
 let s=Signal{matrix,range,layout:Layout::Yuv420,bits,alpha:Alpha::Opaque,intent,chroma:Some(chroma),peak_nits:None,route:Route::NativeHighDepth};
 s.validate().map_err(|e|->Box<dyn std::error::Error+Send+Sync>{e.into()})?;
 Ok((s,mode,range==Range::Full))
}
struct PlanFile(PathBuf);impl Drop for PlanFile{fn drop(&mut self){let _=std::fs::remove_file(&self.0);}}
fn run(helper:&Path,source:&Path,plan_path:&Path,requests:&[Request],mode:u32,full:bool,bits:u8,reference:bool,w:u64,h:u64,cancel:&dyn Fn()->bool)->Result<Vec<Value>>{
 let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(plan_path)?;
 let _guard=PlanFile(plan_path.to_owned());
 writeln!(f,"R12P2 {} {} {} {}",mode,u8::from(full),requests.len(),u8::from(reference))?;
 for q in requests{writeln!(f,"{} {} {}",q.ordinal,u8::from(q.seek),q.pts)?;}
 f.sync_all()?;drop(f);
 let format=if bits==10{"p010"}else{"nv12"};
 let expected_bytes=w.checked_mul(h).and_then(|n|n.checked_mul(if bits==10{6}else{3})).ok_or("plane size overflow")?/2;
 if w<2||h<2||w>3840||h>2160||w%2!=0||h%2!=0{return Err("native geometry outside budget".into())}
 let mut reference_path=plan_path.as_os_str().to_owned();reference_path.push(".yuv");
 let reference_path=PathBuf::from(reference_path);
 let _reference_guard=if reference{
  if requests.len()>8{return Err("reference qualification limited to 8 decoded frames".into())}
  let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&reference_path)?;
  let guard=PlanFile(reference_path);
  for q in requests{
   let filter=format!("select=eq(n\\,{})",q.ordinal);
   let (data,_)=run_bounded(douno_media_io::ffmpeg().args(["-v","error","-nostdin","-protocol_whitelist","file,pipe","-noautorotate","-threads","1","-i"]).arg(source).args(["-map","0:v:0","-an","-sn","-dn","-filter_threads","1","-vf",&filter,"-fps_mode","passthrough","-frames:v","1","-pix_fmt",if bits==10{"p010le"}else{"nv12"},"-threads","1","-f","rawvideo","pipe:1"]),usize::try_from(expected_bytes)?,cancel).map_err(|e|format!("independent CPU reference failed: {e}"))?;
   if data.len()as u64!=expected_bytes{return Err("independent raw plane length mismatch".into())}
   file.write_all(&data)?;
  }
  file.sync_all()?;drop(file);Some(guard)
 }else{None};
 let (raw,_)=run_bounded(Command::new(helper).arg("--plan").arg(source).arg(format).arg(plan_path),2*1024*1024,cancel)?;
 let text=std::str::from_utf8(&raw)?;
 let rows:Vec<Value>=text.lines().map(serde_json::from_str).collect::<std::result::Result<_,_>>()?;
 verify(&rows,requests,format,bits,if reference{expected_bytes}else{0})?;
 Ok(rows)
}
fn verify(rows:&[Value],requests:&[Request],format:&str,bits:u8,reference_bytes:u64)->Result<()>{
 if rows.len()!=requests.len()+2||rows[0]["kind"]!="header"||rows[0]["format"]!=format||rows[0]["physical"]!="NOT_MEASURED"{return Err("native response header/count mismatch".into())}
 let last=rows.last().unwrap();
 if last["kind"]!="complete"||last["frames"].as_u64()!=Some(requests.len()as u64)||last["physical"]!="NOT_MEASURED"||last["surface_contract"]!="passed"{return Err("incomplete native receipt".into())}
 let max=(1u64<<bits)-1;
 for (v,q) in rows[1..rows.len()-1].iter().zip(requests){
  if v["kind"]!="frame"||v["ordinal"].as_u64()!=Some(q.ordinal as u64)||!v["pts_100ns"].as_i64().is_some_and(|p|p.abs_diff(q.pts)<=1)||
   v["gpu_copies"]!=1||v["pixel_readback_bytes"].as_u64()!=Some(reference_bytes)||(reference_bytes>0&&v["reference_plane_exact"]!=true)||(reference_bytes==0&&!v["reference_plane_exact"].is_null())||v["audit_readback_bytes"]!=32||v["resident_pq10"]!=true{return Err("native frame receipt mismatch".into())}
  let a=v["yuv_audit"].as_array().ok_or("missing YUV plane evidence")?;
  if a.len()!=8||a[0]!=0||a.iter().any(|x|x.as_u64().is_none_or(|n|n>max))||a[3].as_u64().unwrap()>3||[(1,2),(4,5),(6,7)].iter().any(|&(x,y)|a[x].as_u64()>a[y].as_u64()){return Err("invalid native plane evidence".into())}
 }
 Ok(())
}
fn valid_geometry(w:u64,h:u64)->bool{w>=2&&h>=2&&w<=3840&&h<=2160&&w%2==0&&h%2==0}
fn exit_code(e:&(dyn std::error::Error+Send+Sync+'static))->Option<i32>{e.downcast_ref::<MediaChildExit>().and_then(|x|x.code)}
fn percentile(v:&mut [u64],p:usize)->Option<u64>{if v.is_empty(){return None}v.sort_unstable();Some(v[(v.len()*p).div_ceil(100).saturating_sub(1)])}
fn telemetry(rows:&[Value])->Result<Value>{
 let freq=rows[0]["qpc_frequency"].as_u64().filter(|&x|x>0).ok_or("missing QPC frequency")?;
 let mut summary=json!({"scope":"host request/compose timing, not physical display","physical":"NOT_MEASURED"});
 let frames=&rows[1..rows.len()-1];
 for key in ["read_qpc_ticks","compose_qpc_ticks","request_qpc_ticks"]{
  let mut ticks=frames.iter().map(|r|r[key].as_u64().ok_or("missing timing")).collect::<std::result::Result<Vec<_>,_>>()?;
  let p50=percentile(&mut ticks,50).unwrap();let p99=percentile(&mut ticks,99).unwrap();
  summary[key]=json!({"p50_ms":p50 as f64*1000./freq as f64,"p99_ms":p99 as f64*1000./freq as f64});
 }
 let session=rows.last().unwrap()["session_qpc_ticks"].as_u64().filter(|&x|x>0).ok_or("missing session duration")?;
 summary["decoded_requests_per_second"]=json!(frames.len()as f64*freq as f64/session as f64);
 summary["peak_sampled_dxgi_local_usage_bytes"]=json!(frames.iter().filter_map(|r|r["local_usage_bytes"].as_u64()).max());
 summary["min_sampled_dxgi_local_budget_bytes"]=json!(frames.iter().filter_map(|r|r["local_budget_bytes"].as_u64()).min());
 Ok(summary)
}
// Compatibility fallback is an actual CPU decode/PTS/hash diagnostic, NOT
// a native PQ10 frame and NOT a claim of identical composition or playback.
fn cpu_receipt(source:&Path,index:&Index,targets:&[usize],bits:u8,w:u64,h:u64,cancel:&dyn Fn()->bool)->Result<Value>{
 let last=*targets.iter().max().ok_or("empty targets")?;
 if last>=index.pts.len()||last>=600{return Err("CPU fallback frame limit".into())}
 let count=last+1;
 let expected_size=w.checked_mul(h).and_then(|n|n.checked_mul(if bits==10{6}else{3})).ok_or("plane size overflow")?/2;
 let timebase=format!("{}/{}",index.num,index.den);
 let (data,us)=run_bounded(douno_media_io::ffmpeg().args(["-v","error","-nostdin","-protocol_whitelist","file,pipe","-copyts","-noautorotate","-hwaccel","none","-threads","1","-i"]).arg(source).args(["-map","0:v:0","-an","-sn","-dn","-fps_mode","passthrough","-enc_time_base",&timebase,"-frames:v",&count.to_string(),"-pix_fmt",if bits==10{"p010le"}else{"nv12"},"-threads","1","-f","framehash","-hash","sha256","pipe:1"]),256*1024,cancel)?;
 let text=std::str::from_utf8(&data)?;
 let tb=text.lines().find_map(|l|l.strip_prefix("#tb 0: ")).ok_or("CPU reference timebase unavailable")?;
 let (n,d)=tb.trim().split_once('/').ok_or("CPU reference timebase invalid")?;
 let n:i128=n.parse()?;let d:i128=d.parse()?;if n<=0||d<=0||n>u32::MAX as i128||d>u32::MAX as i128{return Err("CPU reference timebase outside bounds".into())}
 let mut receipts=Vec::new();
 for (ordinal,line) in text.lines().filter(|l|!l.starts_with('#')&&!l.trim().is_empty()).enumerate(){
  let p:Vec<_>=line.split(',').map(str::trim).collect();if p.len()!=6||p[0]!="0"||ordinal>=count{return Err("CPU framehash shape".into())}
  let pts:i64=p[2].parse()?;let size:u64=p[4].parse()?;
  if i128::from(pts)*n*i128::from(index.den)!=i128::from(index.pts[ordinal])*i128::from(index.num)*d||size!=expected_size||p[5].len()!=64||!p[5].bytes().all(|c|c.is_ascii_hexdigit()){return Err("CPU fallback frame identity mismatch".into())}
  receipts.push(json!({"ordinal":ordinal,"pts":pts,"timebase":tb,"plane_sha256":p[5],"bytes":size}));
 }
 if receipts.len()!=count{return Err("CPU fallback truncated".into())}
 Ok(json!({"provider":"ffmpeg_cpu_planar_reference","physical":"NOT_MEASURED","native_composition":false,"elapsed_us":us,"decoded_frames":count,"requested":targets.iter().map(|&i|&receipts[i]).collect::<Vec<_>>()}))
}
fn main()->Result<()>{
 let args:Vec<_>=std::env::args_os().skip(1).collect();
 if args.len()<5{return Err("HELPER SOURCE SHA256 NEW_PLAN TARGET... required".into())}
 let helper=Path::new(&args[0]);let source=Path::new(&args[1]).canonicalize()?;
 let sha=args[2].to_str().ok_or("invalid SHA")?;let plan_path=Path::new(&args[3]);
 if sha.len()!=64||!sha.bytes().all(|c|c.is_ascii_hexdigit()){return Err("invalid source hash".into())}
 let mut reference=false;let mut seek=true;let mut adaptive=false;let mut unified=false;let mut show=false;let mut targets=Vec::new();
 for arg in &args[4..]{let v=arg.to_str().ok_or("invalid target")?;match v{"--reference"=>reference=true,"--sequential"=>seek=false,"--adaptive"=>adaptive=true,"--unified"=>unified=true,"--show"=>show=true,_=>targets.push(v.parse::<usize>()?)}}

 let cancel=||false;
 let lease=VerifiedMediaLease::open(&source,sha,&cancel)?;
 if cfg!(windows)&&!lease.uses_share_denial(){return Err("native experiment requires protected Windows source lease".into())}
 let index=douno_media_io::vfr::inspect(&source)?;
 let (raw,_)=run_bounded(Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into())).args(["-v","error","-select_streams","v:0","-show_streams","-of","json"]).arg(&source),2*1024*1024,&cancel)?;
 let v:Value=serde_json::from_slice(&raw)?;let t=v["streams"].as_array().and_then(|s|s.first()).ok_or("missing video metadata")?;
 let (s,mode,full)=signal(&index,t)?;
 let mut requests=plan(&index,&targets,seek)?;
 lease.verify(&cancel)?;
 // Explicitly reject seek landing mismatch. Caller may rerun with a sequential plan;
 // no silent substitution of a nearby frame or FFmpeg fallback.
 let w=t["width"].as_u64().ok_or("source width")?;let h=t["height"].as_u64().ok_or("source height")?;
 if !valid_geometry(w,h){return Err("native geometry outside budget".into())}
 if show&&!unified{return Err("--show requires --unified".into())}
 if unified{
  if reference||adaptive||!cfg!(windows){return Err("unified mode requires Windows, strict native plan and no CPU reference".into())}
  let helper=helper.canonicalize()?;
  let receipt=unified_client::run(&helper,&source,plan_path,&requests,mode,full,s.bits,w,h,show,&cancel)?;
  lease.verify(&cancel)?;
  println!("{}",serde_json::to_string_pretty(&json!({"source_sha256":sha,"lease_protected":true,"color_authority":s,"receipt":receipt}))?);return Ok(())
 }
 let mut attempts=Vec::new();
 if !cfg!(windows){
  if !adaptive||reference{return Err("Windows native provider unavailable".into())}
  let cpu=cpu_receipt(&source,&index,&targets,s.bits,w,h,&cancel)?;lease.verify(&cancel)?;
  println!("{}",json!({"selected":"ffmpeg_cpu_planar_reference","reason":"non_windows","source_sha256":sha,"receipt":cpu}));return Ok(())
 }
 let helper=helper.canonicalize()?;
 let first=run(&helper,&source,plan_path,&requests,mode,full,s.bits,reference,w,h,&cancel);
 let rows=match first{
  Ok(v)=>v,
  Err(e) if adaptive&&seek&&exit_code(e.as_ref())==Some(4)=>{
   attempts.push("seek_rejected_replay_from_origin");lease.verify(&cancel)?;
   requests=plan(&index,&targets,false)?;
   run(&helper,&source,plan_path,&requests,mode,full,s.bits,reference,w,h,&cancel)?
  },
  Err(e) if adaptive&&!reference&&exit_code(e.as_ref())==Some(5)=>{
   lease.verify(&cancel)?;
   let cpu=cpu_receipt(&source,&index,&targets,s.bits,w,h,&cancel)?;lease.verify(&cancel)?;
   println!("{}",json!({"selected":"ffmpeg_cpu_planar_reference","reason":"hardware_capability_unavailable","source_sha256":sha,"receipt":cpu}));return Ok(())
  },
  Err(e)=>return Err(e),
 };
 lease.verify(&cancel)?;
 if rows[0]["width"].as_u64()!=Some(w)||rows[0]["height"].as_u64()!=Some(h)||rows[0]["codec"]!=t["codec_name"]{return Err("native geometry/codec mismatch".into())}
 let metrics=telemetry(&rows)?;
 println!("{}",serde_json::to_string_pretty(&json!({"selected":"native_mf_d3d11_experimental","recovery_attempts":attempts,"telemetry":metrics,"source_sha256":sha,"lease_protected":true,"color_authority":s,"requests":requests.len(),"requested_targets":targets,"physical":"NOT_MEASURED","reference_plane_exact":reference,"scope":"single-source GPU composition diagnostic; reference mode includes full pixel readback, normal mode does not","receipts":rows}))?);
 Ok(())
}
#[cfg(test)]mod tests{
 use super::*;
 fn idx()->Index{Index{version:1,source:String::new(),width:2,height:2,num:1,den:30000,pts:vec![0,1001,2002,4004,5005],key_ordinals:vec![0,3],end:6006,rgb_hash:String::new(),transfer:"smpte2084".into(),primaries:"bt2020".into(),matrix:"bt2020nc".into(),range:"tv".into()}}
 #[test]fn vfr_and_reverse(){let i=idx();let p=plan(&i,&[2,4,3],true).unwrap();assert_eq!(p.iter().map(|x|x.ordinal).collect::<Vec<_>>(),[0,1,2,3,4,3]);assert!(p.last().unwrap().seek);assert_eq!(p[1].pts,333667);assert_eq!(p[3].pts,1334667);assert!(plan(&i,&[5],true).is_err());}
 #[test]fn rejects_ambiguous_clock(){let mut i=idx();i.pts[0]=-1;assert!(plan(&i,&[1],true).is_err());i.pts[0]=0;i.den=u32::MAX;i.pts=vec![0,1];i.key_ordinals=vec![0];assert!(plan(&i,&[1],true).is_err());}
 #[test]fn authority_preserves_depth(){let i=idx();let mut v=json!({"codec_name":"hevc","pix_fmt":"yuv420p10le","chroma_location":"left","color_primaries":"bt2020","color_transfer":"smpte2084","color_space":"bt2020nc","color_range":"tv","sample_aspect_ratio":"1:1","field_order":"progressive"});let(s,m,f)=signal(&i,&v).unwrap();assert_eq!((s.bits,m,f),(10,1,false));v["pix_fmt"]=json!("yuv420p");assert!(signal(&i,&v).is_err());}
 #[test]fn recovery_and_percentiles(){let e=MediaChildExit{code:Some(4)};assert_eq!(exit_code(&e),Some(4));let e=MediaChildExit{code:Some(5)};assert_eq!(exit_code(&e),Some(5));let mut v=[9,1,3,5,7];assert_eq!(percentile(&mut v,50),Some(5));assert_eq!(percentile(&mut v,99),Some(9));assert_eq!(percentile(&mut [],99),None);}
 #[test]fn rejects_wrong_receipt(){let p=[Request{ordinal:0,seek:false,pts:0}];let mut rows=vec![json!({"kind":"header","format":"p010","physical":"NOT_MEASURED"}),json!({"kind":"frame","ordinal":0,"pts_100ns":0,"gpu_copies":1,"pixel_readback_bytes":0,"audit_readback_bytes":32,"resident_pq10":true,"yuv_audit":[0,64,940,3,512,512,512,512]}),json!({"kind":"complete","frames":1,"physical":"NOT_MEASURED","surface_contract":"passed"})];assert!(verify(&rows,&p,"p010",10,0).is_ok());rows[1]["pts_100ns"]=json!(2);assert!(verify(&rows,&p,"p010",10,0).is_err());}
}
