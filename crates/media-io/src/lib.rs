pub mod native;
pub mod preview;
use douno_core::*;
use std::{io::Read,path::Path,process::{Command,Output}};
use sha2::{Digest,Sha256};
pub fn hash(p:&Path)->Result<String>{let mut f=std::fs::File::open(p)?;let mut h=Sha256::new();let mut b=[0;65536];loop{let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}Ok(format!("{:x}",h.finalize()))}
pub fn ffmpeg()->Command{Command::new(std::env::var_os("DOUNO_FFMPEG").unwrap_or_else(||"ffmpeg".into()))}
pub fn checked(c:&mut Command)->Result<Output>{let o=c.output()?;if !o.status.success(){return Err(format!("process failed: {}",String::from_utf8_lossy(&o.stderr)).into());}Ok(o)}
pub fn probe(p:&Path)->Result<(u64,bool)>{if native::is_y4m(p){return Ok((native::Y4m::open(p)?.duration(),false))}let o=checked(Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into())).args(["-v","error","-show_streams","-show_format","-of","json"]).arg(p))?;let v:serde_json::Value=serde_json::from_slice(&o.stdout)?;let streams=v["streams"].as_array().ok_or("no streams")?;let video=streams.iter().find(|s|s["codec_type"]=="video").ok_or("no video stream")?;let d=video["duration"].as_str().or_else(||v["format"]["duration"].as_str()).ok_or("no duration")?.parse::<f64>()?;if !d.is_finite() || d<=0.0{return Err("invalid duration".into());}Ok(((d*SR as f64).floor() as u64,streams.iter().any(|s|s["codec_type"]=="audio")))}
pub fn audio(p:&Path)->Result<Vec<f32>>{audio_with(p,true)}
pub fn audio_with(p:&Path,allow_external:bool)->Result<Vec<f32>>{if native::is_wav(p){match native::wav_mono48(p){Ok(mono)=>return Ok(mono),Err(e) if !allow_external=>return Err(e),Err(_)=>{}}}if !allow_external{return Err("native audio requires supported WAV".into())}if std::env::var_os("DOUNO_MEDIA_PROVIDER").as_deref()==Some(std::ffi::OsStr::new("craft")){return craft_provider::audio_mono48(p)}let o=checked(ffmpeg().args(["-v","error","-nostdin","-i"]).arg(p).args(["-map","0:a:0","-vn","-ac","1","-ar","48000","-t","1800","-f","f32le","pipe:1"]))?;Ok(o.stdout.chunks_exact(4).map(|b|f32::from_le_bytes([b[0],b[1],b[2],b[3]])).collect())}
pub fn gray_frames(p:&Path)->Result<Vec<u8>>{if native::is_y4m(p){return native::gray(p)}let o=checked(ffmpeg().args(["-v","error","-nostdin","-i"]).arg(p).args(["-an","-t","1800","-vf","fps=5,scale=96:54,format=gray","-f","rawvideo","-threads","1","pipe:1"]))?;Ok(o.stdout)}
pub fn natural_cmp(a:&str,b:&str)->std::cmp::Ordering{fn parts(s:&str)->Vec<(bool,String)>{let mut out:Vec<(bool,String)>=vec![];for c in s.to_lowercase().chars(){let digit=c.is_ascii_digit();if let Some((d,t))=out.last_mut(){if *d==digit{t.push(c);continue}}out.push((digit,c.to_string()));}out}let aa=parts(a);let bb=parts(b);for ((ad,av),(bd,bv)) in aa.iter().zip(&bb){let cmp=if *ad&&*bd{let x=av.trim_start_matches('0');let y=bv.trim_start_matches('0');x.len().cmp(&y.len()).then_with(||x.cmp(y)).then_with(||av.len().cmp(&bv.len()))}else{av.cmp(bv)};if !cmp.is_eq(){return cmp;}}aa.len().cmp(&bb.len()).then_with(||a.cmp(b))}
pub mod vfr;

pub mod provider;

pub mod filmcraft_sniff;

pub mod craft_interleave;
pub mod craft_provider;

pub mod craft_channel;

pub mod format_router;

pub mod craft_session;

pub mod verified_lease;

pub mod temporal_index;

pub mod gpu_decode;

/// Opaque SDR YUV -> RGB16 planar -> packed RGBA16. The explicit planar
/// boundary avoids a corrupt direct YUV-to-RGBA64 path in FFmpeg 8.0.1.
/// No 8-bit intermediate, no transfer/primaries change. Alpha sources must
/// use their existing alpha-preserving route, not this opaque-only helper.
pub fn opaque709_rgba64_filter(w:usize,h:usize)->String{format!("scale={w}:{h}:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=gbrp16le,format=rgba64le")}
#[cfg(test)]mod opaque709_filter_tests{#[test]fn preserves_planar16_boundary(){assert_eq!(super::opaque709_rgba64_filter(64,48),"scale=64:48:in_color_matrix=bt709:out_range=pc:flags=bilinear,format=gbrp16le,format=rgba64le");}}
pub mod pcm24;

pub mod native_inspector;

pub mod native_tracks;

pub mod native_nal;

pub mod native_parameters;

pub mod native_reconstruct;

pub mod native_surface;

pub mod native_cavlc;

pub mod native_slice;

#[cfg(all(windows, feature="native-mf"))]
pub mod native_mf;
