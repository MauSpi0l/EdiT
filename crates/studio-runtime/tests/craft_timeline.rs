//! Real Studio preview worker using qualified source and shared transport.
use douno_studio::{self as studio,commands,migration,preview::{Mode,Session},Runner};
use std::{path::{Path,PathBuf},fs,time::{Instant,Duration}};
fn frame(s:&Session,j:&Path,rev:u64,sha:&str,n:u64,mode:Mode)->studio::preview::Frame{
 s.request_sequence(j.to_path_buf(),rev,sha.into(),n,mode);
 let t=Instant::now();loop{if let Some(r)=s.take(){return r.unwrap()}assert!(t.elapsed()<Duration::from_secs(60),"monitor timeout");std::thread::sleep(Duration::from_millis(2));}
}
#[test]
#[ignore="requires real provider and generated 1080p fixture"]
fn actual_monitor_adaptive_craft(){
 let source=PathBuf::from(std::env::var_os("EDIT_CRAFT_HD").unwrap());
 let dir=std::env::temp_dir().join(format!("edit-craft-monitor-{}",std::process::id()));fs::create_dir(&dir).unwrap();
 struct Guard(PathBuf);impl Drop for Guard{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
 let _g=Guard(dir.clone());
 let v1=dir.join("v1.json");let v2=dir.join("v2.json");let j=dir.join("journal");
 let mut p=studio::plan(&Runner::default(),&[source],"","cine","",false).unwrap();p.profile="test".into();
 fs::write(&v1,serde_json::to_vec(&p).unwrap()).unwrap();migration::migrate(&v1,&v2).unwrap();
 let status=commands::init(&v2,&j).unwrap();
 // TODO: Audit that the environment access only happens in single-threaded code.
 unsafe { std::env::remove_var("DOUNO_CRAFT_TIMELINE") };
 let original=Session::new();let a=frame(&original,&j,0,&status.document_sha256,0,Mode::Fast);drop(original);
 // TODO: Audit that the environment access only happens in single-threaded code.
 unsafe { std::env::set_var("DOUNO_CRAFT_TIMELINE","1") };
 let adaptive=Session::new();let b=frame(&adaptive,&j,0,&status.document_sha256,0,Mode::Fast);
 assert_eq!(b.backend,"craft_adaptive_preview","fixture must exercise new provider, not fallback");
 assert_eq!((a.width,a.height),(b.width,b.height));assert_eq!(a.rgb.len(),b.rgb.len());
 let mae=a.rgb.iter().zip(&b.rgb).map(|(&x,&y)|f64::from(x.abs_diff(y))).sum::<f64>()/a.rgb.len()as f64;
 assert!(mae<=12.0,"preview deviation too large: {mae}");
 let c=frame(&adaptive,&j,0,&status.document_sha256,1,Mode::Fast);assert_eq!(c.backend,"craft_adaptive_preview");assert_eq!(c.decoder_opens,b.decoder_opens);
 let proof=frame(&adaptive,&j,0,&status.document_sha256,0,Mode::Proof);assert_eq!(proof.backend,"reference_cpu");
 let doc=commands::view(&j).unwrap().document;
 let asset=doc.sequence.tracks.iter().flat_map(|t|&t.items).find_map(|i|match &i.source{douno_core::project_v2::Source::Media(id)=>Some(id.clone()),_=>None}).unwrap();
 let receipt=commands::commit(&j,commands::Request{expected_revision:0,request_id:"duplicate-source-overlay".into(),change:commands::Action::Edit{ops:vec![commands::Edit::AddVideoTrack{id:"V2".into()},commands::Edit::InsertMedia{id:"overlay".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:0,frames:3,source_start:0}]}}).unwrap();
 let multi=frame(&adaptive,&j,1,&receipt.document_sha256,0,Mode::Fast);
 assert_eq!(multi.backend,"craft_adaptive_preview");assert_eq!(multi.decoder_opens,1,"two layers of same source must share decoder");assert_eq!(multi.rgb,b.rgb);
 println!("CRAFT_TIMELINE_MONITOR {}",serde_json::json!({"geometry":[b.width,b.height],"mae":mae,"baseline_ms":a.elapsed_ms,"craft_ms":b.elapsed_ms,"next_ms":c.elapsed_ms,"decoder_opens":c.decoder_opens,"proof_provider":proof.backend}));
 // TODO: Audit that the environment access only happens in single-threaded code.
 drop(adaptive);unsafe { std::env::remove_var("DOUNO_CRAFT_TIMELINE") };
}
