//! E10 + C4. Seek directly in managed PCM24 WAV at 48 kHz,
//! 1-16 channels (multichannel preserved interleaved; the stereo
//! downmix for the mix lives declared in `native::downmix_estereo`).
//! Conversion uses exact signed integer scaling; no resampling.
use douno_core::Result;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn u16le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn layout(f: &mut File) -> Result<(u64, u64, u16, u32)> {
    let mut h = [0; 12];
    f.read_exact(&mut h)?;
    let end = 8 + u64::from(u32le(&h[4..]));
    if &h[..4] != b"RIFF" || &h[8..] != b"WAVE" || end != f.metadata()?.len() {
        return Err("RIFF truncado o no compatible".into());
    }
    let mut fmt: Option<(u16, u32)> = None;
    let mut data = None;
    let mut chunks = 0;
    while f.stream_position()? < end {
        chunks += 1;
        if chunks > 4096 {
            return Err("Exceso de bloques WAV".into());
        }
        let mut hdr = [0; 8];
        f.read_exact(&mut hdr)?;
        let n = u64::from(u32le(&hdr[4..]));
        let offset = f.stream_position()?;
        let next = offset + n + (n % 2);
        if next > end {
            return Err("Bloque WAV truncado".into());
        }
        match &hdr[..4] {
            b"fmt " => {
                if fmt.is_some() || n < 16 {
                    return Err("Formato WAV inválido".into());
                }
                let mut b = [0; 40];
                f.read_exact(&mut b[..n.min(40) as usize])?;
                let canales = u16le(&b[2..]);
                let extended = u16le(&b) == 65534
                    && n >= 40
                    && u16le(&b[16..]) == 22
                    && u16le(&b[18..]) == 24
                    && b[24..] == [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];
                if !(u16le(&b) == 1 || extended)
                    || !(1..=16).contains(&canales)
                    || u32le(&b[4..]) != 48000
                    || u32le(&b[8..]) != 48000 * u32::from(canales) * 3
                    || u16le(&b[12..]) != canales * 3
                    || u16le(&b[14..]) != 24
                {
                    return Err("Se requiere PCM24 1-16 canales a 48 kHz".into());
                }
                fmt = Some((canales, if extended { u32le(&b[20..]) } else { 0 }));
            }
            b"data" => {
                if data.is_some() || n == 0 {
                    return Err("Datos PCM desalineados".into());
                }
                data = Some((offset, n));
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(next))?;
    }
    let (canales, mascara) = fmt.ok_or("Falta formato WAV")?;
    let (base, bytes) = data.ok_or("Faltan muestras")?;
    let stride = u64::from(canales) * 3;
    if bytes % stride != 0 {
        return Err("Datos PCM desalineados".into());
    }
    Ok((base, bytes / stride, canales, mascara))
}
/// Probe PCM24 sin decodificar: muestras por canal.
pub fn info(path:&Path)->Result<u64>{let mut f=File::open(path)?;Ok(layout(&mut f)?.1)}
/// Probe PCM24 completo: (muestras por canal, canales, máscara).
pub fn info_canales(path:&Path)->Result<(u64,u16,u32)>{let mut f=File::open(path)?;let(_,frames,canales,mascara)=layout(&mut f)?;Ok((frames,canales,mascara))}
pub fn decode(
    path: &Path,
    first: u64,
    count: u64,
    out: &mut impl Write,
    cancel: impl Fn() -> bool,
) -> Result<()> {
    let mut f = File::open(path)?;
    let (base, total, canales, _) = layout(&mut f)?;
    if count == 0 || first.checked_add(count).is_none_or(|end| end > total) {
        return Err("Intervalo PCM fuera de rango".into());
    }
    let stride = u64::from(canales) * 3;
    f.seek(SeekFrom::Start(base + first * stride))?;
    let mut input = vec![0u8; 4096 * stride as usize];
    let mut output = vec![0u8; 4096 * usize::from(canales) * 4];
    let mut left = count;
    while left > 0 {
        if cancel() {
            return Err("Cancelado".into());
        }
        let n = left.min(4096) as usize;
        f.read_exact(&mut input[..stride as usize * n])?;
        for (v, dst) in input[..stride as usize * n]
            .chunks_exact(3)
            .zip(output.chunks_exact_mut(4))
        {
            let signed = i32::from_le_bytes([0, v[0], v[1], v[2]]) >> 8;
            dst.copy_from_slice(&(signed as f32 / 8388608.).to_le_bytes());
        }
        out.write_all(&output[..usize::from(canales) * 4 * n])?;
        left -= n as u64;
    }
    Ok(())
}

/// Explicit uncompressed PCM sample storage. No inferred endian or packing.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PcmFormat{I16Le,I16Be,I24Le,I24Be,I32Le,I32Be,F32Le,F32Be}
impl PcmFormat{fn width(self)->usize{match self{Self::I16Le|Self::I16Be=>2,Self::I24Le|Self::I24Be=>3,_=>4}}}
/// Convert interleaved whole sample frames into caller-owned f32 workspace.
/// Channel order and sample rate are unchanged. Float PCM is not silently clipped.
pub fn unpack_interleaved(src:&[u8],dst:&mut[f32],channels:usize,format:PcmFormat)->Result<usize>{
 let w=format.width();
 if !(1..=32).contains(&channels)||!src.len().is_multiple_of(w * channels)||dst.len()!=src.len()/w{return Err("Invalid PCM layout".into());}
 for (x,y) in src.chunks_exact(w).zip(dst.iter_mut()){
  use PcmFormat::*;
  *y=match format{
   I16Le=>i16::from_le_bytes(x.try_into()?)as f32/32768.,
   I16Be=>i16::from_be_bytes(x.try_into()?)as f32/32768.,
   I24Le=>(i32::from_le_bytes([0,x[0],x[1],x[2]])>>8)as f32/8388608.,
   I24Be=>(i32::from_be_bytes([x[0],x[1],x[2],0])>>8)as f32/8388608.,
   I32Le=>i32::from_le_bytes(x.try_into()?)as f32/2147483648.,
   I32Be=>i32::from_be_bytes(x.try_into()?)as f32/2147483648.,
   F32Le=>f32::from_le_bytes(x.try_into()?),
   F32Be=>f32::from_be_bytes(x.try_into()?),
  };
  if !y.is_finite(){return Err("Non-finite PCM sample".into());}
 }
 Ok(dst.len()/channels)
}
#[test]fn pcm_packing_vectors(){
 let mut out=[0.;2];assert_eq!(unpack_interleaved(&[0,0,128,255,255,127],&mut out,2,PcmFormat::I24Le).unwrap(),1);
 assert_eq!(out,[-1.,8388607./8388608.]);
 unpack_interleaved(&[128,0,0,127,255,255],&mut out,2,PcmFormat::I24Be).unwrap();
 assert_eq!(out,[-1.,8388607./8388608.]);
 assert!(unpack_interleaved(&f32::NAN.to_le_bytes(),&mut out[..1],1,PcmFormat::F32Le).is_err());
}

/// Native managed PCM24 stereo loop, in absolute 48k sample coordinates.
/// Reuses one file and bounded buffers across wrap points. No provider calls.
pub fn decode_loop(path:&Path,first:u64,count:u64,out:&mut impl Write,cancel:impl Fn()->bool)->Result<()>{
 let mut f=File::open(path)?;let(base,total,canales,_)=layout(&mut f)?;
 if count==0||count>7200*48000{return Err("Invalid PCM loop range".into());}
 let stride=u64::from(canales)*3;
 let mut position=first%total;let mut remaining=count;
 let mut input=vec![0u8;4096*stride as usize];let mut output=vec![0u8;4096*usize::from(canales)*4];
 while remaining>0{
  if cancel(){return Err("Cancelled".into());}
  let n=remaining.min(total-position).min(4096)as usize;
  f.seek(SeekFrom::Start(base+position*stride))?;
  f.read_exact(&mut input[..stride as usize*n])?;
  for (v,dst) in input[..stride as usize*n].chunks_exact(3).zip(output.chunks_exact_mut(4)){
   let signed=i32::from_le_bytes([0,v[0],v[1],v[2]])>>8;
   dst.copy_from_slice(&(signed as f32/8388608.).to_le_bytes());
  }
  out.write_all(&output[..usize::from(canales)*4*n])?;remaining-=n as u64;position=(position+n as u64)%total;
 }Ok(())
}
/// Escritor PCM24 multicanal exacto (C4): máscara WAVE declarada
/// en fmt extensible si canales>2; sin saturación silenciosa.
pub fn write_multicanal(w:&mut impl Write,samples:&[f32],canales:u16,mascara:u32)->Result<()>{
 if !(1..=16).contains(&canales)||samples.is_empty()||!samples.len().is_multiple_of(usize::from(canales))||samples.iter().any(|&v|!v.is_finite()||!(-1.0..=1.0).contains(&v)){return Err("Invalid PCM24 output".into());}
 let size=u32::try_from(samples.len().checked_mul(3).ok_or("PCM24 size overflow")?)?;
 let extensible=canales>2;
 let fmt_size=if extensible{40}else{16};
 let riff=size.checked_add(20+fmt_size).ok_or("RIFF overflow")?;
 w.write_all(b"RIFF")?;w.write_all(&riff.to_le_bytes())?;w.write_all(b"WAVEfmt ")?;
 w.write_all(&fmt_size.to_le_bytes())?;
 w.write_all(&(if extensible{65534u16}else{1}).to_le_bytes())?;
 w.write_all(&canales.to_le_bytes())?;
 w.write_all(&48000u32.to_le_bytes())?;
 w.write_all(&(48000*u32::from(canales)*3).to_le_bytes())?;
 w.write_all(&(canales*3).to_le_bytes())?;w.write_all(&24u16.to_le_bytes())?;
 if extensible{
  w.write_all(&22u16.to_le_bytes())?;w.write_all(&24u16.to_le_bytes())?;
  w.write_all(&mascara.to_le_bytes())?;
  w.write_all(&[1,0,0,0,0,0,16,0,128,0,0,170,0,56,155,113])?;
 }
 w.write_all(b"data")?;w.write_all(&size.to_le_bytes())?;
 let mut buf=[0u8;4096*3];
 for block in samples.chunks(4096){
  for (&v,dst) in block.iter().zip(buf.chunks_exact_mut(3)){
   let n=(f64::from(v)*8388608.).round().clamp(-8388608.,8388607.) as i32;
   dst.copy_from_slice(&n.to_le_bytes()[..3]);
  }w.write_all(&buf[..block.len()*3])?;
 }Ok(())
}
/// Admission check for the exact managed format. No decoding or provider call.
pub fn supports_loop(path:&Path)->bool{
 File::open(path).ok().and_then(|mut f|layout(&mut f).ok()).is_some()
}
/// Exact packed 24-bit stereo WAVE writer. No silent saturation or padding.
pub fn write_stereo(w:&mut impl Write,samples:&[f32])->Result<()>{
 if samples.is_empty()||!samples.len().is_multiple_of(2)||samples.iter().any(|&v|!v.is_finite()||!(-1.0..=1.0).contains(&v)){return Err("Invalid PCM24 output".into());}
 let size=u32::try_from(samples.len().checked_mul(3).ok_or("PCM24 size overflow")?)?;
 let riff=size.checked_add(36).ok_or("RIFF overflow")?;
 w.write_all(b"RIFF")?;w.write_all(&riff.to_le_bytes())?;w.write_all(b"WAVEfmt ")?;
 w.write_all(&16u32.to_le_bytes())?;w.write_all(&1u16.to_le_bytes())?;w.write_all(&2u16.to_le_bytes())?;
 w.write_all(&48000u32.to_le_bytes())?;w.write_all(&288000u32.to_le_bytes())?;
 w.write_all(&6u16.to_le_bytes())?;w.write_all(&24u16.to_le_bytes())?;w.write_all(b"data")?;w.write_all(&size.to_le_bytes())?;
 let mut buf=[0u8;4096*3];
 for block in samples.chunks(4096){
  for (&v,dst) in block.iter().zip(buf.chunks_exact_mut(3)){
   let n=(f64::from(v)*8388608.).round().clamp(-8388608.,8388607.) as i32;
   dst.copy_from_slice(&n.to_le_bytes()[..3]);
  }w.write_all(&buf[..block.len()*3])?;
 }Ok(())
}
#[test]fn native_pcm24_loop_roundtrip(){
 let path=std::env::temp_dir().join(format!("native-pcm24-loop-{}-{}.wav",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
 let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&path).unwrap();
 write_stereo(&mut f,&[0.25,-0.25,0.5,-0.5,0.75,-0.75]).unwrap();drop(f);
 assert!(supports_loop(&path));let mut raw=Vec::new();decode_loop(&path,2,5,&mut raw,||false).unwrap();
 let x:Vec<f32>=raw.chunks_exact(4).map(|v|f32::from_le_bytes(v.try_into().unwrap())).collect();
 assert_eq!(x,[0.75,-0.75,0.25,-0.25,0.5,-0.5,0.75,-0.75,0.25,-0.25]);
 assert!(decode_loop(&path,0,1,&mut Vec::new(),||true).is_err());std::fs::remove_file(path).unwrap();
}
