use douno_studio::*;
use std::{fs::File,io::BufReader,path::Path};
use serde::de::DeserializeOwned;
fn request<T:DeserializeOwned>(path:&str,limit:u64)->Result<T>{let f=File::open(path)?;if f.metadata()?.len()>limit{return Err("Tracking request budget".into())}Ok(serde_json::from_reader(BufReader::new(f))?)}
pub fn dispatch(a:&[String])->Result<bool>{
 let cmd=a.first().map(String::as_str).unwrap_or("");
 if cmd=="tracking" {
  if a.len()<2{return Err("tracking spatial|identity|associate|masks|surface|metrics|mask-metrics|scene-depth|scene-geometry|audit ...".into())}
  let name=match a[1].as_str(){"spatial"=>"tracking-spatial-e12","identity"=>"tracking-identity-e12","associate"=>"multi-track","masks"=>"multi-track-adaptive-masks","surface"=>"surface-track","metrics"=>"mot-metrics","mask-metrics"=>"mask-metrics","scene-depth"=>"scene-depth","scene-geometry"=>"scene-geometry","audit"=>"multi-track-t13",_=>return Err("unknown tracking operation".into())};
  let mut args=vec![name.to_owned()];args.extend_from_slice(&a[2..]);return dispatch(&args)
 }
 match cmd{
 "tracking-spatial-e12" if a.len()==4=>{let q:douno_linear_render::spatial_e12::Request=request(&a[1],16*1024*1024)?;let r=douno_linear_render::spatial_e12::run(q,BufReader::new(File::open(&a[2])?))?;save_new(Path::new(&a[3]),&r)?;},
 "tracking-identity-e12" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let r=douno_linear_render::identity_e12::run(&q)?;save_new(Path::new(&a[2]),&r)?;},
 "scene-geometry" if a.len()==4=>{let q:douno_linear_render::spatial_geometry::Request=request(&a[1],64*1024*1024)?;let result=douno_linear_render::spatial_geometry::run(&q,BufReader::new(File::open(&a[2])?))?;save_new(Path::new(&a[3]),&result)?;},
 "scene-depth" if a.len()==4=>{let q:douno_linear_render::spatial_depth::Request=request(&a[1],64*1024*1024)?;let result=douno_linear_render::spatial_depth::run(&q,BufReader::new(File::open(&a[2])?))?;save_new(Path::new(&a[3]),&result)?;},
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
 let mode=a.get(3).map(String::as_str);
 let buffered=!matches!(mode,Some("partition_panel_unbuffered"|"partition_parallel_unbuffered"));
 let selected=match mode{Some("partition_panel_unbuffered")=>Some("partition_panel"),Some("partition_parallel_unbuffered"|"partition_parallel_buffered")=>Some("partition_parallel"),x=>x};
 let t=std::time::Instant::now();let result=if let Some(mode)=selected{douno_linear_render::tracking_sandwich::run_selected(&q,mode)?}else{douno_linear_render::tracking_sandwich::run(&q)?};
 let ms=t.elapsed().as_secs_f64()*1000.;let t=std::time::Instant::now();
 if buffered{save_new(Path::new(&a[2]),&result)?}else{save_new_unbuffered(Path::new(&a[2]),&result)?}
 let write_ms=t.elapsed().as_secs_f64()*1000.;
 println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"read_ms":read_ms,"write_publish_ms":write_ms,"command_ms":started.elapsed().as_secs_f64()*1000.,"buffered":buffered,"applied":false}));},
 "multi-track-depth" if a.len()==4=>{
 let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;
 let policy=match a[3].as_str(){"history"=>douno_linear_render::multi_tracking::Policy::HistoryLocal,"t08"=>douno_linear_render::multi_tracking::Policy::Cooperate,_=>return Err("depth policy must be history or t08".into())};
 let t=std::time::Instant::now();let result=douno_linear_render::multi_tracking::run_policy(&q,policy)?;let ms=t.elapsed().as_secs_f64()*1000.;
 save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"frames":result.frames.len(),"association_ms":ms,"applied":false}));},
 "multi-track" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::multi_tracking::run(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"frames":result.frames.len(),"association_ms":ms,"applied":false}));},
 "multi-track-editor-audit" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_editor_association_audit(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t13" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t13(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t12" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t12(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 "multi-track-t11" if a.len()==3=>{let q:douno_linear_render::multi_tracking::Request=request(&a[1],16*1024*1024)?;let t=std::time::Instant::now();let result=douno_linear_render::tracking_sandwich::run_t11(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&result)?;println!("{}",serde_json::json!({"profiles":result.profiles.len(),"total_compute_ms":ms,"applied":false}));},
 _=>{if ["tracking-spatial-e12","tracking-identity-e12","scene-geometry","scene-depth","surface-track","mot-metrics","mask-metrics","multi-track-adaptive-masks","multi-track-masks","multi-track-spatial","multi-track-t10","multi-track-t08","multi-track-sandwich","multi-track","multi-track-depth","multi-track-t11","multi-track-t12","multi-track-t13","multi-track-editor-audit"].contains(&cmd){return Err("invalid tracking arguments".into())}return Ok(false)}
 }Ok(true)
}
