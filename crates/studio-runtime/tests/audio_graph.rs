use douno_studio::{audio_graph,Runner};
use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
use sha2::{Digest,Sha256};
use serde_json::json;
struct Scratch(PathBuf);
impl Drop for Scratch{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]
fn graph_overlap_range_hash_and_transport_roundtrip(){
    let p=Scratch(std::env::temp_dir().join(format!("douno-graph-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&p.0).unwrap();
    let samples:Vec<u8>=(0..8).flat_map(|_|[0.25f32,0.5f32].into_iter().flat_map(f32::to_le_bytes)).collect();
    let hash=format!("{:x}",Sha256::digest(&samples));fs::write(p.0.join("voice.raw"),&samples).unwrap();
    let clip=|at,frames|json!({"path":"voice.raw","sha256":hash,"at":at,"source_start":0,"frames":frames,"gain_start":1.0,"gain_end":1.0});
    let mut manifest=json!({"schema":1,"sample_rate":48000,"frames":8,"master_gain":1.0,"buses":[{"id":"main","gain":1.0}],"tracks":[
        {"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[clip(0,8)]},
        {"id":"b","bus":"main","gain":1.0,"balance":-1.0,"mute":false,"solo":false,"clips":[clip(2,4)]}]});
    let path=p.0.join("graph.json");fs::write(&path,serde_json::to_vec(&manifest).unwrap()).unwrap();
    let full=p.0.join("full.raw");let r=audio_graph::render(&path,&full,0,8,&Runner::default()).unwrap();assert_eq!(r.frames,8);assert_eq!(r.unique_sources,1);
    let data=fs::read(&full).unwrap();assert_eq!(r.output_sha256,format!("{:x}",Sha256::digest(&data)));
    let value=|i:usize|f32::from_le_bytes(data[i*4..i*4+4].try_into().unwrap());
    assert_eq!((value(0),value(1),value(4),value(5)),(0.25,0.5,0.5,0.5));
    let partial=p.0.join("partial.raw");audio_graph::render(&path,&partial,2,4,&Runner::default()).unwrap();assert_eq!(fs::read(&partial).unwrap(),data[16..48]);
    assert!(audio_graph::render(&path,&full,0,8,&Runner::default()).is_err());
    let exe=env!("CARGO_BIN_EXE_douno-studio");
    let out=Command::new(exe).arg("audio-graph").arg(&path).arg(p.0.join("cli.raw")).args(["0","8"]).output().unwrap();assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
    let out=Command::new(exe).arg("transport-check").arg(&full).arg("64").output().unwrap();assert!(out.status.success());let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["input_sha256"],r.output_sha256);
    manifest["tracks"][0]["clips"][0]["sha256"]=json!("0".repeat(64));fs::write(&path,serde_json::to_vec(&manifest).unwrap()).unwrap();
    let bad=p.0.join("bad.raw");assert!(audio_graph::render(&path,&bad,0,8,&Runner::default()).is_err());assert!(!bad.exists());
}
#[test]
fn concurrent_transport_cli(){
    let out=Command::new(env!("CARGO_BIN_EXE_douno-studio")).args(["transport-concurrent","64","10003"]).output().unwrap();assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["reference"]["sha256"],j["atomic"]["sha256"]);
}

#[test]
fn graph_fade_bus_solo_clip_and_cancellation_across_blocks(){
    let p=Scratch(std::env::temp_dir().join(format!("douno-graph-fade-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&p.0).unwrap();
    let samples:Vec<u8>=(0..2050).flat_map(|_|[0.5f32,-0.5f32].into_iter().flat_map(f32::to_le_bytes)).collect();
    let hash=format!("{:x}",Sha256::digest(&samples));fs::write(p.0.join("voice.raw"),&samples).unwrap();
    let clip=json!({"path":"voice.raw","sha256":hash,"at":0,"source_start":0,"frames":2050,"gain_start":0.0,"gain_end":2.0});
    let m=json!({"schema":1,"sample_rate":48000,"frames":2050,"master_gain":2.0,"buses":[{"id":"a","gain":1.0},{"id":"b","gain":1.0}],"tracks":[
      {"id":"voice","bus":"a","gain":1.0,"balance":0.0,"mute":false,"solo":true,"clips":[clip.clone()]},
      {"id":"other","bus":"b","gain":4.0,"balance":0.0,"mute":false,"solo":false,"clips":[clip]}]});
    let path=p.0.join("graph.json");fs::write(&path,serde_json::to_vec(&m).unwrap()).unwrap();
    let full=p.0.join("full.raw");let receipt=audio_graph::render(&path,&full,0,2050,&Runner::default()).unwrap();
    let raw=fs::read(&full).unwrap();assert_eq!(raw.len(),2050*8);assert_eq!(receipt.peak,2.0);assert_eq!(receipt.clipped_samples,2050);
    let v=|i:usize|f32::from_le_bytes(raw[i*4..i*4+4].try_into().unwrap());
    assert_eq!((v(0),v(1),v(4098),v(4099)),(0.0,0.0,1.0,-1.0));
    let part=p.0.join("part.raw");audio_graph::render(&path,&part,1000,100,&Runner::default()).unwrap();assert_eq!(fs::read(part).unwrap(),raw[8000..8800]);
    let r=Runner::default();r.cancel.store(true,std::sync::atomic::Ordering::Release);
    let cancelled=p.0.join("cancelled.raw");assert!(audio_graph::render(&path,&cancelled,0,2050,&r).is_err());assert!(!cancelled.exists());
}
