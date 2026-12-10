use std::{fs,process::Command,time::{SystemTime,UNIX_EPOCH}};
#[test]
fn studio_seek_and_benchmark_commands() {
    let path=std::env::temp_dir().join(format!("douno-seek-{}-{}.pcm",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
    let _cleanup=Cleanup(path.clone());
    let pcm:Vec<u8>=(0..4097u32).flat_map(|n|[n,!n].into_iter().flat_map(u32::to_le_bytes)).collect();
    fs::write(&path,pcm).unwrap();
    let out=Command::new(env!("CARGO_BIN_EXE_douno-studio")).arg("transport-seek-check").arg(&path).arg("64").output().unwrap();
    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
    let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["seeks_verified"],5);assert_eq!(j["source_frames"],4097);
    assert!(j["stale_publications_rejected"].as_u64().unwrap()>0);
    assert_eq!(j["hardware_tested"],false);
    let out=Command::new(env!("CARGO_BIN_EXE_douno-studio")).args(["transport-bench","64","4099"]).output().unwrap();
    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
    let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["reference_sha256"],j["atomic_sha256"]);assert_eq!(j["frames"],4099);
}
