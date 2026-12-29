//! Device admission is exercised through the real Studio monitor. Hosted
//! Windows runners may have no compatible GPU; require hardware only explicitly.
use douno_studio::{self as studio,commands,migration,preview::{Mode,Session},Runner};
use std::{path::{Path,PathBuf},fs,time::{Instant,Duration}};
fn frame(s:&Session,j:&Path,rev:u64,sha:&str,n:u64,mode:Mode)->studio::preview::Frame{
 s.request_sequence(j.to_path_buf(),rev,sha.into(),n,mode);let t=Instant::now();
 loop{if let Some(r)=s.take(){return r.unwrap()}assert!(t.elapsed()<Duration::from_secs(90),"monitor timeout");std::thread::sleep(Duration::from_millis(2));}
}
#[test]
#[ignore="requires generated tagged SDR H264 fixture and ffmpeg; optional physical GPU"]
fn real_adaptive_gpu_monitor(){
 let path=PathBuf::from(std::env::var_os("EDIT_GPU_SOURCE").unwrap());
 let root=std::env::temp_dir().join(format!("edit-gpu-monitor-{}",std::process::id()));fs::create_dir(&root).unwrap();
 struct Guard(PathBuf);impl Drop for Guard{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
 let _guard=Guard(root.clone());
 let v1=root.join("v1.json");let v2=root.join("v2.json");let j=root.join("journal");
 let mut p=studio::plan(&Runner::default(),&[path],"","cine","",false).unwrap();p.profile="test".into();
 fs::write(&v1,serde_json::to_vec(&p).unwrap()).unwrap();migration::migrate(&v1,&v2).unwrap();let status=commands::init(&v2,&j).unwrap();
 // TODO: Audit that the environment access only happens in single-threaded code.
 unsafe { std::env::remove_var("DOUNO_CRAFT_TIMELINE") };unsafe { std::env::remove_var("DOUNO_GPU_DECODE") };
 let baseline=Session::new();let a=frame(&baseline,&j,0,&status.document_sha256,0,Mode::Fast);let a1=frame(&baseline,&j,0,&status.document_sha256,1,Mode::Fast);drop(baseline);
 let require=std::env::var("EDIT_REQUIRE_GPU").as_deref()==Ok("1");
 // TODO: Audit that the environment access only happens in single-threaded code.
 unsafe { std::env::set_var("DOUNO_GPU_DECODE",if require{"strict"}else{"auto"}) };
 let monitor=Session::new();let b=frame(&monitor,&j,0,&status.document_sha256,0,Mode::Fast);let b1=frame(&monitor,&j,0,&status.document_sha256,1,Mode::Fast);
 assert_eq!((a.width,a.height),(b.width,b.height));assert!(!b.hardware_admission.is_empty());
 let selected=b.hardware_admission.iter().any(|x|x.selected);
 if require{assert!(selected,"physical hardware was explicitly required")}
 if selected{assert_eq!(b.backend,"d3d11va_preview");assert_eq!(b1.backend,"d3d11va_preview");for(x,y)in [(&a,&b),(&a1,&b1)]{let mae=x.rgb.iter().zip(&y.rgb).map(|(&a,&b)|f64::from(a.abs_diff(b))).sum::<f64>()/x.rgb.len()as f64;assert!(mae<=3.0,"monitor pixel deviation {mae}");}}
 else{assert_eq!(a.rgb,b.rgb);assert_eq!(a1.rgb,b1.rgb);assert_eq!(b.backend,"linear_cpu_reference");}
 if !cfg!(windows){assert!(!selected);assert!(b.hardware_admission.iter().any(|a|a.reason=="not_windows"));}
 let proof=frame(&monitor,&j,0,&status.document_sha256,0,Mode::Proof);assert_eq!(proof.backend,"reference_cpu");assert!(proof.hardware_admission.is_empty());
 println!("GPU_MONITOR {}",serde_json::json!({"selected":selected,"admission":b.hardware_admission,"backend":b.backend,"original_first_ms":a.elapsed_ms,"original_next_ms":a1.elapsed_ms,"adaptive_first_ms":b.elapsed_ms,"adaptive_next_ms":b1.elapsed_ms,"proof_provider":proof.backend}));
 // TODO: Audit that the environment access only happens in single-threaded code.
 drop(monitor);unsafe { std::env::remove_var("DOUNO_GPU_DECODE") };
}
