//! Exercises the production Studio CLI command, not only the library.
use std::{fs, process::Command, time::{SystemTime, UNIX_EPOCH}};
#[test]
fn studio_transport_check_accepts_pcm_and_rejects_invalid_capacity() {
    let path=std::env::temp_dir().join(format!("douno-spsc-{}-{}.pcm",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_file(&self.0); } }
    let _cleanup=Cleanup(path.clone());
    let pcm:Vec<u8>=(0..4097u32).flat_map(|n| [n,!n].into_iter().flat_map(u32::to_le_bytes)).collect();
    fs::write(&path,pcm).unwrap();
    let out=Command::new(env!("CARGO_BIN_EXE_douno-studio")).arg("transport-check").arg(&path).arg("256").output().unwrap();
    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
    let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["frames"],4097);
    assert_eq!(j["input_sha256"],j["output_sha256"]);
    assert_eq!(j["slot_payload_bytes"],2048);
    assert_eq!(j["hardware_tested"],false);
    assert!(!Command::new(env!("CARGO_BIN_EXE_douno-studio")).arg("transport-check").arg(&path).arg("3").output().unwrap().status.success());
}
