//! Local, opt-in Craft provider. No network or subprocess in the media path.
mod persistent;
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
// Resolve only explicit BT709 tags. Unspecified codec fields may be filled by nclx,
// never by guessing from resolution. Contradictory known fields fail closed.
fn reconcile_709(frame:&mut craft_video::frame::VideoFrame,container:Option<&mp4::ColorInfo>)->Result<()>{
 let tags=frame.color;
 let choose=|codec:u8,declared:u16|->Result<u8>{
  if !matches!(declared,1|2)||!matches!(codec,1|2)||(declared==2&&codec==2){return Err(format!("incompatible or unspecified color tag codec={codec} container={declared}").into())}Ok(1)
 };
 match container{
  Some(mp4::ColorInfo::Nclx{primaries,transfer,matrix,full_range})=>{
   let p=choose(tags.primaries,*primaries)?;let t=choose(tags.transfer,*transfer)?;let m=choose(tags.matrix,*matrix)?;
   if tags.full_range!=*full_range && (tags.primaries!=2||tags.transfer!=2||tags.matrix!=2){return Err("explicit range conflict".into())}
   frame.color=craft_video::frame::ColorTags{primaries:p,transfer:t,matrix:m,full_range:*full_range};
  },
  None if tags.primaries==1&&tags.transfer==1&&tags.matrix==1=>{},
  _=>return Err(format!("preview requires explicit BT709; decoded={tags:?}, container={container:?}").into())
 }
 Ok(())
}
const BATCH_MAX_BYTES:usize=64*1024*1024;
fn frame_batch(path:&Path,start:usize,count:usize,legacy:bool)->Result<()>{
 if !(1..=8).contains(&count)||start.checked_add(count).is_none_or(|n|n>4096){return Err("invalid frame batch".into())}
 let f=source(path)?;let m=mp4_open(&f)?;let i=m.track_of_kind(TrackKind::Video).ok_or("no video track")?;let t=&m.tracks[i];
 if t.has_mixed_descriptions()||!t.edits.is_empty()||t.timescale==0{return Err("mixed descriptions, edit lists or invalid timebase".into())}
 let color=t.video().and_then(|v|v.color.as_ref());
 // Expected presentation order, independent from decoder return order.
 let mut order:Vec<i64>=t.samples.iter().map(|s|s.pts).collect();order.sort_unstable();
 if order.windows(2).any(|w|w[0]>=w[1])||start+count>order.len(){return Err("ambiguous or unavailable presentation frame".into())}
 let mut d=TrackDecoder::with_threads(&t.codec_params(),1)?;let mut ordinal=0usize;let mut emitted=0usize;let mut geometry=None;let mut total=0usize;
 let mut out=BufWriter::new(io::stdout().lock());
 let mut take=|mut frame:craft_video::frame::VideoFrame|->Result<bool>{
  let n=ordinal;ordinal+=1;
  let pts=frame.pts.ok_or("decoder did not return PTS")?;
  if order.get(n).copied()!=Some(pts){return Err("decoded PTS does not match presentation index".into())}
  if n<start{return Ok(false)}
  reconcile_709(&mut frame,color)?;
  if frame.draft||frame.field_order!=craft_video::frame::FieldOrder::Progressive||frame.sar.is_some_and(|(n,d)|n!=d||n==0){return Err("unsupported draft, interlaced or non-square frame".into())}
  let w=frame.width();let h=frame.height();if w==0||h==0||w>7680||h>4320{return Err("invalid frame geometry".into())}
  let bytes=(w as usize).checked_mul(h as usize).and_then(|n|n.checked_mul(4)).ok_or("geometry overflow")?;
  total=total.checked_add(bytes).ok_or("batch byte overflow")?;
  if total>BATCH_MAX_BYTES{return Err("batch payload exceeds 64 MiB".into())}
  if geometry.is_some_and(|g|g!=(w,h)){return Err("geometry changed".into())}
  let v=craft_media_source::compositor_frame_within(frame,craft_time::Tick::ZERO,256*1024*1024)?;
  let linear=v.to_linear_f32_with_limit(256*1024*1024)?;
  let mut rgba=Vec::new();rgba.try_reserve_exact(bytes)?;rgba.resize(bytes,0);
  craft_frame::linear_premul_to_srgb8(&linear,&mut rgba);
  if rgba.len()!=bytes{return Err("invalid RGBA length".into())}
  if geometry.is_none(){
   geometry=Some((w,h));
   if !legacy{out.write_all(b"EDAV0001")?;out.write_all(&(count as u32).to_le_bytes())?;out.write_all(&t.timescale.to_le_bytes())?;}
   out.write_all(&w.to_le_bytes())?;out.write_all(&h.to_le_bytes())?;
  }
  if !legacy{out.write_all(&pts.to_le_bytes())?;}
  out.write_all(&rgba)?;emitted+=1;Ok(emitted==count)
 };
 for(n,s)in t.samples.iter().take(4096).enumerate(){if s.size>MAX_PACKET{return Err("packet exceeds budget".into())}for frame in d.decode(&m.read_sample(&f,i,n)?,s.pts)?{if take(frame)?{out.flush()?;return Ok(())}}}
 if t.samples.len()<=4096{for frame in d.flush()?{if take(frame)?{out.flush()?;return Ok(())}}}
 Err("frames unavailable within decode budget".into())
}
fn frame_mp4(path:&Path,ordinal:usize)->Result<()>{frame_batch(path,ordinal,1,true)}
fn audio_range(path:&Path,start:u64,count:usize)->Result<()>{
 if !(1..=262144).contains(&count){return Err("audio window outside budget".into())}
 let f=source(path)?;let mut d=Decoder::open(f,None,&DecodeOptions::default())?;
 let sr=d.info().sample_rate;let channels=d.info().channels;
 if sr!=48000||!matches!(channels,1|2){return Err("audio range requires 48k mono/stereo".into())}
 d.seek(start)?;let mut left=count;let mut out=BufWriter::new(io::stdout().lock());
 out.write_all(b"EDAU0001")?;out.write_all(&start.to_le_bytes())?;out.write_all(&(count as u32).to_le_bytes())?;out.write_all(&sr.to_le_bytes())?;out.write_all(&channels.to_le_bytes())?;
 while left>0{let b=d.next_block()?.ok_or("audio range exceeds source")?;let n=b.frames().min(left);
 if n==0||b.channels.len()!=usize::from(channels)||b.channels.iter().any(|c|c.len()<n){return Err("invalid audio block".into())}
 for i in 0..n{for c in &b.channels{let v=c[i];if !v.is_finite(){return Err("nonfinite sample".into())}out.write_all(&v.to_le_bytes())?;}}left-=n;}
 out.flush()?;Ok(())
}
fn capabilities()->Result<()>{println!("{}",json!({"protocol":1,"provider":"craft","revision":"3509e578ce1c5aa2e133346212502dadf204711b","video":"rgba8-srgb-straight-alpha","max_frames":8,"max_bytes":BATCH_MAX_BYTES,"audio":"f32le-interleaved","sample_rate":48000,"max_audio_frames":262144,"operations":["inspect-mp4","inspect-mkv","frame-batch","audio-range","remux-mp4","encode-audio"]}));Ok(())}


fn decode_mkv(path:&Path,limit:usize)->Result<()>{
 if !(1..=4096).contains(&limit){return Err("packet limit 1..4096".into())}
 let f=source(path)?;let m=craft_media::matroska::open(&f)?;
 if m.tracks.len()>32||m.tracks.iter().try_fold(0usize,|n,t|n.checked_add(t.samples.len())).is_none_or(|n|n>MAX_SAMPLES){return Err("container index exceeds budget".into())}
 let i=m.tracks.iter().position(|t|t.kind==craft_media::matroska::TrackKind::Video).ok_or("no video track")?;
 let t=&m.tracks[i];let mut decoder=TrackDecoder::with_threads(&t.codec_params(),1)?;
 let mut frames=0usize;let mut last=None;let mut checksum=0u64;
 let mut add=|frame:craft_video::frame::VideoFrame|->Result<()>{
  if frame.width()==0||frame.height()==0||frame.width()>7680||frame.height()>4320{return Err("invalid frame geometry".into())}
  if let Some(p)=frame.pts{if last.is_some_and(|x|p<x){return Err("presentation order regression".into())}last=Some(p)}
  let plane=frame.plane(0).ok_or("missing plane")?;
  for y in 0..plane.height(){if let Some(r)=plane.row_u8(y){for &v in r{checksum=checksum.wrapping_mul(1099511628211)^u64::from(v)}}else if let Some(r)=plane.row_u16(y){for &v in r{checksum=checksum.wrapping_mul(1099511628211)^u64::from(v)}}else{return Err("plane storage mismatch".into())}}
  frames+=1;Ok(())
 };
 for(n,s)in t.samples.iter().take(limit).enumerate(){if s.size>MAX_PACKET||s.addition.is_some(){return Err("packet budget or auxiliary alpha not supported".into())}let data=m.read_sample(&f,i,n)?;if data.len()>MAX_PACKET as usize{return Err("expanded packet exceeds budget".into())}for frame in decoder.decode(&data,s.pts)?{add(frame)?}}
 if limit>=t.samples.len(){for frame in decoder.flush()?{add(frame)?}}
 println!("{}",json!({"provider":"craft","codec":t.codec_params().codec.name(),"frames":frames,"last_pts":last,"plane_checksum":checksum,"complete":limit>=t.samples.len()}));Ok(())
}


/// AVI MJPEG is intra-only: chunk ordinal is exact presentation order for this bounded route.
/// No guessed clock for interframe AVI codecs.
fn decode_avi_mjpeg(path:&Path,limit:usize)->Result<()>{
 if !(1..=4096).contains(&limit){return Err("packet limit 1..4096".into())}
 let f=source(path)?;let m=craft_media::avi::open(&f)?;
 let i=m.streams.iter().position(|s|s.codec_params().codec.name()=="Motion JPEG"||s.codec_params().codec.name()=="MJPEG").ok_or("no MJPEG AVI stream")?;
 let t=&m.streams[i];if t.chunks.len()>MAX_SAMPLES||t.rate==0||t.scale==0{return Err("invalid AVI index".into())}
 let mut d=TrackDecoder::with_threads(&t.codec_params(),1)?;let mut frames=0usize;let mut checksum=0u64;
 let mut add=|frame:craft_video::frame::VideoFrame|->Result<()>{
  if frame.width()==0||frame.height()==0||frame.width()>7680||frame.height()>4320{return Err("invalid frame geometry".into())}
  let plane=frame.plane(0).ok_or("missing plane")?;
  for y in 0..plane.height(){let r=plane.row_u8(y).ok_or("unsupported AVI plane")?;for &v in r{checksum=checksum.wrapping_mul(1099511628211)^u64::from(v)}}
  frames+=1;Ok(())
 };
 for(n,c)in t.chunks.iter().take(limit).enumerate(){if c.size>MAX_PACKET{return Err("packet exceeds budget".into())}for frame in d.decode(&m.read_chunk(&f,i,n)?,i64::try_from(n)?)?{add(frame)?}}
 if limit>=t.chunks.len(){for frame in d.flush()?{add(frame)?}}
 println!("{}",json!({"provider":"craft","codec":t.codec_params().codec.name(),"frames":frames,"plane_checksum":checksum,"complete":limit>=t.chunks.len()}));Ok(())
}

fn inspect_other(path:&Path,kind:&str)->Result<()>{
 let f=source(path)?;
 let tracks:Vec<serde_json::Value>=match kind{
 "avi"=>{let m=craft_media::avi::open(&f)?;m.streams.iter().map(|t|json!({"kind":format!("{:?}",t.kind),"codec":t.codec_params().codec.name(),"samples":t.chunks.len(),"timebase":[t.scale,t.rate]})).collect()},
 "mxf"=>{let m=craft_media::mxf::open(&f)?;m.tracks.iter().map(|t|json!({"kind":format!("{:?}",t.kind),"codec":format!("{:?}",t.codec),"samples":t.samples.len(),"chunks":t.chunks.len()})).collect()},
 "mpegts"=>{let m=craft_media::mpegts::open(&f)?;m.streams.iter().map(|t|json!({"kind":format!("{:?}",t.kind()),"codec":t.codec_params().codec.name(),"samples":t.units.len()})).collect()},
 "ogg"=>{let m=craft_media::ogg::open(&f)?;m.streams.iter().map(|t|json!({"codec":t.codec_params().codec.name(),"samples":t.packets.len()})).collect()},
 _=>return Err("unsupported inspect kind".into())};
 if tracks.is_empty()||tracks.len()>32||tracks.iter().try_fold(0u64,|n,t|n.checked_add(t["samples"].as_u64().unwrap_or(0))).is_none_or(|n|n>MAX_SAMPLES as u64){return Err("invalid track index budget".into())}
 println!("{}",json!({"provider":"craft","container":kind,"tracks":tracks}));Ok(())
}

fn main()->Result<()>{let a:Vec<_>=std::env::args_os().skip(1).collect();match a.as_slice(){[cmd,path,region] if cmd=="serve-video-mapped"=>persistent::serve_mapped(Path::new(path),Path::new(region)),[cmd,path] if cmd=="serve-video"=>persistent::serve(Path::new(path)),[cmd,path,n] if cmd=="decode-avi-mjpeg"=>decode_avi_mjpeg(Path::new(path),n.to_str().ok_or("limit")?.parse()?),[cmd,path,n] if cmd=="decode-mkv"=>decode_mkv(Path::new(path),n.to_str().ok_or("limit")?.parse()?),[cmd,path,kind] if cmd=="inspect-container"=>inspect_other(Path::new(path),kind.to_str().ok_or("container")?),[cmd] if cmd=="capabilities"=>capabilities(),[cmd,path,start,count] if cmd=="frame-batch"=>frame_batch(Path::new(path),start.to_str().ok_or("start")?.parse()?,count.to_str().ok_or("count")?.parse()?,false),[cmd,path,start,count] if cmd=="audio-range"=>audio_range(Path::new(path),start.to_str().ok_or("start")?.parse()?,count.to_str().ok_or("count")?.parse()?),[cmd,path] if cmd=="inspect-mp4"=>inspect(Path::new(path)),[cmd,path] if cmd=="inspect-mkv"=>inspect_mkv(Path::new(path)),[cmd,path,n] if cmd=="frame-mp4"=>frame_mp4(Path::new(path),n.to_str().ok_or("ordinal")?.parse()?),[cmd,path] if cmd=="audio-mono48"=>audio_mono48(Path::new(path)),[cmd,path,n] if cmd=="decode-video"=>video_decode(Path::new(path),n.to_str().ok_or("limit")?.parse()?),[cmd,i,o] if cmd=="remux-mp4"=>remux(Path::new(i),Path::new(o)),[cmd,i,o,fmt] if cmd=="encode-audio"=>audio_encode(Path::new(i),Path::new(o),fmt.to_str().ok_or("format")?),_=>Err("commands: inspect-mp4, inspect-mkv, decode-video, frame-mp4, audio-mono48, remux-mp4, encode-audio".into())}}
