//! Tests the installed CLI with intentionally unavailable external providers.
use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
use douno_studio::*;
struct Clean(PathBuf);impl Drop for Clean{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]fn native_sequence_without_ffmpeg(){
 let root=std::env::temp_dir().join(format!("native-sequence-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
 fs::create_dir(&root).unwrap();let _clean=Clean(root.clone());
 let media=root.join("native.y4m");
 let mut bytes=b"YUV4MPEG2 W4 H2 F30:1 Ip A1:1 C420jpeg XCOLORRANGE=LIMITED\nFRAME\n".to_vec();bytes.extend([16;8]);bytes.extend([128;4]);bytes.extend(b"FRAME\n");bytes.extend([235;8]);bytes.extend([128;4]);fs::write(&media,bytes).unwrap();
 let p=root.join("project.json");let missing=root.join("nonexistent-provider");
 let invoke=|args:&[&std::ffi::OsStr]|{let r=Command::new(env!("CARGO_BIN_EXE_douno-studio")).args(args).env("DOUNO_FFMPEG",&missing).env("DOUNO_FFPROBE",&missing).output().unwrap();assert!(r.status.success(),"{}",String::from_utf8_lossy(&r.stderr));r.stdout};
 use std::ffi::OsStr;
 invoke(&[OsStr::new("plan"),p.as_os_str(),OsStr::new("-"),OsStr::new("cine"),OsStr::new(""),media.as_os_str()]);
 let mut project=load(&p).unwrap();project.profile="test".into();project.assume_sdr=true;project.video_backend=VideoBackend::Native;project.fit="cover".into();assert_eq!(validate(&project).unwrap(),2);
 let input=root.join("native.json");save_new(&input,&project).unwrap();let v2=root.join("native.v2.json");let journal=root.join("journal");
 invoke(&[OsStr::new("migrate"),input.as_os_str(),v2.as_os_str()]);
 invoke(&[OsStr::new("edit-init"),v2.as_os_str(),journal.as_os_str()]);
 for (frame,expected) in [("0",0u8),("1",255u8)]{
  let out=root.join(format!("{frame}.ppm"));let report=invoke(&[OsStr::new("sequence-proof"),journal.as_os_str(),OsStr::new(frame),OsStr::new("320"),out.as_os_str()]);let rep:serde_json::Value=serde_json::from_slice(&report).unwrap();assert_eq!(rep["proof"]["media_providers"],serde_json::json!(["native_y4m_709_v1"]));let b=fs::read(out).unwrap();let h=b"P6\n320 180\n255\n";assert!(b.starts_with(h));assert!(b[h.len()..].iter().all(|v|v.abs_diff(expected)<=1));
 }
 println!("NATIVE_MEDIA_ACCEPTANCE native Y4M plan, migrate, journal, cover and two proofs with external executables unavailable");
}
