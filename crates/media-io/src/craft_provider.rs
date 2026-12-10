//! Optional local provider: strict 48 kHz mono analysis, never silently switches backends.
use douno_core::Result;
use std::{io::Read,path::Path,process::{Command,Stdio}};
const MAX:usize=48_000*1800*4;
pub fn audio_mono48(path:&Path)->Result<Vec<f32>>{
 let binary=std::env::var_os("DOUNO_CRAFT_MEDIA").ok_or("DOUNO_CRAFT_MEDIA is required")?;
 if !Path::new(&binary).is_absolute(){return Err("Craft provider must be an absolute local executable path".into())}
 let mut child=Command::new(binary).arg("audio-mono48").arg(path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
 let mut bytes=Vec::new();let read=child.stdout.take().ok_or("missing provider stdout")?.take(MAX as u64+1).read_to_end(&mut bytes);
 if read.is_err()||bytes.len()>MAX{let _=child.kill();let _=child.wait();return Err("Craft provider exceeded output budget or read failed".into())}
 if !child.wait()?.success()||bytes.len()%4!=0{return Err("Craft provider rejected source or returned incomplete PCM".into())}
 let pcm:Vec<_>=bytes.chunks_exact(4).map(|b|f32::from_le_bytes([b[0],b[1],b[2],b[3]])).collect();if pcm.iter().any(|v|!v.is_finite()){return Err("nonfinite Craft PCM".into())}Ok(pcm)
}
