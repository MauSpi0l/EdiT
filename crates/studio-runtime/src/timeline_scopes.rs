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
 let signal=fc::Signal::from_fn(w,h,|x,y|{let k=(y*w+x)*3;std::array::from_fn(|i|{let v=rgb[k+i]as f32/255.;if visual{proof_to_709(v)}else{v}})});
 let stats=fc::summary::channel_stats(&signal,fc::Matrix::Bt709).ok_or("Empty scope")?;
 let params=if visual{fc::Params{rows:64,vector_size:63,..Default::default()}}else{fc::Params::default()};let histogram=fc::histogram(&signal,&params);let waveform=fc::waveform(&signal,fc::WaveformType::Luma,&params);let vectorscope=fc::vectorscope_yuv(&signal,&params);
 let mut value=json!({"grid":[w,h],"channels":stats,"histogram":histogram,"waveform":waveform,"vectorscope":vectorscope,"scope":"FilmCraft scope statistics of SDR composed proof, BT.709 coefficients; not calibrated HDR nits"});
 if visual{value["parade"]=json!(fc::parade(&signal,fc::ParadeType::Rgb,&params));value["signal"]=json!("Rec.709 OETF reconstructed from 8-bit sRGB proof");value["range"]=json!("normalized full-scale 0..100, not measured IRE/nits");}
 Ok(value)
}

fn proof_to_709(v:f32)->f32{douno_linear_render::compositor::encode709(douno_linear_render::compositor::decode_srgb(v))}
/// Mathematical instrument qualification with independently specified expected
/// normalized values. This is not physical monitor calibration.
pub(crate) fn calibrate()->Result<Value>{
 let mut rows_checked=0usize;let mut max_row_error=0usize;let mut max_vector_error=0usize;
 for (rows,size) in [(256,255),(64,63)]{
  let p=fc::Params{rows,vector_size:size,..Default::default()};
  let ramp=fc::Signal::from_fn(256,4,|x,_|[x as f32/255.;3]);let wave=fc::waveform(&ramp,fc::WaveformType::Luma,&p);let hist=fc::histogram(&ramp,&p);
  let trace=wave.trace("Y").ok_or("Calibration missing Y")?;
  for x in 0..256{let want=((x as f64/255.)*(rows-1)as f64).round()as usize;let got=trace.rows_in(x);if got.len()!=1||trace.at(x,got[0])!=4||hist.r[x]!=4||hist.g[x]!=4||hist.b[x]!=4{return Err(err("Calibration ramp count"))}max_row_error=max_row_error.max(got[0].abs_diff(want));rows_checked+=1;}
  let bars=[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.],[1.,1.,1.],[0.,0.,0.],[1.,1.,0.],[0.,1.,1.],[1.,0.,1.]];
  for rgb in bars{let signal=fc::Signal::from_fn(8,8,|_,_|rgb);let parade=fc::parade(&signal,fc::ParadeType::Rgb,&p);for(k,t)in parade.traces.iter().enumerate(){let expected=if rgb[k]==1.{rows-1}else{0};if t.total()!=64||t.at(0,expected)!=8{return Err(err("Calibration parade count"))}}
   let y=0.2126f64*rgb[0]as f64+0.7152*rgb[1]as f64+0.0722*rgb[2]as f64;
   let cb=(rgb[2]as f64-y)/1.8556;let cr=(rgb[0]as f64-y)/1.5748;
   let want_x=((0.5+cb/1.2)*(size-1)as f64).round()as usize;let want_y=((0.5-cr/1.2)*(size-1)as f64).round()as usize;
   let v=fc::vectorscope_yuv(&signal,&p);let hits:Vec<_>=v.data.iter().enumerate().filter(|(_,n)|**n>0).collect();if hits.len()!=1||v.samples!=64||*hits[0].1!=64{return Err(err("Calibration vector count"))}
   let at=hits[0].0;max_vector_error=max_vector_error.max((at%size).abs_diff(want_x)).max((at/size).abs_diff(want_y));
  }
 }
 let expected=1.099*((0.5f64+0.055)/1.055).powf(2.4).powf(0.45)-0.099;
 let transfer_error=(proof_to_709(0.5)as f64-expected).abs();
 if max_row_error>1||max_vector_error>1||transfer_error>1e-6{return Err(err("Digital scope qualification failed"))}
 Ok(json!({"passed":true,"ramp_columns":rows_checked,"bar_cases":16,"max_waveform_row_delta":max_row_error,"max_vectorscope_cell_delta":max_vector_error,"srgb_to_709_error":transfer_error,"physical":"NOT_MEASURED","scope":"digital synthetic patterns; no ICC, colorimeter or HDR calibration"}))
}
#[cfg(test)]mod calibration_tests{use super::*;#[test]fn digital_scope_reference(){let r=calibrate().unwrap();assert_eq!(r["passed"],true);assert_eq!(r["ramp_columns"],512);assert_eq!(r["bar_cases"],16);}}
