//! Optional local CPU ONNX inference. One session, bounded segment buffers, no downloads at runtime.
#![forbid(unsafe_code)]
use std::{fs::{self,File},io::{self,Read,Write,Seek,SeekFrom,BufWriter},path::Path,time::Instant};
use ort::{session::Session,value::Tensor};
const N:usize=343980;const O:usize=N/4;const H:usize=N-O;
const NAMES:[&str;6]=["drums","bass","other","vocals","guitar","piano"];
type R<T>=Result<T,Box<dyn std::error::Error>>;
fn bad(s:&str)->Box<dyn std::error::Error>{io::Error::other(s).into()}
fn run(model:&Path,input:&Path,out:&Path,profile:&str)->R<()>{
 if !matches!(profile,"baseline"|"context"){return Err(bad("unknown inference profile"))}
 let pad=if profile=="context"{O}else{0};
 let md=fs::metadata(model)?;if !md.is_file()||md.len()==0||md.len()>512*1024*1024{return Err(bad("model size outside budget"))}
 let weights=fs::read(model)?;let mut session=Session::builder()?.with_intra_threads(2)?.with_inter_threads(1)?.commit_from_memory(&weights)?;
 if session.inputs.len()!=1||session.inputs[0].name!="mix"||session.outputs.len()!=1||session.outputs[0].name!="stems"{return Err(bad("ONNX names mismatch"))}
 let mut f=File::open(input)?;let bytes=f.metadata()?.len();if bytes%8!=0||bytes==0||bytes/8>44100*601{return Err(bad("invalid input duration"))}let n=(bytes/8)as usize;let extent=n+2*pad;
 let mut peak=0f32;let mut buf=[0u8;65536];loop{let nr=f.read(&mut buf)?;if nr==0{break}if nr%4!=0{return Err(bad("unaligned PCM"))}for b in buf[..nr].chunks_exact(4){let v=f32::from_le_bytes(b.try_into().unwrap());if !v.is_finite()||v.abs()>32.{return Err(bad("invalid PCM"))}peak=peak.max(v.abs());}}
 let gain=peak.max(1.);fs::create_dir(out)?;
 let mut writers:Vec<_>=NAMES.iter().map(|s|File::create(out.join(format!("{s}.raw"))).map(BufWriter::new)).collect::<io::Result<_>>()?;
 let mut previous:Vec<Vec<f32>>=(0..6).map(|_|vec![0.;O*2]).collect();let mut at=0usize;let mut chunks=0;let timer=Instant::now();
 loop{
  let len=(extent-at).min(N);let last=at+len==extent;let begin=at.max(pad);let end=(at+len).min(pad+n);let mut planar=vec![0f32;2*N];
  if begin<end{f.seek(SeekFrom::Start((begin-pad)as u64*8))?;let mut raw=vec![0u8;(end-begin)*8];f.read_exact(&mut raw)?;for(i,b)in raw.chunks_exact(8).enumerate(){for ch in 0..2{planar[ch*N+begin-at+i]=f32::from_le_bytes(b[ch*4..ch*4+4].try_into().unwrap())/gain;}}}
  let tensor=Tensor::from_array(([1usize,2,N],planar.into_boxed_slice()))?;
  let outputs=session.run(ort::inputs!["mix"=>tensor])?;let (shape,values)=outputs["stems"].try_extract_tensor::<f32>()?;
  if &shape[..]!=[1,6,2,N as i64]||values.len()!=12*N||values.iter().any(|v|!v.is_finite()||v.abs()>32.){return Err(bad("ONNX output shape/value mismatch"))}
  let emit=if last{len}else{H};
  for s in 0..6{
   let mut encoded=Vec::with_capacity(emit*8);
   for i in 0..emit{if at+i<pad||at+i>=pad+n{continue}for ch in 0..2{let current=values[(s*2+ch)*N+i]*gain;let v=if at>0&&i<O{let t=i as f32/(O-1)as f32;let w=if profile=="context"{0.5-0.5*(std::f32::consts::PI*t).cos()}else{t};previous[s][2*i+ch]*(1.-w)+current*w}else{current};if !v.is_finite()||v.abs()>32.{return Err(bad("stem amplitude outside budget"))}encoded.extend_from_slice(&v.to_le_bytes());}}
   writers[s].write_all(&encoded)?;
   if !last{for i in 0..O{for ch in 0..2{previous[s][2*i+ch]=values[(s*2+ch)*N+H+i]*gain;}}}
  }
  chunks+=1;if last{break}at+=H;
 }
 for w in &mut writers{w.flush()?;w.get_ref().sync_all()?;}
 println!("{{\"provider\":\"ort_cpu_1_22\",\"profile\":\"{profile}\",\"frames\":{n},\"chunks\":{chunks},\"input_gain\":{gain},\"inference_ms\":{}}}",timer.elapsed().as_millis());Ok(())
}
fn main(){let a:Vec<_>=std::env::args_os().skip(1).collect();let result=if a.len()==3||a.len()==4{run(Path::new(&a[0]),Path::new(&a[1]),Path::new(&a[2]),a.get(3).and_then(|p|p.to_str()).unwrap_or("baseline"))}else{Err(bad("usage: edit-semantic-audio MODEL INPUT_44100_STEREO_F32 NEW_DIR"))};if let Err(e)=result{eprintln!("{e}");std::process::exit(1);}}
