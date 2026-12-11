//! Explicit, non-destructive editorial conform. Original source is never overwritten.
//! Exact output 30fps/48k clock, high-depth intra-only MOV for the existing Studio timeline.
use super::*;
use douno_media_io::format_router::LOCAL_FORMATS;
fn integer(v:&Value)->Option<i64>{v.as_i64().or_else(||v.as_str()?.parse().ok())}
fn origin(v:&Value)->Result<(i128,i128)>{
 let (n,d)=v["time_base"].as_str().and_then(|x|x.split_once('/')).ok_or("missing source clock")?;
 let n:i128=n.parse()?;let d:i128=d.parse()?;if n<=0||d<=0||n>1_000_000_000||d>1_000_000_000{return Err(err("Invalid source clock"))}
 Ok((i128::from(integer(&v["start_pts"]).ok_or("Missing source start PTS")?)*n,d))
}
fn audio_offset(v:&Value,a:&Value)->Result<i64>{
 let (vn,vd)=origin(v)?;let(an,ad)=origin(a)?;let d=vd.checked_mul(ad).ok_or("Clock overflow")?;let n=an.checked_mul(vd).and_then(|x|vn.checked_mul(ad).and_then(|y|x.checked_sub(y))).and_then(|x|x.checked_mul(48000)).ok_or("Clock overflow")?;
 let s=if n>=0{n.checked_add(d/2)}else{n.checked_sub(d/2)}.ok_or("Clock rounding overflow")?/d;let s:i64=s.try_into()?;
 if s.unsigned_abs()>48000*1800{return Err(err("Audio offset outside conform budget"))}Ok(s)
}
fn color_filter(v:&Value,assume:bool)->Result<(String,bool)>{
 let p=v["color_primaries"].as_str().unwrap_or("unknown");let m=v["color_space"].as_str().unwrap_or("unknown");let t=v["color_transfer"].as_str().unwrap_or("unknown");let range=v["color_range"].as_str().unwrap_or("unknown");let pix=v["pix_fmt"].as_str().unwrap_or("");
 if !pix.starts_with("yuv")||pix.starts_with("yuva"){return Err(err("Conform v1 supports opaque YUV SDR; use direct RGB/alpha path or specialized HDR workflow"))}
 let unknown=|s:&str|matches!(s,"unknown"|"unspecified"|"reserved");
 let is601=matches!((p,m),("smpte170m","smpte170m")|("bt470bg","bt470bg"))&&matches!(t,"bt709"|"smpte170m"|"gamma28")&&matches!(range,"tv"|"pc");
 if is601{return Ok(("colorspace=all=bt709:format=yuv444p10:range=tv".into(),false))}
 if !(p=="bt709"||(assume&&unknown(p)))||!(m=="bt709"||(assume&&unknown(m)))||!(t=="bt709"||(assume&&unknown(t)))||!(matches!(range,"tv"|"pc")||(assume&&unknown(range))){return Err(err("Unknown or incompatible color; explicit SDR assumption cannot override known non-709 or HDR signal"))}
 let full=range=="pc"||(unknown(range)&&pix.starts_with("yuvj"));let assumed=unknown(p)||unknown(m)||unknown(t)||unknown(range);
 let input=if full{"full"}else{"limited"};
 Ok((format!("setparams=range={input}:color_primaries=bt709:color_trc=bt709:colorspace=bt709"),assumed))
}
/// New directory contains both MOV and provenance receipt; no in-place source modification.
/// Explicit selected stream indices. Audio None means video-only by request.
pub fn conform(input:&Path,out:&Path,video:u64,audio:Option<u64>,assume:bool,r:&Runner)->Result<Value>{
 if out.exists(){return Err(err("New conform directory required"))}
 let input=fs::canonicalize(input)?;let info=douno_media_io::format_router::inspect(&input,&||r.check().is_err())?;
 let j=r.probe(&input,false)?;let streams=j["streams"].as_array().ok_or("Missing streams")?;
 let v=streams.iter().find(|s|s["index"].as_u64()==Some(video)&&s["codec_type"]=="video"&&s["disposition"]["attached_pic"]!=1).ok_or("Selected video stream missing")?;
 let a=if let Some(i)=audio{Some(streams.iter().find(|s|s["index"].as_u64()==Some(i)&&s["codec_type"]=="audio").ok_or("Selected audio stream missing")?)}else{None};
 for i in std::iter::once(video).chain(audio){if !info.streams.iter().any(|s|s.index==i&&s.status=="decoded_sample"){return Err(err("Selected stream has no verified decoded sample"))}}
 let (color,assumed)=color_filter(v,assume)?;
 let w=v["width"].as_u64().ok_or("Missing width")?;let h=v["height"].as_u64().ok_or("Missing height")?;
 if w<2||h<2||w>7680||h>4320{return Err(err("Conform geometry outside budget"))}
 let duration=num(&v["duration"]).or_else(||num(&j["format"]["duration"])).ok_or("Missing duration")?;
 if !((1.0/30.0)..=1800.0).contains(&duration){return Err(err("Conform duration outside baseline"))}
 let offset=a.map(|a|audio_offset(v,a)).transpose()?;
 // Explicit resampling onto the editorial clock. Autorotation and SAR correction are baked
 // into the derivative, while interlaced content is converted to one progressive frame per input.
 let vf=format!("setpts=PTS-STARTPTS,bwdif=mode=send_frame:deint=interlaced,fps=30:start_time=0,{color},scale=trunc(iw*sar/2)*2:trunc(ih/2)*2:in_color_matrix=bt709:out_color_matrix=bt709:out_range=tv,setsar=1,format=yuv444p10le");
 let stage=Temp::new(parent(out))?;let root=&stage.0;let intermediate=root.join("video.mov");let finalp=root.join("media.mov");
 let mut args=ss(&["-protocol_whitelist","file,pipe","-format_whitelist",LOCAL_FORMATS,"-threads","1","-i"]);
 args.push(strpath(&input)?);args.extend(ss(&["-map",&format!("0:{video}"),"-an","-sn","-dn","-vf",&vf,"-frames:v","54001","-c:v","libx264","-qp","0","-bf","0","-g","1","-threads","2","-pix_fmt","yuv444p10le","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-video_track_timescale","48000","-use_editlist","0","-map_metadata","-1",&strpath(&intermediate)?]));
 r.ff(args,None,false)?;
 let idx=douno_media_io::vfr::inspect(&intermediate)?;
 let frames=idx.pts.len() as u64;
 if frames==0||frames>54000||idx.pts[0]!=0||idx.pts.iter().enumerate().any(|(i,&p)|i128::from(p)*i128::from(idx.num)*30!=i as i128*i128::from(idx.den))||i128::from(idx.end)*i128::from(idx.num)*30!=i128::from(frames)*i128::from(idx.den){return Err(err("Conform output clock differs from exact 30fps"))}
 let samples=frames*1600;
 if let Some(i)=audio{
  let shift=offset.ok_or("Missing audio offset")?;
  // Retain source-relative offset on the PCM clock (silence or trim as needed).
  let af=format!("asetpts=PTS-STARTPTS+({shift})/48000/TB,aresample=48000:async=1:first_pts=0,apad,atrim=end_sample={samples}");
  r.ff(ss(&["-i",&strpath(&intermediate)?,"-protocol_whitelist","file,pipe","-format_whitelist",LOCAL_FORMATS,"-i",&strpath(&input)?,"-map","0:v:0","-map",&format!("1:{i}"),"-c:v","copy","-af",&af,"-c:a","pcm_s24le","-ac","2","-ar","48000","-video_track_timescale","48000","-use_editlist","0","-map_metadata","-1",&strpath(&finalp)?]),None,false)?;
  fs::remove_file(&intermediate)?;
 }else{fs::rename(&intermediate,&finalp)?;}
 let result=r.probe(&finalp,false)?;let q=stream(&result,"video")?;
 if q["pix_fmt"]!="yuv444p10le"||q["color_primaries"]!="bt709"||q["color_transfer"]!="bt709"||q["color_space"]!="bt709"||q["color_range"]!="tv"||q["sample_aspect_ratio"]!="1:1"||integer(&q["start_pts"])!=Some(0)||q["width"].as_u64().is_none_or(|n|n>7680)||q["height"].as_u64().is_none_or(|n|n>4320){return Err(err("Conform output color/geometry proof failed"))}
 if audio.is_some(){let a=stream(&result,"audio")?;if a["time_base"]!="1/48000"||integer(&a["start_pts"])!=Some(0)||integer(&a["duration_ts"])!=Some(samples as i64)||a["channels"]!=2{return Err(err("Conform output PCM clock mismatch"))}}
 let final_idx=douno_media_io::vfr::inspect(&finalp)?;if final_idx.pts!=idx.pts||final_idx.num!=idx.num||final_idx.den!=idx.den||final_idx.end!=idx.end{return Err(err("Mux changed video presentation"))}
 r.check()?;if hash(&input)?!=info.source_sha256{return Err(err("Source changed during conform"))}
 let receipt=json!({"schema":1,"source":strpath(&input)?,"source_sha256":info.source_sha256,"media_sha256":hash(&finalp)?,"file":"media.mov","video_stream":video,"audio_stream":audio,"audio_offset_samples":offset,"frames":frames,"samples_per_channel":audio.map(|_|samples),"width":q["width"],"height":q["height"],"assumed_709":assumed,"policy":"explicit 30fps SDR conform; rotation/SAR and progressive geometry baked; lossless H264 compression of converted 10-bit YUV444, not lossless source transformation; selected stereo PCM24"});
 save_new(&root.join("CONFORM-RECEIPT.json"),&receipt)?;
 r.check()?;if out.exists(){return Err(err("Conform destination appeared"))}fs::rename(root,out)?;Ok(receipt)
}
