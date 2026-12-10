//! Local, opt-in Craft provider. No network or subprocess in the media path.
use std::{fs::{File,OpenOptions},io::{self,Write,BufWriter},path::Path};
use craft_media::isobmff::{self as mp4,TrackKind};
use craft_audio::{Decoder,DecodeOptions,FileEncoder,EncodeOptions,EncodeFormat};
use craft_video::TrackDecoder;
use serde_json::json;
type Result<T>=std::result::Result<T,Box<dyn std::error::Error>>;
const MAX_INPUT:u64=8*1024*1024*1024;
const MAX_PACKET:u32=32*1024*1024;
const MAX_SAMPLES:usize=2_000_000;
fn source(path:&Path)->Result<File>{let f=File::open(path)?;let m=f.metadata()?;if !m.is_file()||m.len()>MAX_INPUT{return Err("source outside file budget".into())}Ok(f)}
fn mp4_open(f:&File)->Result<mp4::Mp4File>{let m=mp4::open(f)?;if m.tracks.len()>32||m.tracks.iter().try_fold(0usize,|n,t|n.checked_add(t.samples.len())).ok_or("sample count overflow")?>MAX_SAMPLES{return Err("container index exceeds budget".into())}Ok(m)}
fn inspect(path:&Path)->Result<()>{
 let f=source(path)?;let m=mp4_open(&f)?;
 let rows:Vec<_>=m.tracks.iter().map(|t|json!({"id":t.id,"kind":format!("{:?}",t.kind),"codec":t.codec_params().codec.name(),"timescale":t.timescale,"duration":t.duration,"samples":t.samples.len(),"edits":t.edits.len(),"first_pts":t.samples.first().map(|s|s.pts),"first_dts":t.samples.first().map(|s|s.dts)})).collect();
 println!("{}",json!({"provider":"craft","container":"iso_bmff","tracks":rows,"movie_timescale":m.timescale,"movie_duration":m.duration}));Ok(())
}
fn video_decode(path:&Path,limit:usize)->Result<()>{
 if !(1..=4096).contains(&limit){return Err("packet limit 1..4096".into())}
 let f=source(path)?;let m=mp4_open(&f)?;let i=m.track_of_kind(TrackKind::Video).ok_or("no video track")?;let t=&m.tracks[i];
 if t.has_mixed_descriptions(){return Err("mixed descriptions unsupported by bridge".into())}
 let mut d=TrackDecoder::with_threads(&t.codec_params(),1)?;let mut frames=0usize;let mut last=None;let mut checksum=0u64;
 let mut add=|frame:craft_video::frame::VideoFrame|->Result<()>{
  if frame.width()>7680||frame.height()>4320{return Err("frame dimensions exceed budget".into())}
  if let Some(p)=frame.pts{if last.is_some_and(|x|p<x){return Err("presentation order regression".into())}last=Some(p)}
  let plane=frame.plane(0).ok_or("missing plane")?;
  for y in 0..plane.height(){if let Some(r)=plane.row_u8(y){for &v in r{checksum=checksum.wrapping_mul(1099511628211)^u64::from(v)}}else if let Some(r)=plane.row_u16(y){for &v in r{checksum=checksum.wrapping_mul(1099511628211)^u64::from(v)}}else{return Err("plane storage mismatch".into())}}
  frames+=1;Ok(())
 };
 for (n,s) in t.samples.iter().take(limit).enumerate(){if s.size>MAX_PACKET{return Err("packet exceeds budget".into())}for frame in d.decode(&m.read_sample(&f,i,n)?,s.pts)?{add(frame)?}}
 if limit>=t.samples.len(){for frame in d.flush()?{add(frame)?}}
 println!("{}",json!({"provider":"craft","codec":t.codec_params().codec.name(),"frames":frames,"last_pts":last,"plane_checksum":checksum,"complete":limit>=t.samples.len()}));Ok(())
}
fn audio_mono48(path:&Path)->Result<()>{
 let f=source(path)?;let mut d=Decoder::open(f,None,&DecodeOptions::default())?;
 if d.info().sample_rate!=48000||!matches!(d.info().channels,1|2){return Err("bridge requires native 48k mono/stereo; no implicit resample".into())}
 let mut total=0usize;let mut w=BufWriter::new(io::stdout().lock());
 while let Some(b)=d.next_block()?{let n=b.frames();total=total.checked_add(n).ok_or("frame overflow")?;if total>48_000*1800{return Err("audio duration exceeds budget".into())}if b.channels.len()!=usize::from(d.info().channels)||b.channels.iter().any(|c|c.len()!=n){return Err("invalid planar block".into())}
  for k in 0..n{let v=if b.channels.len()==1{b.channels[0][k]}else{(b.channels[0][k]+b.channels[1][k])*0.5};if !v.is_finite(){return Err("nonfinite PCM".into())}w.write_all(&v.to_le_bytes())?}
 }w.flush()?;Ok(())
}
fn audio_encode(input:&Path,output:&Path,format:&str)->Result<()>{
 let f=source(input)?;let mut d=Decoder::open(f,None,&DecodeOptions::default())?;
 let format=match format{"wav"=>EncodeFormat::Wav,"flac"=>EncodeFormat::Flac,"aac"=>EncodeFormat::Aac,_=>return Err("format wav/flac/aac".into())};
 let sr=d.info().sample_rate;let channels=d.info().channels;
 if sr==0||sr>192000||channels==0||channels>8{return Err("unsupported audio geometry".into())}
 let f=OpenOptions::new().write(true).read(true).create_new(true).open(output)?;
 let result=(||->Result<()>{let mut enc=FileEncoder::new(f,&EncodeOptions::new(format),sr,channels)?;let mut total=0usize;
 while let Some(b)=d.next_block()?{let n=b.frames();total=total.checked_add(n).ok_or("frame count overflow")?;if total>sr as usize*1800{return Err("audio duration limit".into())}let refs:Vec<&[f32]>=b.channels.iter().map(Vec::as_slice).collect();enc.write(&refs,n)?;}enc.finish()?;Ok(())})();
 if result.is_err(){let _=std::fs::remove_file(output);}result
}
fn remux(input:&Path,output:&Path)->Result<()>{
 let f=source(input)?;let m=mp4_open(&f)?;
 if m.tracks.is_empty()||m.tracks.iter().any(|t|!matches!(t.kind,TrackKind::Video|TrackKind::Audio)||t.entries.len()!=1||t.pcm_chunked||!t.edits.is_empty()||!t.sample_groups.is_empty()||t.samples.first().is_none_or(|s|s.dts!=0)||t.samples.windows(2).any(|w|w[0].dts.checked_add(i64::from(w[0].duration))!=Some(w[1].dts))){return Err("strict remux: only contiguous A/V, one entry, no edit lists or sample groups".into())}
 let out=OpenOptions::new().write(true).read(true).create_new(true).open(output)?;
 let result=(||->Result<()>{let mut opts=mp4::WriterOptions::new(mp4::Brand::Mp4);opts.movie_timescale=m.timescale;let mut w=mp4::Mp4Writer::new(out,opts)?;
 for t in &m.tracks{w.add_track(mp4::TrackConfig::new(t.entries[0].clone(),t.timescale))?;}
 // Bound memory to one packet. Merge decode order across tracks by rational DTS.
 let mut pos=vec![0usize;m.tracks.len()];
 loop{let next=(0..m.tracks.len()).filter(|&i|pos[i]<m.tracks[i].samples.len()).min_by(|&a,&b|{let ta=&m.tracks[a];let tb=&m.tracks[b];(i128::from(ta.samples[pos[a]].dts)*i128::from(tb.timescale)).cmp(&(i128::from(tb.samples[pos[b]].dts)*i128::from(ta.timescale))).then(a.cmp(&b))});
 let Some(i)=next else{break};let t=&m.tracks[i];let s=&t.samples[pos[i]];if s.size>MAX_PACKET{return Err("packet too large".into())}let data=m.read_sample(&f,i,pos[i])?;let offset=i32::try_from(s.pts.checked_sub(s.dts).ok_or("offset overflow")?)?;w.write_sample(i,mp4::WriteSample{data:&data,duration:s.duration,composition_offset:offset,is_sync:s.is_sync})?;pos[i]+=1;}
 w.finish()?;Ok(())})();if result.is_err(){let _=std::fs::remove_file(output);}result
}
fn inspect_mkv(path:&Path)->Result<()>{
 let f=source(path)?;let m=craft_media::matroska::open(&f)?;
 if m.tracks.len()>32||m.tracks.iter().try_fold(0usize,|n,t|n.checked_add(t.samples.len())).ok_or("sample count overflow")?>MAX_SAMPLES{return Err("container index exceeds budget".into())}
 let rows:Vec<_>=m.tracks.iter().map(|t|json!({"number":t.number,"kind":format!("{:?}",t.kind),"codec":t.codec_params().codec.name(),"samples":t.samples.len(),"first_pts":t.samples.first().map(|s|s.pts)})).collect();
 println!("{}",json!({"provider":"craft","container":if m.is_webm(){"webm"}else{"matroska"},"tracks":rows}));Ok(())
}
fn frame_mp4(path:&Path,ordinal:usize)->Result<()>{
 let f=source(path)?;let m=mp4_open(&f)?;let i=m.track_of_kind(TrackKind::Video).ok_or("no video track")?;let t=&m.tracks[i];
 if t.has_mixed_descriptions()||ordinal>=4096{return Err("frame request outside strict bridge".into())}
 let mut d=TrackDecoder::with_threads(&t.codec_params(),1)?;let mut count=0usize;
 let mut take=|frame:craft_video::frame::VideoFrame|->Result<bool>{
  let n=count;count+=1;if n!=ordinal{return Ok(false)}
  let tags=frame.color;if tags.primaries!=1||tags.transfer!=1||tags.matrix!=1{return Err("preview bridge requires explicit SDR BT709 decoded tags".into())}
  let w=frame.width();let h=frame.height();if w==0||h==0||w>7680||h>4320{return Err("invalid frame geometry".into())}
  let v=craft_media_source::compositor_frame_within(frame,craft_time::Tick::ZERO,256*1024*1024)?;
  let rgba=v.to_rgba8_with_limit(128*1024*1024)?;
  if rgba.len()!=w as usize*h as usize*4{return Err("invalid RGBA length".into())}
  let mut out=io::stdout().lock();out.write_all(&w.to_le_bytes())?;out.write_all(&h.to_le_bytes())?;out.write_all(&rgba)?;out.flush()?;Ok(true)
 };
 for (n,s) in t.samples.iter().take(4096).enumerate(){if s.size>MAX_PACKET{return Err("packet exceeds budget".into())}for frame in d.decode(&m.read_sample(&f,i,n)?,s.pts)?{if take(frame)?{return Ok(())}}}
 if t.samples.len()<=4096{for frame in d.flush()?{if take(frame)?{return Ok(())}}}
 Err("frame unavailable within decode budget".into())
}
fn main()->Result<()>{let a:Vec<_>=std::env::args_os().skip(1).collect();match a.as_slice(){[cmd,path] if cmd=="inspect-mp4"=>inspect(Path::new(path)),[cmd,path] if cmd=="inspect-mkv"=>inspect_mkv(Path::new(path)),[cmd,path,n] if cmd=="frame-mp4"=>frame_mp4(Path::new(path),n.to_str().ok_or("ordinal")?.parse()?),[cmd,path] if cmd=="audio-mono48"=>audio_mono48(Path::new(path)),[cmd,path,n] if cmd=="decode-video"=>video_decode(Path::new(path),n.to_str().ok_or("limit")?.parse()?),[cmd,i,o] if cmd=="remux-mp4"=>remux(Path::new(i),Path::new(o)),[cmd,i,o,fmt] if cmd=="encode-audio"=>audio_encode(Path::new(i),Path::new(o),fmt.to_str().ok_or("format")?),_=>Err("commands: inspect-mp4, inspect-mkv, decode-video, frame-mp4, audio-mono48, remux-mp4, encode-audio".into())}}
