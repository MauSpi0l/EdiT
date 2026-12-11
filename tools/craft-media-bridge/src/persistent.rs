//! Persistent ISO-BMFF decode session. Retains demuxer, decoder and bounded decoded cache.
//! All frame pixels use the same R4 conversion; no changed color semantics.
use super::*;
use std::{collections::VecDeque,io::{Read,Write}};
const CACHE:usize=64*1024*1024;
fn idr(mut packet:&[u8],len:usize)->bool{
 if !(1..=4).contains(&len){return false}
 while packet.len()>=len{
  let n=packet[..len].iter().fold(0usize,|a,&b|(a<<8)|usize::from(b));packet=&packet[len..];
  if n==0||n>packet.len(){return false}
  let kind=packet[0]&31;if (1..=5).contains(&kind){return kind==5&&packet[0]&0x80==0}
  packet=&packet[n..];
 }false
}
struct Saved{ordinal:usize,pts:i64,rgba:Vec<u8>}
struct Session{
 file:File,media:mp4::Mp4File,track:usize,order:Vec<i64>,
 decoder:TrackDecoder,packet:usize,ordinal:usize,flushed:bool,
 pending:VecDeque<craft_video::frame::VideoFrame>,cache:VecDeque<Saved>,bytes:usize,
 geometry:Option<(u32,u32)>,opens:u32,packets:u64,anchors:Vec<usize>,nal_len:usize,
}
impl Session{
 fn open(path:&Path)->Result<Self>{
  let file=source(path)?;let media=mp4_open(&file)?;
  let track=media.track_of_kind(TrackKind::Video).ok_or("no video track")?;
  let t=&media.tracks[track];
  if t.has_mixed_descriptions()||!t.edits.is_empty()||t.timescale==0{return Err("unsupported track contract".into())}
  let mut order:Vec<i64>=t.samples.iter().map(|s|s.pts).collect();order.sort_unstable();
  if order.is_empty()||order.windows(2).any(|w|w[0]>=w[1]){return Err("ambiguous presentation index".into())}
  let decoder=TrackDecoder::with_threads(&t.codec_params(),1)?;
  // Only AVC with no presentation reordering, one description and no roll groups.
  // Sync flag alone is not enough: validate an actual IDR packet before jumping.
  let extra=t.entries.first().map(|e|e.codec.extradata()).unwrap_or_default();
  let eligible=t.codec_params().codec==craft_media::CodecId::H264&&t.entries.len()==1&&t.sample_groups.is_empty()&&extra.len()>=5&&extra[0]==1&&t.samples.iter().all(|s|s.pts==s.dts)&&t.samples.windows(2).all(|s|s[0].dts<s[1].dts);
  let nal_len=if eligible{usize::from(extra[4]&3)+1}else{0};
  let anchors=if nal_len>0{t.samples.iter().enumerate().filter_map(|(i,s)|s.is_sync.then_some(i)).collect()}else{Vec::new()};
  Ok(Self{file,media,track,order,decoder,packet:0,ordinal:0,flushed:false,pending:VecDeque::new(),cache:VecDeque::new(),bytes:0,geometry:None,opens:1,packets:0,anchors,nal_len})
 }
 fn reset(&mut self,anchor:usize)->Result<()>{
  self.decoder=TrackDecoder::with_threads(&self.media.tracks[self.track].codec_params(),1)?;
  self.packet=anchor;self.ordinal=anchor;self.flushed=false;self.pending.clear();self.cache.clear();self.bytes=0;
  self.opens=self.opens.checked_add(1).ok_or("decoder counter overflow")?;Ok(())
 }
 fn anchor(&self,target:usize)->Result<usize>{
  let i=self.anchors.partition_point(|&n|n<=target);
  if i==0{return Ok(0)}
  let n=self.anchors[i-1];if n==0{return Ok(0)}
  if self.media.tracks[self.track].samples[n].size>MAX_PACKET{return Ok(0)}
  let packet=self.media.read_sample(&self.file,self.track,n)?;
  Ok(if idr(&packet,self.nal_len){n}else{0})
 }
 fn next(&mut self,packet_ceiling:u64)->Result<Option<craft_video::frame::VideoFrame>>{
  loop{
   if let Some(f)=self.pending.pop_front(){return Ok(Some(f))}
   let t=&self.media.tracks[self.track];
   if self.packet<t.samples.len(){
    if self.packets>=packet_ceiling{return Err("request decode budget exceeded".into())}
    let s=&t.samples[self.packet];if s.size>MAX_PACKET{return Err("packet exceeds budget".into())}
    let data=self.media.read_sample(&self.file,self.track,self.packet)?;
    self.pending.extend(self.decoder.decode(&data,s.pts)?);self.packet+=1;self.packets=self.packets.checked_add(1).ok_or("packet counter overflow")?;
   }else if !self.flushed{self.pending.extend(self.decoder.flush()?);self.flushed=true;}else{return Ok(None)}
   if self.pending.len()>32||self.pending.iter().try_fold(0u64,|n,f|n.checked_add(u64::from(f.width())*u64::from(f.height())*16)).is_none_or(|n|n>256*1024*1024){return Err("decoder output queue exceeds frame budget".into())}
  }
 }
 fn convert(&mut self,mut f:craft_video::frame::VideoFrame,n:usize,pts:i64)->Result<()>{
  let color=self.media.tracks[self.track].video().and_then(|v|v.color.as_ref());reconcile_709(&mut f,color)?;
  if f.draft||f.field_order!=craft_video::frame::FieldOrder::Progressive||f.sar.is_some_and(|(n,d)|n!=d||n==0){return Err("unsupported frame geometry or draft".into())}
  let(w,h)=(f.width(),f.height());if w==0||h==0||w>7680||h>4320{return Err("invalid geometry".into())}
  if self.geometry.is_some_and(|g|g!=(w,h)){return Err("geometry changed".into())}self.geometry=Some((w,h));
  let bytes=(w as usize).checked_mul(h as usize).and_then(|n|n.checked_mul(4)).ok_or("geometry overflow")?;
  if bytes>CACHE{return Err("frame exceeds cache budget".into())}
  while self.bytes+bytes>CACHE||self.cache.len()>=8{let old=self.cache.pop_front().ok_or("cache accounting")?;self.bytes-=old.rgba.len();}
  let v=craft_media_source::compositor_frame_within(f,craft_time::Tick::ZERO,256*1024*1024)?;
  let linear=v.to_linear_f32_with_limit(256*1024*1024)?;
  let mut rgba=Vec::new();rgba.try_reserve_exact(bytes)?;rgba.resize(bytes,0);craft_frame::linear_premul_to_srgb8(&linear,&mut rgba);
  self.bytes+=rgba.len();self.cache.push_back(Saved{ordinal:n,pts,rgba});Ok(())
 }
 fn prepare(&mut self,start:usize,count:usize)->Result<usize>{
  self.prepare_mode(start,count,true)
 }
 fn prepare_mode(&mut self,start:usize,count:usize,seek:bool)->Result<usize>{
  let end=start.checked_add(count).ok_or("ordinal overflow")?;
  if !(1..=8).contains(&count)||end>self.order.len(){return Err("invalid frame batch".into())}
  let miss=start<self.ordinal&&(start..end.min(self.ordinal)).any(|n|!self.cache.iter().any(|f|f.ordinal==n));
  let anchor=if seek&&(miss||start>self.ordinal.saturating_add(48)){self.anchor(start)?}else{0};
  if miss||anchor>self.ordinal.saturating_add(48){self.reset(anchor)?;}
  // If the indexed jump fails, retry from the certified sequential origin before publishing.
  let result=self.decode_range(start,end);
  if result.is_err()&&anchor>0{self.reset(0)?;self.decode_range(start,end)?;}else{result?;}
  let(w,h)=self.geometry.ok_or("missing geometry")?;let size=(w as usize)*(h as usize)*4;
  if size.checked_mul(count).is_none_or(|n|n>CACHE){return Err("batch exceeds cache budget".into())}
  for n in start..end{if !self.cache.iter().any(|f|f.ordinal==n){return Err("batch evicted".into())}}
  Ok(24+count*(8+size))
 }
 fn decode_range(&mut self,start:usize,end:usize)->Result<()>{
  let packet_ceiling=self.packets.checked_add(4096).ok_or("packet budget overflow")?;
  while self.ordinal<end{
   let f=self.next(packet_ceiling)?.ok_or("missing presentation frame")?;let n=self.ordinal;self.ordinal+=1;
   let pts=f.pts.ok_or("decoder PTS missing")?;if self.order.get(n).copied()!=Some(pts){return Err("presentation mismatch".into())}
   if n>=start{self.convert(f,n,pts)?;}
  }
  Ok(())
 }
 fn write_batch(&self,start:usize,count:usize,mut out:impl Write)->Result<()>{
  let(w,h)=self.geometry.ok_or("missing geometry")?;out.write_all(b"EDAV0001")?;
  for v in [count as u32,self.media.tracks[self.track].timescale,w,h]{out.write_all(&v.to_le_bytes())?;}
  for n in start..start+count{let f=self.cache.iter().find(|f|f.ordinal==n).ok_or("batch evicted")?;out.write_all(&f.pts.to_le_bytes())?;out.write_all(&f.rgba)?;}
  Ok(())
 }
}
/// Request 16 bytes LE: id:u64, ordinal:u32, count:u32. Count zero closes.
/// Reply 32 bytes: magic, id, payload length, decoder opens, packets decoded.
/// A failed request terminates the process; no partial successful reply.
const MAPPED_BYTES:usize=CACHE+24+8*8;
pub fn serve(path:&Path)->Result<()>{serve_mode(path,None)}
pub fn serve_mapped(path:&Path,region:&Path)->Result<()>{
 let file=OpenOptions::new().read(true).write(true).open(region)?;
 if !file.metadata()?.is_file()||file.metadata()?.len()!=MAPPED_BYTES as u64{return Err("invalid shared region size".into())}
 // SAFETY: trusted parent creates fixed-size region; child is sole writer.
 // Parent never reads until reply, and cannot issue the next request while borrowed.
 let mut map=unsafe{memmap2::MmapOptions::new().len(MAPPED_BYTES).map_mut(&file)?};
 serve_mode(path,Some(&mut map))
}
fn serve_mode(path:&Path,mut map:Option<&mut [u8]>)->Result<()>{
 let mut s=Session::open(path)?;let mut input=io::stdin().lock();let mut output=BufWriter::new(io::stdout().lock());let mut last=0u64;
 loop{
  let mut b=[0u8;16];match input.read_exact(&mut b){Ok(())=>{},Err(e) if e.kind()==io::ErrorKind::UnexpectedEof=>return Ok(()),Err(e)=>return Err(e.into())}
  let id=u64::from_le_bytes(b[..8].try_into()?);let start=u32::from_le_bytes(b[8..12].try_into()?)as usize;let count=u32::from_le_bytes(b[12..].try_into()?)as usize;
  if id<=last{return Err("nonmonotonic request id".into())}last=id;if count==0{return Ok(())}
  let n=s.prepare(start,count)?;
  if let Some(region)=map.as_deref_mut(){
   let mut slot=region.get_mut(..n).ok_or("mapping capacity")?;
   s.write_batch(start,count,&mut slot)?;if !slot.is_empty(){return Err("short mapping write".into())}
   std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
  }
  output.write_all(if map.is_some(){b"EDMS0001"}else{b"EDPS0001"})?;output.write_all(&id.to_le_bytes())?;output.write_all(&u32::try_from(n)?.to_le_bytes())?;output.write_all(&s.opens.to_le_bytes())?;output.write_all(&s.packets.to_le_bytes())?;
  if map.is_none(){s.write_batch(start,count,&mut output)?;}output.flush()?;
 }
}
