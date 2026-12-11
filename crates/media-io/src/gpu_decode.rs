//! Bounded real-device admission for original SDR preview. No hardware claim from
//! ffmpeg -hwaccels alone. Explicit d3d11 surface + hwdownload is mandatory.
use douno_core::Result;
use serde::Serialize;
use std::path::Path;
#[derive(Clone,Debug,Serialize)]
pub struct Admission{pub source:String,pub reason:String,pub selected:bool,pub quality_pass:bool,pub frames:usize,pub cpu_us:Option<u64>,pub hardware_us:Option<u64>,pub max_delta:Option<u16>,pub mean_delta:Option<f64>}
impl Admission{pub fn skipped(id:&str,reason:&str)->Self{Self{source:id.into(),reason:reason.into(),selected:false,quality_pass:false,frames:0,cpu_us:None,hardware_us:None,max_delta:None,mean_delta:None}}}
fn sample(path:&Path,w:u32,h:u32,n:usize,gpu:bool,cancel:&dyn Fn()->bool)->Result<(Vec<u8>,u64)>{
 let bytes=(w as usize).checked_mul(h as usize).and_then(|v|v.checked_mul(8)).and_then(|v|v.checked_mul(n)).ok_or("GPU sample size overflow")?;
 if bytes>32*1024*1024{return Err("GPU sample exceeds budget".into())}
 let mut cmd=crate::ffmpeg();cmd.args(["-hide_banner","-loglevel","error","-nostdin","-copyts","-noautorotate","-threads","1"]);
 if gpu{cmd.args(["-hwaccel","d3d11va","-hwaccel_output_format","d3d11"]);}
 let vf=format!("{}scale={w}:{h}:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=rgba64le",if gpu{"hwdownload,format=nv12,"}else{""});
 cmd.arg("-i").arg(path).args(["-map","0:v:0","-an","-sn","-dn","-filter_threads","1","-vf",&vf,"-fps_mode","passthrough","-frames:v",&n.to_string(),"-threads","1","-f","rawvideo","pipe:1"]);
 let(data,us)=crate::craft_channel::run_bounded(&mut cmd,bytes,cancel)?;
 if data.len()!=bytes{return Err("GPU admission sample length mismatch".into())}Ok((data,us))
}
fn compare(a:&[u8],b:&[u8])->Result<(u16,f64,bool)>{
 if a.is_empty()||a.len()!=b.len()||a.len()%8!=0{return Err("invalid paired RGBA64 sample".into())}
 let(mut max,mut sum,mut opaque)=(0u16,0u64,true);
 for (a,b) in a.chunks_exact(8).zip(b.chunks_exact(8)){
  for c in 0..3{let i=c*2;let d=u16::from_le_bytes([a[i],a[i+1]]).abs_diff(u16::from_le_bytes([b[i],b[i+1]]));max=max.max(d);sum+=u64::from(d);}
  opaque&=a[6..8]==[255,255]&&b[6..8]==[255,255];
 }
 Ok((max,sum as f64/(a.len()/8*3)as f64,opaque))
}
/// Compare same output size and precision. Startup/transfer timings are diagnostic
/// only; full sustained playback is a separate acceptance gate.
pub fn qualify(path:&Path,sha:&str,id:&str,w:u32,h:u32,n:usize,cancel:&dyn Fn()->bool)->Result<Admission>{
 if cancel(){return Err("GPU admission cancelled".into())}
 if !cfg!(windows){return Ok(Admission::skipped(id,"not_windows"))}
 if !(1..=3).contains(&n)||w==0||h==0||w.max(h)>1280{return Err("invalid GPU admission geometry".into())}
 let lease=crate::verified_lease::VerifiedMediaLease::open(path,sha,cancel)?;
 let(cpu,cpu_us)=sample(path,w,h,n,false,cancel)?;
 let mut a=Admission::skipped(id,"hardware_probe_failed");a.cpu_us=Some(cpu_us);a.frames=n;
 match sample(path,w,h,n,true,cancel){
  Ok((gpu,gpu_us))=>{let(max,mean,opaque)=compare(&cpu,&gpu)?;a.hardware_us=Some(gpu_us);a.max_delta=Some(max);a.mean_delta=Some(mean);a.quality_pass=opaque&&max<=2048&&mean<=256.0;a.reason=if a.quality_pass{"quality_pass"}else{"pixel_contract_failed"}.into();}
  Err(e)=>{if cancel(){return Err(e)}a.reason=format!("hardware_probe_failed: {e}");}
 }
 lease.verify(cancel)?;Ok(a)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn quality_metric_and_alpha(){let a=[0,0,0,0,0,0,255,255];let b=[0,1,0,0,0,0,255,255];let(m,d,o)=compare(&a,&b).unwrap();assert_eq!(m,256);assert_eq!(d,256.0/3.0);assert!(o);let mut b=b;b[7]=0;assert!(!compare(&a,&b).unwrap().2);assert!(compare(&a,&b[..7]).is_err());}
 #[test]fn unsupported_platform_is_explicit(){if !cfg!(windows){let a=qualify(Path::new("nonexistent"),"sha","id",64,48,1,&||false).unwrap();assert_eq!(a.reason,"not_windows");assert!(!a.selected);}}
}
