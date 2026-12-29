//! Optional native host: one ORT session per verified batch. Rust owns
//! buffers, preprocessing/packing, decoder and association. The compatible
//! route consumes verified, externally resized BGR bytes.
use douno_linear_render::{detector_native as d,multi_tracking as m};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{fs::{File,OpenOptions},io::{Read,BufReader,BufWriter,Write},path::Path,time::Instant,ffi::{c_char,c_void,CStr}};
#[link(name="edit_ort_bridge",kind="static")]
#[link(name="onnxruntime")]
unsafe extern "C"{
 fn edit_ort_open(model:*const u8,bytes:usize,threads:i32,input:*mut f32,output:*mut f32,err:*mut c_char,n:usize)->*mut c_void;
 fn edit_ort_run(s:*mut c_void,err:*mut c_char,n:usize)->i32;
 fn edit_ort_close(s:*mut c_void);
}
type R<T>=Result<T,Box<dyn std::error::Error>>;
struct Session(*mut c_void);
impl Drop for Session{fn drop(&mut self){unsafe{edit_ort_close(self.0)}}}
fn hex(b:&[u8])->String{format!("{:x}",Sha256::digest(b))}
fn bounded(path:&Path,limit:u64)->R<Vec<u8>>{let mut f=File::open(path)?.take(limit+1);let mut b=vec![];f.read_to_end(&mut b)?;if b.len()as u64>limit{return Err("file budget".into())}Ok(b)}
#[derive(Deserialize)]struct FrameIn{frame:u64,sha256:String,bgr_sha256:Option<String>,camera_shift:Option<[f64;2]>,#[serde(default)]cut:bool}
#[derive(Deserialize)]struct Manifest{source_sha256:String,width:usize,height:usize,frames:Vec<FrameIn>,target:Option<u8>,threads:i32,preparation:String,#[serde(default)]adaptive_motion:bool}
#[derive(Serialize)]struct Row{frame:u64,pixel_sha256:String,detections:Vec<m::Detection>,prepare_ms:f64,inference_ms:f64,decode_ms:f64,appearance_ms:f64}
fn ms(t:Instant)->f64{t.elapsed().as_secs_f64()*1000.}
fn err_string(e:&[c_char;512])->String{unsafe{CStr::from_ptr(e.as_ptr())}.to_string_lossy().into_owned()}
fn hist(rgb:&[u8],w:usize,h:usize,b:[f64;4])->Option<Vec<f64>>{
 let mut x=(b[0]*w as f64).floor().max(0.)as usize;let mut y=(b[1]*h as f64).floor().max(0.)as usize;
 let x1=((b[0]+b[2])*w as f64).ceil().min(w as f64)as usize;let y1=((b[1]+b[3])*h as f64).ceil().min(h as f64)as usize;
 if x>=x1||y>=y1{return None}let dx=(x1-x)/8;let dy=(y1-y)/8;x+=dx;y+=dy;let cw=x1-dx-x;let ch=y1-dy-y;
 if cw==0||ch==0{return None}let mut out=vec![0.;64];
 // True area-weighted 8x8 RGB samples. Unlike OpenCV, ties are rounded
 // independently. Appearance/association parity must be tested separately.
 for j in 0..8{for i in 0..8{
 let l=i as f64*cw as f64/8.;let r=(i+1)as f64*cw as f64/8.;let t=j as f64*ch as f64/8.;let bot=(j+1)as f64*ch as f64/8.;
 let mut s=[0.;3];for yy in t.floor()as usize..(bot.ceil()as usize).min(ch){for xx in l.floor()as usize..(r.ceil()as usize).min(cw){
 let a=(r.min(xx as f64+1.)-l.max(xx as f64)).max(0.)*(bot.min(yy as f64+1.)-t.max(yy as f64)).max(0.);
 let p=((y+yy)*w+x+xx)*3;for k in 0..3{s[k]+=a*rgb[p+k]as f64}
 }}let area=(r-l)*(bot-t);let q=s.map(|v|((v/area).round().clamp(0.,255.)as usize)/64);out[q[0]*16+q[1]*4+q[2]]+=1./64.;
 }}Some(out)
}
fn regional(rgb:&[u8],w:usize,h:usize,b:[f64;4])->Option<Vec<Vec<f64>>>{
 if b[2]*(w as f64)<4.||b[3]*(h as f64)<4.{return None}
 (0..4).map(|k|hist(rgb,w,h,[b[0]+(k%2)as f64*b[2]/2.,b[1]+(k/2)as f64*b[3]/2.,b[2]/2.,b[3]/2.])).collect()
}
fn run()->R<()>{
 let a:Vec<_>=std::env::args().skip(1).collect();if a.len()!=5{return Err("usage: edit-native-detector MODEL SHA256 MANIFEST PACKED NEW_OUT".into())}
 let model=bounded(Path::new(&a[0]),32*1024*1024)?;if hex(&model)!=a[1]{return Err("model identity".into())}
 let q:Manifest=serde_json::from_slice(&bounded(Path::new(&a[2]),1024*1024)?)?;
 let(w,h)=(q.width,q.height);if !(3..=192).contains(&w)||!(3..=192).contains(&h)||q.frames.is_empty()||q.frames.len()>600||q.source_sha256.len()!=64||!q.source_sha256.bytes().all(|x|x.is_ascii_hexdigit())||q.target.is_some_and(|x|x>=80){return Err("manifest budget".into())}
 let compatible=match q.preparation.as_str(){"compatible"=>true,"native"|"staged"=>false,_=>return Err("preparation".into())};
 let ratio=(416./w as f64).min(416./h as f64);let(nw,nh)=(((w as f64*ratio)as usize).max(1),((h as f64*ratio)as usize).max(1));
 let mut rgb=vec![0u8;w*h*3];let mut bgr=vec![0u8;if compatible{nw*nh*3}else{0}];let mut tensor=vec![0f32;d::TENSOR];let mut raw=vec![0f32;d::HEAD];
 let f=File::open(&a[3])?;let expected=(rgb.len()+bgr.len())as u64*q.frames.len()as u64;if f.metadata()?.len()!=expected{return Err("packed size".into())}
 let mut file=BufReader::new(f);let mut err=[0 as c_char;512];let init=Instant::now();
 let session=Session(unsafe{edit_ort_open(model.as_ptr(),model.len(),q.threads,tensor.as_mut_ptr(),raw.as_mut_ptr(),err.as_mut_ptr(),err.len())});
 if session.0.is_null(){return Err(err_string(&err).into())}let init_ms=ms(init);
 // Warm one inference with the first verified input, excluded from stage timings.
 let mut rows=vec![];let mut frames=vec![];let total=Instant::now();let mut previous:Option<u64>=None;
 for (i,f) in q.frames.iter().enumerate(){
 if previous.is_some_and(|p|f.frame<=p){return Err("frame order".into())}previous=Some(f.frame);
 file.read_exact(&mut rgb)?;if hex(&rgb)!=f.sha256{return Err("pixel identity".into())}
 if compatible{file.read_exact(&mut bgr)?;if f.bgr_sha256.as_deref()!=Some(hex(&bgr).as_str()){return Err("BGR identity".into())}}else if f.bgr_sha256.is_some(){return Err("unexpected BGR".into())}
 let t=Instant::now();if compatible{d::pack_bgr(&bgr,nw,nh,&mut tensor)?;}else if q.preparation=="staged"{d::prepare_staged(&rgb,w,h,&mut tensor)?;}else{d::prepare(&rgb,w,h,&mut tensor)?;}let prep=ms(t);
 if i==0&&unsafe{edit_ort_run(session.0,err.as_mut_ptr(),err.len())}!=0{return Err(err_string(&err).into())}
 let t=Instant::now();if unsafe{edit_ort_run(session.0,err.as_mut_ptr(),err.len())}!=0{return Err(err_string(&err).into())}let infer=ms(t);
 let t=Instant::now();let candidates=d::decode(&raw,w,h,ratio,0.10)?;let dec=ms(t);
 let t=Instant::now();let detections:Vec<_>=candidates.into_iter().filter(|v|q.target.is_none_or(|c|c as usize==v.class_id)).map(|v|m::Detection{bbox:v.bbox,class_id:v.class_id as u8,confidence:v.confidence,appearance:hist(&rgb,w,h,v.bbox),regions:regional(&rgb,w,h,v.bbox)}).collect();let ap=ms(t);
 frames.push(m::Frame{frame:f.frame,detections:detections.clone(),camera_shift:f.camera_shift,cut:f.cut,flow_supported:false});
 rows.push(Row{frame:f.frame,pixel_sha256:f.sha256.clone(),detections,prepare_ms:prep,inference_ms:infer,decode_ms:dec,appearance_ms:ap});
 }
 let t=Instant::now();let tracking=m::run(&m::Request{source_sha256:q.source_sha256.clone(),frames,geometry_only:false,directional:true,multidirectional:true,adaptive_motion:q.adaptive_motion})?;let association_ms=ms(t);
 let output=serde_json::json!({"scope":"native ORT batch; compatible BGR supplied by verified caller; appearance experimental","source_sha256":q.source_sha256,"model_sha256":a[1],"preparation":q.preparation,"init_ms":init_ms,"batch_wall_ms_including_warmup":ms(total),"association_ms":association_ms,"rows":rows,"tracking":tracking,"applied":false});
 let mut f=BufWriter::new(OpenOptions::new().write(true).create_new(true).open(&a[4])?);serde_json::to_writer(&mut f,&output)?;f.flush()?;Ok(())
}
fn main(){if let Err(e)=run(){eprintln!("{e}");std::process::exit(1)}}
