use douno_studio::{audio_graph,Runner};
use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
use sha2::{Digest,Sha256};use serde_json::json;
struct Scratch(PathBuf);impl Drop for Scratch{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn scratch()->Scratch{
    static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
    let now=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    for _ in 0..64{
        let n=NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        let p=std::env::temp_dir().join(format!("douno-block-cache-{}-{now}-{n}",std::process::id()));
        match fs::create_dir(&p){Ok(())=>return Scratch(p),Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,Err(e)=>panic!("create scratch: {e}")}
    }
    panic!("could not allocate unique scratch directory")
}
#[test]
fn selective_edit_reuses_unaffected_blocks_and_rejects_corruption(){
    let p=scratch();let root=&p.0;let cache=root.join("blocks");
    let pcm:Vec<u8>=(0..8192).flat_map(|_|[0.25f32,-0.25f32].into_iter().flat_map(f32::to_le_bytes)).collect();
    let sha=format!("{:x}",Sha256::digest(&pcm));fs::write(root.join("a.raw"),&pcm).unwrap();
    let clip=|at|json!({"path":"a.raw","sha256":sha,"at":at,"source_start":0,"frames":8192,"gain_start":1.0,"gain_end":1.0});
    let mut m=json!({"schema":1,"sample_rate":48000,"frames":24576,"master_gain":1.0,"buses":[{"id":"main","gain":1.0}],"tracks":[{"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[clip(0),clip(16384)]}]});
    let path=root.join("graph.json");let save=|m:&serde_json::Value|fs::write(&path,serde_json::to_vec(m).unwrap()).unwrap();save(&m);
    let r=Runner::default();let first=root.join("first.raw");
    let a=audio_graph::render_cached(&path,&first,0,24576,&r,&cache,4).unwrap();assert_eq!(a.block_cache.unwrap().misses,3);
    let second=root.join("second.raw");let b=audio_graph::render_cached(&path,&second,0,24576,&r,&cache,4).unwrap();
    assert_eq!(b.block_cache.unwrap().hits,3);assert_eq!(fs::read(&first).unwrap(),fs::read(&second).unwrap());
    m["tracks"][0]["clips"][0]["gain_end"]=json!(0.5);save(&m);
    let edit=root.join("edit.raw");let c=audio_graph::render_cached(&path,&edit,0,24576,&r,&cache,4).unwrap();
    let cs=c.block_cache.unwrap();assert_eq!((cs.hits,cs.misses,cs.reused_frames),(2,1,16384));
    let reference=root.join("ref.raw");let d=audio_graph::render(&path,&reference,0,24576,&r).unwrap();
    assert_eq!(c.output_sha256,d.output_sha256);assert_eq!(fs::read(&edit).unwrap(),fs::read(&reference).unwrap());
    assert!((c.rms-d.rms).abs()<1e-10);
    // Corrupt every payload, preserving ownership magic, so all current keys miss.
    for e in fs::read_dir(&cache).unwrap(){let e=e.unwrap();if e.path().extension().and_then(|x|x.to_str())==Some("bin"){let mut b=fs::read(e.path()).unwrap();let n=b.len();b[n-1]^=1;fs::write(e.path(),b).unwrap();}}
    let recovered=root.join("recovered.raw");let rr=audio_graph::render_cached(&path,&recovered,0,24576,&r,&cache,4).unwrap();
    assert_eq!(rr.block_cache.unwrap().corrupt,3);assert_eq!(rr.output_sha256,d.output_sha256);
    let invalid=root.join("invalid.raw");fs::write(root.join("a.raw"),vec![0;pcm.len()]).unwrap();
    assert!(audio_graph::render_cached(&path,&invalid,0,24576,&r,&cache,4).is_err());assert!(!invalid.exists());
}
#[test]
fn cli_budget_eviction_preserves_unmanaged_files_and_range_parity(){
    let p=scratch();let root=&p.0;let cache=root.join("blocks");fs::create_dir(&cache).unwrap();fs::write(cache.join("keep.txt"),b"keep").unwrap();
    let m=json!({"schema":1,"sample_rate":48000,"frames":600000,"master_gain":1.0,"buses":[{"id":"main","gain":1.0}],"tracks":[{"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[]}]});
    let path=root.join("graph.json");fs::write(&path,serde_json::to_vec(&m).unwrap()).unwrap();let r=Runner::default();
    let a=audio_graph::render_cached(&path,&root.join("full.raw"),0,600000,&r,&cache,4).unwrap();
    let s=a.block_cache.unwrap();assert!(s.skipped_writes>0||s.evicted>0);
    assert_eq!(fs::read(cache.join("keep.txt")).unwrap(),b"keep");
    let used:u64=fs::read_dir(&cache).unwrap().map(|e|e.unwrap().metadata().unwrap().len()).sum();assert!(used<=4*1024*1024);
    let out=Command::new(env!("CARGO_BIN_EXE_douno-studio")).arg("audio-graph-cached").arg(&path).arg(root.join("cli.raw")).arg(&cache).args(["8190","8"]).output().unwrap();
    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));assert_eq!(fs::read(root.join("cli.raw")).unwrap(),vec![0;64]);
}

#[test]
fn moved_clip_invalidates_old_and_new_ranges_and_global_solo_is_safe(){
    let p=scratch();let root=&p.0;let cache=root.join("blocks");let r=Runner::default();
    let pcm:Vec<u8>=(0..8192).flat_map(|_|[0.25f32,0.125f32].into_iter().flat_map(f32::to_le_bytes)).collect();
    let sha=format!("{:x}",Sha256::digest(&pcm));fs::write(root.join("a.raw"),&pcm).unwrap();
    let clip=|at|json!({"path":"a.raw","sha256":sha,"at":at,"source_start":0,"frames":8192,"gain_start":1.0,"gain_end":1.0});
    let mut m=json!({"schema":1,"sample_rate":48000,"frames":32768,"master_gain":1.0,"buses":[{"id":"main","gain":1.0}],"tracks":[
      {"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[clip(0)]},
      {"id":"b","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[clip(16384)]}]});
    let path=root.join("graph.json");let save=|m:&serde_json::Value|fs::write(&path,serde_json::to_vec(m).unwrap()).unwrap();save(&m);
    audio_graph::render_cached(&path,&root.join("base.raw"),0,32768,&r,&cache,4).unwrap();
    m["tracks"][0]["clips"][0]["at"]=json!(8192);save(&m);
    let move_rep=audio_graph::render_cached(&path,&root.join("move.raw"),0,32768,&r,&cache,4).unwrap();let s=move_rep.block_cache.unwrap();assert_eq!((s.hits,s.misses),(2,2));
    m["tracks"][0]["solo"]=json!(true);save(&m);
    let solo_rep=audio_graph::render_cached(&path,&root.join("solo.raw"),0,32768,&r,&cache,4).unwrap();let s=solo_rep.block_cache.unwrap();assert_eq!((s.hits,s.misses),(3,1));
    let ref_rep=audio_graph::render(&path,&root.join("ref.raw"),0,32768,&r).unwrap();assert_eq!(solo_rep.output_sha256,ref_rep.output_sha256);
}
#[test]
fn failed_later_block_does_not_publish_staged_cache_entries(){
    let p=scratch();let root=&p.0;let cache=root.join("blocks");
    let pcm:Vec<u8>=(0..16384).flat_map(|i|[if i<8192{0.5f32}else{f32::NAN},0.0].into_iter().flat_map(f32::to_le_bytes)).collect();
    let sha=format!("{:x}",Sha256::digest(&pcm));fs::write(root.join("a.raw"),&pcm).unwrap();
    let m=json!({"schema":1,"sample_rate":48000,"frames":16384,"master_gain":1.0,"buses":[{"id":"main","gain":1.0}],"tracks":[{"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[{"path":"a.raw","sha256":sha,"at":0,"source_start":0,"frames":16384,"gain_start":1.0,"gain_end":1.0}]}]});
    let path=root.join("graph.json");fs::write(&path,serde_json::to_vec(&m).unwrap()).unwrap();let out=root.join("bad.raw");
    assert!(audio_graph::render_cached(&path,&out,0,16384,&Runner::default(),&cache,4).is_err());
    assert!(!out.exists());assert_eq!(fs::read_dir(&cache).unwrap().count(),0);
    assert!(audio_graph::render_cached(&path,&cache.join("output.raw"),0,8192,&Runner::default(),&cache,4).is_err());
    assert!(!cache.join("output.raw").exists());
}
