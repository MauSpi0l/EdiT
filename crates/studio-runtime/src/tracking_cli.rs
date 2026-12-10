use douno_studio::*;
use std::{fs::File,io::BufReader,path::Path};
use serde::de::DeserializeOwned;
fn request<T:DeserializeOwned>(path:&str,limit:u64)->Result<T>{let f=File::open(path)?;if f.metadata()?.len()>limit{return Err("Tracking request budget".into())}Ok(serde_json::from_reader(BufReader::new(f))?)}
pub fn dispatch(a:&[String])->Result<bool>{
 let cmd=a.first().map(String::as_str).unwrap_or("");
 if cmd=="tracking" {
  if a.len()<2{return Err("tracking associate|masks|surface|metrics|mask-metrics|audit ...".into())}
  let name=match a[1].as_str(){"associate"=>"multi-track","masks"=>"multi-track-adaptive-masks","surface"=>"surface-track","metrics"=>"mot-metrics","mask-metrics"=>"mask-metrics","audit"=>"multi-track-t13",_=>return Err("unknown tracking operation".into())};
  let mut args=vec![name.to_owned()];args.extend_from_slice(&a[2..]);return dispatch(&args)
 }
 match cmd{
 "surface-track" if a.len()==4=>{let q:douno_linear_render::surface_sequence::Request=request(&a[1],1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::surface_sequence::execute(&q,BufReader::new(File::open(&a[2])?))?;save_new(Path::new(&a[3]),&result)?;println!("{}",serde_json::json!({"frames":result.frames.len(),"surface_ms":t.elapsed().as_secs_f64()*1000.,"applied":false}));},
 "mask-metrics" if a.len()==3=>{let q:douno_linear_render::mask_metrics::Request=request(&a[1],64*1024*1024)?;let result=douno_linear_render::mask_metrics::evaluate(&q)?;save_new(Path::new(&a[2]),&result)?;},
 "mot-metrics" if a.len()==3=>{let q:douno_linear_render::mot_metrics::Request=request(&a[1],32*1024*1024)?;let result=douno_linear_render::mot_metrics::evaluate(&q)?;save_new(Path::new(&a[2]),&result)?;},
 "multi-track-adaptive-masks" if a.len()==4=>{let q:douno_linear_render::tracking_adaptive_masks::Request=request(&a[1],16*1024*1024)?;let result=douno_linear_render::tracking_adaptive_masks::run(&q,BufReader::new(File::open(&a[2])?),std::io::stdin().lock(),std::io::stdout().lock())?;save_new(Path::new(&a[3]),&result)?;},
 "multi-track-masks" if a.len()==4=>{let q:douno_linear_render::tracking_masks::Request=request(&a[1],16*1024*1024)?;let result=douno_linear_render::tracking_masks::run(&q,BufReader::new(File::open(&a[2])?))?;save_new(Path::new(&a[3]),&result)?;},
 "multi-track-spatial" if a.len()==4=>{let q:douno_linear_render::tracking_spatial::Request=request(&a[1],16*1024*1024)?;let result=douno_linear_render::tracking_spatial::run(&q,BufReader::new(File::open(&a[2])?))?;save_new(Path::new(&a[3]),&result)?;},
 "multi-track-t10" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t10(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t08" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t08(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-sandwich" if a.len()==3||a.len()==4=>{
 let started=std::time::Instant::now();let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;
 let read_ms=started.elapsed().as_secs_f64()*1000.;
 let buffered=a.get(3).is_some_and(|v|v=="partition_parallel_buffered");
 let t=std::time::Instant::now();let result=if a.len()==4{douno_linear_render::tracking_sandwich::run_selected(&q,if buffered{"partition_parallel"}else{&a[3]})?}else{douno_linear_render::tracking_sandwich::run(&q)?};
 let ms=t.elapsed().as_secs_f64()*1000.;let t=std::time::Instant::now();
 if buffered{save_new_buffered(Path::new(&a[2]),&result)?}else{save_new(Path::new(&a[2]),&result)?}
 let write_ms=t.elapsed().as_secs_f64()*1000.;
 println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"read_ms":read_ms,"write_publish_ms":write_ms,"command_ms":started.elapsed().as_secs_f64()*1000.,"buffered":buffered,"applied":false}));},
 "multi-track" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::multi_tracking::run(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"frames":result.frames.len(),"association_ms":ms,"applied":false}));},
 "multi-track-editor-audit" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_editor_association_audit(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t13" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t13(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t12" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t12(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t11" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t11(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 _=>{if ["surface-track","mot-metrics","mask-metrics","multi-track-adaptive-masks","multi-track-masks","multi-track-spatial","multi-track-t10","multi-track-t08","multi-track-sandwich","multi-track","multi-track-t11","multi-track-t12","multi-track-t13","multi-track-editor-audit"].contains(&cmd){return Err("invalid tracking arguments".into())}return Ok(false)}
 }Ok(true)
}
