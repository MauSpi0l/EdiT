//! Numeric scopes of the actual composed SDR preview (not source or calibrated HDR).
use super::*;
use douno_linear_render::filmcraft_scopes as fc;
pub fn read(j:&Path,frame:u64,out:&Path,r:&Runner)->Result<Value>{
 let stage=Temp::new(parent(out))?;let p=stage.0.join("scope.ppm");let receipt=sequence::proof(j,frame,480,&p,r)?;
 let mut value=summarize_ppm(&p)?;value["revision"]=receipt["revision"].clone();value["document_sha256"]=receipt["document_sha256"].clone();value["frame"]=json!(frame);save_new(out,&value)?;Ok(value)
}
pub(crate) fn summarize_ppm(p:&Path)->Result<Value>{summarize(p,false)}
pub(crate) fn summarize_visual(p:&Path)->Result<Value>{summarize(p,true)}
fn summarize(p:&Path,visual:bool)->Result<Value>{
 let bytes=fs::read(p)?;let mut lines=bytes.splitn(4,|&b|b==b'\n');
 if lines.next()!=Some(b"P6".as_slice()){return Err(err("Scope PPM"))}
 let size=std::str::from_utf8(lines.next().ok_or("Missing size")?)?;let dims:Vec<usize>=size.split_whitespace().map(str::parse).collect::<std::result::Result<_,_>>()?;
 if dims.len()!=2||dims.iter().any(|&v|v==0||v>480)||lines.next()!=Some(b"255".as_slice()){return Err(err("Scope geometry"))}
 let rgb=lines.next().ok_or("Missing pixels")?;let(w,h)=(dims[0],dims[1]);if rgb.len()!=w*h*3{return Err(err("Scope RGB length"))}
 let signal=fc::Signal::from_fn(w,h,|x,y|{let k=(y*w+x)*3;std::array::from_fn(|i|rgb[k+i]as f32/255.)});
 let stats=fc::summary::channel_stats(&signal,fc::Matrix::Bt709).ok_or("Empty scope")?;
 let params=if visual{fc::Params{rows:64,vector_size:63,..Default::default()}}else{fc::Params::default()};let histogram=fc::histogram(&signal,&params);let waveform=fc::waveform(&signal,fc::WaveformType::Luma,&params);let vectorscope=fc::vectorscope_yuv(&signal,&params);
 let mut value=json!({"grid":[w,h],"channels":stats,"histogram":histogram,"waveform":waveform,"vectorscope":vectorscope,"scope":"FilmCraft scope statistics of SDR composed proof, BT.709 coefficients; not calibrated HDR nits"});
 if visual{value["parade"]=json!(fc::parade(&signal,fc::ParadeType::Rgb,&params));}
 Ok(value)
}
