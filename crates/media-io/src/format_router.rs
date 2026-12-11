//! Explicit local media preflight, not a claim of full timeline support.
use douno_core::Result;
use serde::{Serialize,Deserialize};
use std::{path::Path,process::Command,io::Read};
use sha2::{Digest,Sha256};
fn cancellable_hash(path:&Path,cancel:&dyn Fn()->bool)->Result<String>{let mut f=std::fs::File::open(path)?;let mut h=Sha256::new();let mut b=vec![0u8;1024*1024];loop{if cancel(){return Err("media hash cancelled".into())}let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}Ok(format!("{:x}",h.finalize()))}
pub const LOCAL_FORMATS:&str="mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mxf,mpegts,mpeg,mpegvideo,ogg,wav,flac,mp3,aac,ac3,eac3,aiff,asf,flv,rm,au,caf,ape,wv,amr,dsf,dff,yuv4mpegpipe,image2,image2pipe,png_pipe,jpeg_pipe,bmp_pipe,tiff_pipe,webp_pipe,exr_pipe,gif,apng,dpx_pipe,hevc,h264,av1,ivf,m4v,h263,vc1,dv,dirac,dnxhd,mjpeg,mj2,jpeg2000,j2k_pipe,apng,ico,psd_pipe,targa_pipe,ppm_pipe,pgm_pipe,pbm_pipe,pam_pipe,sgirle,sgi_pipe,pictor_pipe,matroska,asf_o,nut,roq,film_cpk,smk,bink,vmd,thp,amv,flac,tta,shorten,mlp,truehd,dts";
#[derive(Debug,Serialize,Deserialize)]pub struct StreamProof{pub index:u64,pub kind:String,pub codec:String,pub decoded_bytes:usize,pub status:String,pub reason:Option<String>}
#[derive(Debug,Serialize,Deserialize)]pub struct Receipt{pub source_sha256:String,pub container:String,pub provider:String,pub streams:Vec<StreamProof>,pub disposition:String}
fn options(cmd:&mut Command)->&mut Command{cmd.args(["-v","error","-protocol_whitelist","file,pipe","-format_whitelist",LOCAL_FORMATS])}
pub fn inspect(path:&Path,cancel:&dyn Fn()->bool)->Result<Receipt>{
 let path=path.canonicalize()?;let meta=std::fs::metadata(&path)?;
 if !meta.is_file()||meta.len()==0{return Err("source outside file budget".into())}
 if cancel(){return Err("media probe cancelled".into())}
 let sha=cancellable_hash(&path,cancel)?;
 let mut probe=Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into()));
 let (raw,_)=crate::craft_channel::run_bounded(options(&mut probe).args(["-show_streams","-show_format","-of","json"]).arg(&path),2*1024*1024,cancel)?;
 let json:serde_json::Value=serde_json::from_slice(&raw)?;
 let container=json["format"]["format_name"].as_str().ok_or("unknown container")?.to_string();
 let tracks=json["streams"].as_array().ok_or("no streams")?;
 if tracks.is_empty()||tracks.len()>32{return Err("stream count exceeds budget".into())}
 let mut streams=Vec::new();let mut av=0;let mut good=0;let mut direct_video=true;
 for t in tracks{
  if cancel(){return Err("media probe cancelled".into())}
  let index=t["index"].as_u64().ok_or("invalid stream index")?;let kind=t["codec_type"].as_str().unwrap_or("unknown").to_string();let codec=t["codec_name"].as_str().unwrap_or("unknown").to_string();
  if !matches!(kind.as_str(),"video"|"audio"){streams.push(StreamProof{index,kind,codec,decoded_bytes:0,status:"metadata_only".into(),reason:None});continue}
  av+=1;
  let mut cmd=crate::ffmpeg();options(&mut cmd).args(["-nostdin","-threads","1","-i"]).arg(&path).args(["-map",&format!("0:{index}")]);
  let (limit,expected)=if kind=="video"{
   let w=t["width"].as_u64().unwrap_or(0);let h=t["height"].as_u64().unwrap_or(0);
   let tags=t["color_primaries"]=="bt709"&&t["color_space"]=="bt709"&&matches!(t["color_transfer"].as_str(),Some("bt709"|"iec61966-2-1"));
   direct_video&=tags&&matches!(t["sample_aspect_ratio"].as_str(),Some("1:1"|"0:1")|None)&&matches!(t["field_order"].as_str(),Some("progressive"|"unknown")|None)&&t["disposition"]["attached_pic"]!=1;
   if w==0||h==0||w>7680||h>4320{streams.push(StreamProof{index,kind,codec,decoded_bytes:0,status:"rejected".into(),reason:Some("geometry outside budget".into())});continue}
   cmd.args(["-an","-sn","-dn","-filter_threads","1","-vf","scale=64:64,format=rgba","-frames:v","1","-f","rawvideo","pipe:1"]);(64*64*4,Some(64*64*4))
  }else{
   cmd.args(["-vn","-sn","-dn","-t","0.05","-ac","2","-ar","48000","-f","f32le","pipe:1"]);(48000*8,None)
  };
  let res=crate::craft_channel::run_bounded(&mut cmd,limit,cancel);
  let (status,decoded_bytes,reason)=match res{
   Ok((data,_)) if expected.map_or(data.len()>=8&&data.len()%8==0&&data.chunks_exact(4).all(|x|f32::from_le_bytes(x.try_into().unwrap()).is_finite()),|n|data.len()==n)=>{good+=1;("decoded_sample",data.len(),None)},
   Ok((data,_))=>("rejected",data.len(),Some("invalid decoded sample".to_string())),
   Err(e)=>("rejected",0,Some(e.to_string()))
  };
  streams.push(StreamProof{index,kind,codec,decoded_bytes,status:status.into(),reason});
 }
 if cancel()||cancellable_hash(&path,cancel)?!=sha{return Err("source changed during format preflight".into())}
 let disposition=if av==0||good!=av{"unsupported_or_partial"}else if !direct_video{"explicit_conform_required"}else{"decoded_sample_only"};
 Ok(Receipt{source_sha256:sha,container,provider:"ffmpeg_preflight".into(),streams,disposition:disposition.into()})
}
