//! Versioned local IPC for bounded Craft requests. No implicit fallback.
use douno_core::Result;
use std::{io::Read,path::Path,process::{Command,Stdio},sync::mpsc,thread,time::{Duration,Instant}};
const MAX_VIDEO:usize=64*1024*1024+24+8*8;
const MAX_AUDIO:usize=262144*2*4+26;
fn binary()->Result<std::ffi::OsString>{
 let p=std::env::var_os("DOUNO_CRAFT_MEDIA").ok_or("DOUNO_CRAFT_MEDIA is required")?;
 if !Path::new(&p).is_absolute(){return Err("Craft provider path must be absolute".into())}Ok(p)
}
fn request(args:&[&std::ffi::OsStr],max:usize,cancel:&dyn Fn()->bool)->Result<(Vec<u8>,u64)>{
 if cancel(){return Err("Craft request cancelled".into())}
 run_bounded(Command::new(binary()?).args(args),max,cancel)
}
/// Typed process exit, so callers can distinguish a documented retryable
/// provider error from timeout, cancellation, parse or integrity failures.
#[derive(Debug)]pub struct MediaChildExit{pub code:Option<i32>}
impl std::fmt::Display for MediaChildExit{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{write!(f,"media provider failed with exit code {:?}",self.code)}}
impl std::error::Error for MediaChildExit{}
pub fn run_bounded(cmd:&mut Command,max:usize,cancel:&dyn Fn()->bool)->Result<(Vec<u8>,u64)>{
 if cancel(){return Err("media request cancelled".into())}
 let began=Instant::now();let mut child=cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
 let Some(stdout)=child.stdout.take()else{let _=child.kill();let _=child.wait();return Err("missing stdout".into())};
 let(tx,rx)=mpsc::sync_channel(1);
 let reader=thread::spawn(move||{let mut data=Vec::new();let res=stdout.take(max as u64+1).read_to_end(&mut data).map(|_|data);let _=tx.send(res);});
 let result=loop{
  if cancel()||began.elapsed()>Duration::from_secs(30){let _=child.kill();let _=child.wait();break Err("Craft request cancelled or timed out".into())}
  match rx.recv_timeout(Duration::from_millis(20)){
   Ok(Ok(data)) if data.len()<=max=>{
    loop{if cancel()||began.elapsed()>Duration::from_secs(30){let _=child.kill();let _=child.wait();break}
     match child.try_wait(){Ok(Some(status))=>{let _=reader.join();return if status.success(){Ok((data,began.elapsed().as_micros().min(u64::MAX as u128)as u64))}else{Err(Box::new(MediaChildExit{code:status.code()}))}},Ok(None)=>thread::sleep(Duration::from_millis(5)),Err(_)=>{let _=child.kill();let _=child.wait();break}}
    }break Err("Craft process failed to exit within deadline".into())
   },
   Ok(_)|Err(mpsc::RecvTimeoutError::Disconnected)=>{let _=child.kill();let _=child.wait();break Err("Craft output malformed or exceeds budget".into())},
   Err(mpsc::RecvTimeoutError::Timeout)=>{}
  }
 };
 if reader.is_finished(){let _=reader.join();}result
}
fn fixed<const N:usize>(data:&[u8],at:usize)->Result<[u8;N]>{data.get(at..at+N).ok_or("truncated Craft packet")?.try_into().map_err(Into::into)}
#[derive(Debug)]pub struct Frame{pub pts:i64,pub rgba:Vec<u8>}
#[derive(Debug)]pub struct Batch{pub width:u32,pub height:u32,pub timescale:u32,pub frames:Vec<Frame>,pub ipc_us:u64}
/// Borrowed, fully validated wire payload. No per-frame allocation or pixel copying.
pub struct BatchView<'a>{pub width:u32,pub height:u32,pub timescale:u32,data:&'a[u8],count:usize,size:usize}
impl<'a> BatchView<'a>{
 pub fn frames(&self)->impl Iterator<Item=(i64,&'a[u8])>+'a + use<'a>{
  let(data,size,count)=(self.data,self.size,self.count);
  (0..count).map(move|i|{let at=24+i*(size+8);(i64::from_le_bytes(data[at..at+8].try_into().unwrap()),&data[at+8..at+8+size])})
 }
 pub fn to_owned(&self)->Batch{Batch{width:self.width,height:self.height,timescale:self.timescale,frames:self.frames().map(|(pts,rgba)|Frame{pts,rgba:rgba.to_vec()}).collect(),ipc_us:0}}
}
pub fn parse_video_view<'a>(data:&'a[u8],index:&crate::vfr::Index,start:usize,count:usize)->Result<BatchView<'a>>{
 index.validate()?;
 parse_video_view_validated(data,index,start,count)
}
/// Only for the session-owned, independently prepared immutable index.
pub(crate) fn parse_video_view_validated<'a>(data:&'a[u8],index:&crate::vfr::Index,start:usize,count:usize)->Result<BatchView<'a>>{
 if data.get(..8)!=Some(b"EDAV0001")||!(1..=8).contains(&count)||start.checked_add(count).is_none_or(|n|n>index.pts.len()){return Err("invalid video request or protocol".into())}
 let n=u32::from_le_bytes(fixed(data,8)?)as usize;let scale=u32::from_le_bytes(fixed(data,12)?);let w=u32::from_le_bytes(fixed(data,16)?);let h=u32::from_le_bytes(fixed(data,20)?);
 if n!=count||scale==0||w==0||h==0||w>7680||h>4320{return Err("invalid video header".into())}
 let size=(w as usize).checked_mul(h as usize).and_then(|n|n.checked_mul(4)).ok_or("size overflow")?;
 if size.checked_mul(count).is_none_or(|n|n>64*1024*1024)||data.len()!=24+count*(size+8){return Err("video length mismatch".into())}
 let view=BatchView{width:w,height:h,timescale:scale,data,count,size};
 for (i,(pts,_)) in view.frames().enumerate(){let expected=index.pts[start+i];if i128::from(pts)*i128::from(index.den)!=i128::from(expected)*i128::from(index.num)*i128::from(scale){return Err("Craft PTS differs from independent EdiT index".into())}}
 Ok(view)
}
pub fn parse_video(data:&[u8],index:&crate::vfr::Index,start:usize,count:usize)->Result<Batch>{Ok(parse_video_view(data,index,start,count)?.to_owned())}
/// Verify source once per batch before and after transport, not per frame.
pub fn video(path:&Path,source_sha:&str,index:&crate::vfr::Index,start:usize,count:usize,cancel:&dyn Fn()->bool)->Result<Batch>{
 if !(1..=8).contains(&count)||start.checked_add(count).is_none_or(|n|n>4096){return Err("Craft batch outside budget".into())}
 if crate::hash(path)?!=source_sha{return Err("source identity mismatch".into())}
 let a=start.to_string();let z=count.to_string();let(data,us)=request(&["frame-batch".as_ref(),path.as_os_str(),a.as_ref(),z.as_ref()],MAX_VIDEO,cancel)?;
 if cancel()||crate::hash(path)?!=source_sha{return Err("stale or cancelled frame batch".into())}
 let mut batch=parse_video(&data,index,start,count)?;batch.ipc_us=us;Ok(batch)
}
#[derive(Debug)]pub struct AudioWindow{pub start:u64,pub frames:u32,pub rate:u32,pub channels:u16,pub pcm:Vec<f32>,pub ipc_us:u64}
pub fn parse_audio(data:&[u8],start:u64,count:usize)->Result<AudioWindow>{
 if data.get(..8)!=Some(b"EDAU0001")||!(1..=262144).contains(&count){return Err("invalid audio protocol".into())}
 let at=u64::from_le_bytes(fixed(data,8)?);let n=u32::from_le_bytes(fixed(data,16)?);let rate=u32::from_le_bytes(fixed(data,20)?);let channels=u16::from_le_bytes(fixed(data,24)?);
 if at!=start||n as usize!=count||rate!=48000||!matches!(channels,1|2)||data.len()!=26+count*usize::from(channels)*4{return Err("audio window contract mismatch".into())}
 let pcm:Vec<f32>=data[26..].chunks_exact(4).map(|x|f32::from_le_bytes([x[0],x[1],x[2],x[3]])).collect();if pcm.iter().any(|x|!x.is_finite()){return Err("nonfinite PCM".into())}
 Ok(AudioWindow{start:at,frames:n,rate,channels,pcm,ipc_us:0})
}
pub fn audio(path:&Path,source_sha:&str,start:u64,count:usize,cancel:&dyn Fn()->bool)->Result<AudioWindow>{
 if !(1..=262144).contains(&count)||start.checked_add(count as u64).is_none(){return Err("Craft audio range outside budget".into())}
 if crate::hash(path)?!=source_sha{return Err("source identity mismatch".into())}
 let a=start.to_string();let z=count.to_string();let(data,us)=request(&["audio-range".as_ref(),path.as_os_str(),a.as_ref(),z.as_ref()],MAX_AUDIO,cancel)?;
 if cancel()||crate::hash(path)?!=source_sha{return Err("stale or cancelled audio range".into())}
 let mut window=parse_audio(&data,start,count)?;window.ipc_us=us;Ok(window)
}
pub fn capabilities()->Result<serde_json::Value>{
 let(data,_)=request(&["capabilities".as_ref()],4096,&||false)?;let v:serde_json::Value=serde_json::from_slice(&data)?;
 if v["protocol"]!=1||v["provider"]!="craft"||v["revision"]!="3509e578ce1c5aa2e133346212502dadf204711b"{return Err("unexpected Craft provider version".into())}Ok(v)
}

/// A source-level synchronized batch, not a mixed timeline or exported project.
/// Video and audio use one source identity, independent clock index and shared final gate.
#[derive(Debug)]pub struct AvBatch{pub video:Batch,pub audio:AudioWindow,pub elapsed_us:u64,pub parallel:bool}
fn sample_span(index:&crate::vfr::Index,start:usize,count:usize)->Result<(u64,usize)>{
 index.validate()?;
 if !(1..=8).contains(&count)||start.checked_add(count).is_none_or(|z|z>index.pts.len()||z>4096){return Err("A/V frame range outside budget".into())}
 let origin=i128::from(index.pts[0]);let to_sample=|pts:i64|->Result<u64>{
  let n=(i128::from(pts)-origin)*i128::from(index.num)*48000;
  let den=i128::from(index.den);
  if n<0||n%den!=0{return Err("A/V boundary not on exact PCM clock".into())}Ok(u64::try_from(n/den)?)
 };
 let at=to_sample(index.pts[start])?;let end=to_sample(index.pts.get(start+count).copied().unwrap_or(index.end))?;
 let n=usize::try_from(end.checked_sub(at).ok_or("negative PCM range")?)?;
 if !(1..=262144).contains(&n){return Err("PCM range outside budget".into())}Ok((at,n))
}
/// Explicit zero-origin native 48k source proof from independent ffprobe.
/// Nonzero/unknown origins or other rates require explicit conform, never silent alignment.
fn verify_origin(path:&Path,index:&crate::vfr::Index)->Result<()>{
 let output=crate::checked(Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into())).args(["-v","error","-show_streams","-of","json"]).arg(path))?;
 let v:serde_json::Value=serde_json::from_slice(&output.stdout)?;
 let streams=v["streams"].as_array().ok_or("missing source streams")?;
 let a=streams.iter().find(|s|s["codec_type"]=="audio").ok_or("missing audio")?;
 let video=streams.iter().find(|s|s["codec_type"]=="video").ok_or("missing video")?;
 let zero=|s:&serde_json::Value|s["start_pts"].as_i64().or_else(||s["start_pts"].as_str()?.parse().ok())==Some(0);
 if index.pts.first()!=Some(&0)||!zero(a)||!zero(video)||a["sample_rate"].as_str()!=Some("48000")||!matches!(a["channels"].as_u64(),Some(1|2)){return Err("source A/V origin not strictly aligned".into())}Ok(())
}
pub fn paired(path:&Path,sha:&str,index:&crate::vfr::Index,start:usize,count:usize,parallel:bool,cancel:&(dyn Fn()->bool+Sync))->Result<AvBatch>{
 let began=Instant::now();if cancel()||crate::hash(path)?!=sha{return Err("stale or cancelled source".into())}
 // Re-probe to prevent callers substituting a fabricated index.
 let independent=crate::vfr::inspect(path)?;
 if independent.num!=index.num||independent.den!=index.den||independent.pts!=index.pts||independent.end!=index.end{return Err("source index mismatch".into())}
 verify_origin(path,index)?;let(at,n)=sample_span(index,start,count)?;
 let sv=start.to_string();let cv=count.to_string();let sa=at.to_string();let ca=n.to_string();
 let read_v=||request(&["frame-batch".as_ref(),path.as_os_str(),sv.as_ref(),cv.as_ref()],MAX_VIDEO,cancel);
 let read_a=||request(&["audio-range".as_ref(),path.as_os_str(),sa.as_ref(),ca.as_ref()],MAX_AUDIO,cancel);
 let ((vb,vu),(ab,au))=if parallel{
  thread::scope(|scope|->Result<_>{let worker=scope.spawn(read_v);let a=read_a();let v=worker.join().map_err(|_|"Craft video worker panicked")?;Ok((v?,a?))})?
 }else{(read_v()?,read_a()?)};
 let mut video=parse_video(&vb,index,start,count)?;let mut audio=parse_audio(&ab,at,n)?;video.ipc_us=vu;audio.ipc_us=au;
 if cancel()||crate::hash(path)?!=sha{return Err("source changed before paired publication".into())}
 Ok(AvBatch{video,audio,elapsed_us:began.elapsed().as_micros().min(u64::MAX as u128)as u64,parallel})
}
#[cfg(test)]mod paired_tests{use super::*;
 #[test]fn exact_boundaries(){let mut i=crate::vfr::Index{version:1,source:String::new(),width:2,height:2,num:1,den:24,pts:vec![0,1,2],key_ordinals:vec![0],end:3,rgb_hash:String::new(),transfer:"bt709".into(),primaries:"bt709".into(),matrix:"bt709".into(),range:"tv".into()};assert_eq!(sample_span(&i,1,2).unwrap(),(2000,4000));i.den=29;assert!(sample_span(&i,1,2).is_err());}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn audio_rejects_corruption(){let mut d=b"EDAU0001".to_vec();d.extend(4u64.to_le_bytes());d.extend(1u32.to_le_bytes());d.extend(48000u32.to_le_bytes());d.extend(2u16.to_le_bytes());d.extend(0.25f32.to_le_bytes());d.extend((-0.25f32).to_le_bytes());assert_eq!(parse_audio(&d,4,1).unwrap().pcm,[0.25,-0.25]);assert!(parse_audio(&d,5,1).is_err());d.pop();assert!(parse_audio(&d,4,1).is_err());}
 #[test]fn video_checks_rational_pts(){let i=crate::vfr::Index{version:1,source:String::new(),width:2,height:2,num:1,den:24,pts:vec![0,1],key_ordinals:vec![0],end:2,rgb_hash:String::new(),transfer:"bt709".into(),primaries:"bt709".into(),matrix:"bt709".into(),range:"tv".into()};let mut d=b"EDAV0001".to_vec();for x in [1u32,24000,2,2]{d.extend(x.to_le_bytes())}d.extend(1000i64.to_le_bytes());d.extend([0u8;16]);assert_eq!(parse_video(&d,&i,1,1).unwrap().frames[0].pts,1000);assert!(parse_video(&d,&i,0,1).is_err());d.pop();assert!(parse_video(&d,&i,1,1).is_err());}
}
