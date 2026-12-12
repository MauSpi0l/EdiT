//! Native baseline: progressive 8-bit YUV420 Y4M and PCM16 WAV at 48 kHz.
use douno_core::{Result,SR};
use std::{fs::File,io::{BufRead,BufReader,Read,Seek,SeekFrom,Write},path::Path};
const MAX_PIXELS:usize=7680*4320;
const MAX_SECONDS:u64=1800;
fn line(r:&mut impl BufRead)->Result<Vec<u8>>{let mut s=Vec::new();let n=(&mut *r).take(1024).read_until(b'\n',&mut s)?;if n>0&&!s.ends_with(b"\n"){return Err("invalid or oversized Y4M header".into())}Ok(s)}
pub struct Y4m {reader:BufReader<File>,pub width:usize,pub height:usize,pub fps_num:u64,pub fps_den:u64,offsets:Vec<u64>,size:usize}
impl Y4m {
 pub fn open(path:&Path)->Result<Self>{Self::open_mode(path,false)}
 pub fn open_strict(path:&Path)->Result<Self>{Self::open_mode(path,true)}
 fn open_mode(path:&Path,strict:bool)->Result<Self>{let f=File::open(path)?;let len=f.metadata()?.len();let mut reader=BufReader::new(f);let hdr=line(&mut reader)?;let text=std::str::from_utf8(&hdr)?;let mut tokens=text.split_whitespace();if tokens.next()!=Some("YUV4MPEG2"){return Err("not Y4M".into())}let(mut w,mut h,mut rate,mut progressive,mut chroma)=(0usize,0usize,(0u64,0u64),false,false);
  for t in tokens{if let Some(v)=t.strip_prefix('W'){w=v.parse()?}else if let Some(v)=t.strip_prefix('H'){h=v.parse()?}else if let Some(v)=t.strip_prefix('F'){let(a,b)=v.split_once(':').ok_or("bad Y4M fps")?;rate=(a.parse()?,b.parse()?)}else if t.starts_with('I'){progressive=t=="Ip"}else if t.starts_with('C'){chroma=matches!(t,"C420"|"C420jpeg");}else if t.starts_with('A') && !matches!(t,"A1:1"|"A0:0"){return Err("non-square pixel aspect unsupported".into())}}
  let pixels=w.checked_mul(h).ok_or("Y4M dimensions overflow")?;if w==0||h==0||w%2!=0||h%2!=0||pixels>MAX_PIXELS||!progressive||!chroma||rate.0==0||rate.1==0||rate.0>120_000||rate.1>100_000||rate.0>120*rate.1{return Err("unsupported Y4M profile (progressive 8-bit C420/C420jpeg only)".into())}let size=pixels+pixels/2;let mut offsets=Vec::new();loop{let frame=line(&mut reader)?;if frame.is_empty(){break}if !(frame==b"FRAME\n"||(!strict&&frame.starts_with(b"FRAME "))){return Err("bad Y4M frame header".into())}let start=reader.stream_position()?;let end=start.checked_add(size as u64).ok_or("frame overflow")?;if end>len{return Err("truncated Y4M frame".into())}offsets.push(start);if offsets.len() as u64*rate.1>=MAX_SECONDS*rate.0{return Err("Y4M duration limit <30 min".into())}reader.seek(SeekFrom::Start(end))?;}
  if offsets.is_empty(){return Err("empty Y4M".into())}Ok(Self{reader,width:w,height:h,fps_num:rate.0,fps_den:rate.1,offsets,size})
 }
 pub fn duration(&self)->u64{((self.offsets.len() as u128*SR as u128*self.fps_den as u128)/self.fps_num as u128)as u64}
 pub fn frame_count(&self)->usize{self.offsets.len()}
 pub fn frame_at(&mut self,sample:u64,buf:&mut Vec<u8>)->Result<()>{let i=((sample as u128*self.fps_num as u128)/(SR as u128*self.fps_den as u128))as usize;self.read_ordinal(i,buf)}
 pub fn read_ordinal(&mut self,i:usize,buf:&mut Vec<u8>)->Result<()>{let start=*self.offsets.get(i).ok_or("sample outside Y4M")?;self.reader.seek(SeekFrom::Start(start))?;buf.resize(self.size,0);self.reader.read_exact(buf)?;Ok(())}
}
pub fn is_y4m(p:&Path)->bool{p.extension().is_some_and(|s|s.eq_ignore_ascii_case("y4m"))}
pub fn is_wav(p:&Path)->bool{p.extension().is_some_and(|s|s.eq_ignore_ascii_case("wav"))}
pub struct Pcm {pub channels:u16,pub data:Vec<i16>}
impl Pcm {pub fn frames(&self)->usize{self.data.len()/self.channels as usize}pub fn mono(&self)->Vec<f32>{self.data.chunks_exact(self.channels as usize).map(|c|c.iter().map(|&v|v as f32/32768.).sum::<f32>()/self.channels as f32).collect()}}
fn u16le(b:&[u8])->u16{u16::from_le_bytes([b[0],b[1]])}fn u32le(b:&[u8])->u32{u32::from_le_bytes([b[0],b[1],b[2],b[3]])}
fn wav_layout(p:&Path)->Result<(File,u16,u64)>{let mut f=File::open(p)?;let len=f.metadata()?.len();let mut h=[0;12];f.read_exact(&mut h)?;if &h[..4]!=b"RIFF"||&h[8..]!=b"WAVE"{return Err("not RIFF/WAVE".into())}let limit=8+u32le(&h[4..8])as u64;if limit>len||limit<12{return Err("invalid RIFF size".into())}let mut fmt=None;let mut data=None;
 while f.stream_position()?+8<=limit{let mut c=[0;8];f.read_exact(&mut c)?;let size=u32le(&c[4..])as u64;let start=f.stream_position()?;let end=start.checked_add(size+size%2).ok_or("WAV overflow")?;if end>limit{return Err("truncated WAV chunk".into())}if &c[..4]==b"fmt "{if size<16{return Err("short WAV format".into())}let mut b=[0;16];f.read_exact(&mut b)?;let ch=u16le(&b[2..4]);if u16le(&b[..2])!=1||!matches!(ch,1|2)||u32le(&b[4..8])!=SR as u32||u16le(&b[14..16])!=16||u16le(&b[12..14])!=ch*2||u32le(&b[8..12])!=SR as u32*ch as u32*2{return Err("native WAV requires PCM16, 48 kHz, mono/stereo".into())}fmt=Some(ch);}else if &c[..4]==b"data"{if data.is_some(){return Err("multiple WAV data chunks".into())}data=Some((start,size));}f.seek(SeekFrom::Start(end))?;}
 let channels=fmt.ok_or("missing WAV fmt")?;let(start,size)=data.ok_or("missing WAV data")?;if size==0||size%(channels as u64*2)!=0||size>=MAX_SECONDS*SR*channels as u64*2{return Err("invalid WAV duration/alignment".into())}f.seek(SeekFrom::Start(start))?;Ok((f,channels,size))}

/// Block-based conversion inspired by FilmCraft media/wav.rs. Retain the
/// original PCM16 validation and avoid a second file-sized interleaved buffer.
pub fn wav_mono48(p: &Path) -> Result<Vec<f32>> {
    let (mut file,channels,mut remaining)=wav_layout(p)?;
    let stride=usize::from(channels)*2;
    let mut output=Vec::with_capacity(usize::try_from(remaining)?/stride);
    let mut bytes=[0u8;4096*4];
    while remaining>0 {
        let n=remaining.min((4096*stride) as u64) as usize;
        file.read_exact(&mut bytes[..n])?;
        output.extend(bytes[..n].chunks_exact(stride).map(|frame|{
            frame.chunks_exact(2).map(|b|i16::from_le_bytes([b[0],b[1]]) as f32/32768.)
                .sum::<f32>()/f32::from(channels)
        }));
        remaining-=n as u64;
    }
    Ok(output)
}

pub fn read_wav(p:&Path)->Result<Pcm>{let(f,channels,size)=wav_layout(p)?;let mut r=BufReader::new(f);let mut samples=Vec::with_capacity((size/2)as usize);let mut buf=[0u8;8192];let mut remain=size;while remain>0{let n=remain.min(buf.len()as u64)as usize;r.read_exact(&mut buf[..n])?;samples.extend(buf[..n].chunks_exact(2).map(|b|i16::from_le_bytes([b[0],b[1]])));remain-=n as u64;}Ok(Pcm{channels,data:samples})}
pub fn write_wav(w:&mut impl Write,pcm:&Pcm,frames:usize)->Result<()>{if !matches!(pcm.channels,1|2){return Err("unsupported channel count".into())}let count=frames.checked_mul(pcm.channels as usize).ok_or("audio size overflow")?;let size=u32::try_from(count.checked_mul(2).ok_or("audio size overflow")?)?;let riff=size.checked_add(36).ok_or("RIFF overflow")?;w.write_all(b"RIFF")?;w.write_all(&riff.to_le_bytes())?;w.write_all(b"WAVEfmt ")?;w.write_all(&16u32.to_le_bytes())?;w.write_all(&1u16.to_le_bytes())?;w.write_all(&pcm.channels.to_le_bytes())?;w.write_all(&(SR as u32).to_le_bytes())?;w.write_all(&(SR as u32*pcm.channels as u32*2).to_le_bytes())?;w.write_all(&(pcm.channels*2).to_le_bytes())?;w.write_all(&16u16.to_le_bytes())?;w.write_all(b"data")?;w.write_all(&size.to_le_bytes())?;let mut buf=Vec::with_capacity(8192);for i in 0..count{buf.extend_from_slice(&pcm.data.get(i).copied().unwrap_or(0).to_le_bytes());if buf.len()>=8192{w.write_all(&buf)?;buf.clear();}}w.write_all(&buf)?;Ok(())}
pub fn gray(path:&Path)->Result<Vec<u8>>{let mut v=Y4m::open(path)?;let mut frame=Vec::new();let mut result=Vec::new();for sample in (0..v.duration()).step_by((SR/5)as usize){v.frame_at(sample,&mut frame)?;for y in 0..54{for x in 0..96{result.push(frame[(y*v.height/54)*v.width+x*v.width/96]);}}}Ok(result)}

#[cfg(test)]mod tests{use super::*;use std::io::Cursor;
 fn temp(ext:&str)->std::path::PathBuf{std::env::temp_dir().join(format!("native-media-{}-{}.{ext}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()))}
 #[test]
 fn block_mono_matches_pcm_at_block_boundaries(){
    for channels in [1u16,2]{
        let p=temp("wav");
        let pcm=Pcm{channels,data:(0..8193*usize::from(channels)).map(|i|(i*257) as i16).collect()};
        let mut bytes=Cursor::new(Vec::new());
        write_wav(&mut bytes,&pcm,8193).unwrap();
        let mut bytes=bytes.into_inner();
        std::fs::write(&p,&bytes).unwrap();
        assert_eq!(crate::audio_with(&p,false).unwrap(),read_wav(&p).unwrap().mono());
        bytes.pop();
        std::fs::write(&p,bytes).unwrap();
        assert!(crate::audio_with(&p,false).is_err());
        std::fs::remove_file(p).unwrap();
    }
 }
 #[test]fn wav_roundtrip(){let p=temp("wav");let pcm=Pcm{channels:2,data:vec![100,-100,32767,-32768]};let mut bytes=Cursor::new(Vec::new());write_wav(&mut bytes,&pcm,2).unwrap();std::fs::write(&p,bytes.into_inner()).unwrap();let got=read_wav(&p).unwrap();assert_eq!(got.channels,2);assert_eq!(got.data,pcm.data);std::fs::remove_file(p).unwrap();}
 #[test]fn y4m_index(){let p=temp("y4m");let mut b=b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n".to_vec();b.extend([16,20,30,40,128,128]);b.extend(b"FRAME\n");b.extend([40,30,20,16,128,128]);std::fs::write(&p,b).unwrap();let mut v=Y4m::open(&p).unwrap();assert_eq!(v.duration(),3200);let mut f=Vec::new();v.frame_at(1600,&mut f).unwrap();assert_eq!(f[0],40);drop(v);std::fs::remove_file(p).unwrap();}
 #[test]fn truncated_y4m(){let p=temp("y4m");std::fs::write(&p,b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n123").unwrap();assert!(Y4m::open(&p).is_err());std::fs::remove_file(p).unwrap();}
}
