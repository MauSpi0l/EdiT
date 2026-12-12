//! E14 non-destructive float WAV stems from a verified local media source.
use super::*;
use douno_audio_analysis::separation as sep;
use std::io::BufWriter;
const BLOCK:usize=sep::H*375; // 4 seconds, aligned to the STFT lattice
const LIMIT:u64=48000*1800;
fn wav_header(w:&mut impl Write,n:u64)->Result<()>{
 let bytes=u32::try_from(n.checked_mul(8).ok_or("WAV overflow")?)?;
 w.write_all(b"RIFF")?;w.write_all(&(bytes.checked_add(48).ok_or("WAV size")?).to_le_bytes())?;w.write_all(b"WAVEfmt ")?;
 w.write_all(&16u32.to_le_bytes())?;w.write_all(&3u16.to_le_bytes())?;w.write_all(&2u16.to_le_bytes())?;
 w.write_all(&48000u32.to_le_bytes())?;w.write_all(&384000u32.to_le_bytes())?;w.write_all(&8u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;
 w.write_all(b"fact")?;w.write_all(&4u32.to_le_bytes())?;w.write_all(&u32::try_from(n)?.to_le_bytes())?;w.write_all(b"data")?;w.write_all(&bytes.to_le_bytes())?;Ok(())
}
pub fn run(input:&Path,expected:&str,out:&Path,r:&Runner)->Result<Value>{
 if out.exists()||expected.len()!=64||!expected.bytes().all(|b|b.is_ascii_hexdigit()){return Err(err("E14 new output directory and source SHA256 required"))}
 let source=input.canonicalize()?;let expected=expected.to_ascii_lowercase();
 let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(&source,&expected,&||r.check().is_err())?;
 let info=r.probe(&source,false)?;
 let audio:Vec<_>=info["streams"].as_array().ok_or("Missing streams")?.iter().filter(|s|s["codec_type"]=="audio").collect();
 if audio.len()!=1||!matches!(audio[0]["channels"].as_u64(),Some(1|2)){return Err(err("E14 requires one mono or stereo audio stream"))}
 let stage=Temp::new(parent(out))?;let raw=stage.0.join("mix.f32");
 r.ff(vec!["-i".into(),source.to_str().ok_or("UTF8 source")?.into(),"-map".into(),"0:a:0".into(),"-vn".into(),"-sn".into(),"-dn".into(),"-t".into(),"1801".into(),"-ac".into(),"2".into(),"-ar".into(),"48000".into(),"-c:a".into(),"pcm_f32le".into(),"-f".into(),"f32le".into(),raw.to_str().ok_or("UTF8 temporary")?.into()],None,false)?;
 let mut f=File::open(&raw)?;let bytes=f.metadata()?.len();if bytes%8!=0||bytes==0||bytes/8>LIMIT{return Err(err("E14 decoded duration outside 30 minute budget"))}
 let n=(bytes/8)as usize;let decoded=hash(&raw)?;
 let mut writers:Vec<_>=sep::NAMES.iter().map(|name|File::create(stage.0.join(format!("{name}.wav"))).map(BufWriter::new)).collect::<std::result::Result<_,_>>()?;
 for w in &mut writers{wav_header(w,n as u64)?;}
 let timer=std::time::Instant::now();let mut max=0f64;let mut peaks=[0f64;4];let mut energy=[0f64;4];let mut blocks=0usize;let mut transforms=0usize;
 for from in (0..n).step_by(BLOCK){
  r.check()?;let to=(from+BLOCK).min(n);let lo=from.saturating_sub(sep::CONTEXT);let hi=(to+sep::CONTEXT).min(n);
  f.seek(SeekFrom::Start((lo as u64)*8))?;let mut buf=vec![0u8;(hi-lo)*8];f.read_exact(&mut buf)?;
  let x:Vec<[f32;2]>=buf.chunks_exact(8).map(|b|[f32::from_le_bytes(b[..4].try_into().unwrap()),f32::from_le_bytes(b[4..].try_into().unwrap())]).collect();
  let result=sep::separate(&x)?;max=max.max(result.max_reconstruction_error);blocks+=1;transforms+=result.spectral_frames;
  for s in 0..4{for p in &result.stems[s][from-lo..to-lo]{for &v in p{if !v.is_finite(){return Err(err("E14 nonfinite output"))}peaks[s]=peaks[s].max(f64::from(v).abs());energy[s]+=f64::from(v).powi(2);writers[s].write_all(&v.to_le_bytes())?;}}}
 }
 if max>1e-5{return Err(err("E14 reconstruction tolerance"))}
 for w in &mut writers{w.flush()?;w.get_ref().sync_all()?;}drop(writers);
 lease.verify(&||r.check().is_err())?;
 let stems:Vec<_>=sep::NAMES.iter().enumerate().map(|(i,name)|->Result<Value>{let file=format!("{name}.wav");let p=stage.0.join(&file);if fs::metadata(&p)?.len()!=56+n as u64*8{return Err(err("E14 WAV size mismatch"))}Ok(json!({"name":name,"file":file,"sha256":hash(&p)?,"samples_per_channel":n,"peak":peaks[i],"rms":(energy[i]/(2*n)as f64).sqrt()}))}).collect::<Result<_>>()?;
 let graph_supported=n as u64*8+56<=512*1024*1024;
 if graph_supported{let tracks:Vec<_>=stems.iter().map(|s|json!({"id":s["name"],"bus":"stems","gain":1.,"balance":0.,"mute":false,"solo":false,"clips":[{"path":s["file"],"sha256":s["sha256"],"at":0,"source_start":0,"frames":n,"gain_start":1.,"gain_end":1.}]})).collect();save_new(&stage.0.join("audio-graph.json"),&json!({"schema":1,"sample_rate":48000,"frames":n,"master_gain":1.,"buses":[{"id":"stems","gain":1.}],"tracks":tracks}))?;}
 let receipt=json!({"audio_graph":if graph_supported{Some("audio-graph.json")}else{None},"engine":"native_e14_hpss_v1","source_sha256":expected,"decoded_pcm_sha256":decoded,"source_channels":audio[0]["channels"],"sample_rate":48000,"channels":2,"samples_per_channel":n,"stems":stems,"blocks":blocks,"spectral_frames_including_context":transforms,"max_reconstruction_error":max,"processing_ms":timer.elapsed().as_millis(),"applied":false,"scope":"spectral components, not semantic instruments; exact decoded PCM sample origin, not video PTS"});
 save_new(&stage.0.join("receipt.json"),&receipt)?;
 // Publication is create-new and receipt last; rollback on any failure.
 fs::create_dir(out)?;
 let publish=(||->Result<()>{for name in sep::NAMES{let file=format!("{name}.wav");fs::hard_link(stage.0.join(&file),out.join(&file))?;}if graph_supported{fs::hard_link(stage.0.join("audio-graph.json"),out.join("audio-graph.json"))?;}fs::hard_link(stage.0.join("receipt.json"),out.join("receipt.json"))?;Ok(())})();
 if publish.is_err(){let _=fs::remove_dir_all(out);}publish?;Ok(receipt)
}
#[cfg(test)]mod tests{use super::*;#[test]fn float_wav_header(){let mut v=Vec::new();wav_header(&mut v,100).unwrap();assert_eq!(v.len(),56);assert_eq!(&v[..4],b"RIFF");assert_eq!(u32::from_le_bytes(v[4..8].try_into().unwrap()),848);assert_eq!(u32::from_le_bytes(v[52..56].try_into().unwrap()),800);}}

const SEMANTIC_NAMES:[&str;7]=["drums","bass","other","vocals","guitar","piano","unresolved"];
fn lease_exact(p:&Path,sha:&str,r:&Runner)->Result<douno_media_io::verified_lease::VerifiedMediaLease>{
 if sha.len()!=64||!sha.bytes().all(|v|v.is_ascii_hexdigit()){return Err(err("explicit SHA256 required"))}
 douno_media_io::verified_lease::VerifiedMediaLease::open(p,&sha.to_ascii_lowercase(),&||r.check().is_err())
}
fn raw_convert(r:&Runner,input:&Path,output:&Path,from:Option<u32>,to:u32)->Result<()>{
 let mut a=vec![];if let Some(sr)=from{a.extend(ss(&["-f","f32le","-ar"]));a.push(sr.to_string());a.extend(ss(&["-ac","2"]));}
 a.extend(ss(&["-i"]));a.push(strpath(input)?);a.extend(ss(&["-map","0:a:0","-vn","-sn","-dn","-t","601","-ac","2","-ar"]));a.push(to.to_string());a.extend(ss(&["-c:a","pcm_f32le","-f","f32le"]));a.push(strpath(output)?);r.ff(a,None,false)?;Ok(())
}
fn pcm_count(p:&Path)->Result<u64>{let b=fs::metadata(p)?.len();if b==0||b%8!=0{return Err(err("invalid PCM extent"))}Ok(b/8)}
fn read_pair(f:&mut impl Read)->Result<[f32;2]>{let mut b=[0u8;8];f.read_exact(&mut b)?;Ok([f32::from_le_bytes(b[..4].try_into().unwrap()),f32::from_le_bytes(b[4..].try_into().unwrap())])}
pub fn semantic(input:&Path,source_sha:&str,provider:&Path,provider_sha:&str,model:&Path,model_sha:&str,out:&Path,r:&Runner)->Result<Value>{semantic_profile(input,source_sha,provider,provider_sha,model,model_sha,out,"baseline",r)}
pub fn semantic_profile(input:&Path,source_sha:&str,provider:&Path,provider_sha:&str,model:&Path,model_sha:&str,out:&Path,profile:&str,r:&Runner)->Result<Value>{
 if !matches!(profile,"baseline"|"context"){return Err(err("unknown semantic profile"))}
 if out.exists(){return Err(err("new E14 output directory required"))}
 let source=input.canonicalize()?;let provider=provider.canonicalize()?;let model=model.canonicalize()?;
 let sl=lease_exact(&source,source_sha,r)?;let pl=lease_exact(&provider,provider_sha,r)?;let ml=lease_exact(&model,model_sha,r)?;
 let info=r.probe(&source,false)?;let audio:Vec<_>=info["streams"].as_array().ok_or("Missing streams")?.iter().filter(|s|s["codec_type"]=="audio").collect();
 if audio.len()!=1||!matches!(audio[0]["channels"].as_u64(),Some(1|2)){return Err(err("requires one mono/stereo audio stream"))}
 let stage=Temp::new(parent(out))?;let base=stage.0.canonicalize()?;let raw=base.join("mix48.raw");let model_input=base.join("mix44.raw");
 raw_convert(r,&source,&raw,None,48000)?;let n=pcm_count(&raw)?;if n>48000*600{return Err(err("semantic duration exceeds 10 minutes"))}
 raw_convert(r,&raw,&model_input,Some(48000),44100)?;let n44=pcm_count(&model_input)?;
 if (n44*48000).abs_diff(n*44100)>48000{return Err(err("resampling extent mismatch"))}
 let predicted=base.join("predicted");let timer=std::time::Instant::now();
 let (receipt,_)=r.run(&strpath(&provider)?,&[strpath(&model)?,strpath(&model_input)?,strpath(&predicted)?,profile.into()],Some(&base))?;
 let inference:Value=serde_json::from_slice(&receipt)?;if inference["provider"]!="ort_cpu_1_22"||inference["profile"]!=profile||inference["frames"].as_u64()!=Some(n44){return Err(err("semantic provider receipt mismatch"))}
 let mut inputs=Vec::new();let mut lengths=Vec::new();
 let mut args=Vec::new();for name in &SEMANTIC_NAMES[..6]{let p=predicted.join(format!("{name}.raw"));if pcm_count(&p)?!=n44{return Err(err("semantic model extent mismatch"))}args.extend(ss(&["-f","f32le","-ar","44100","-ac","2","-i"]));args.push(strpath(&p)?);}
 for(i,name)in SEMANTIC_NAMES[..6].iter().enumerate(){args.push("-map".into());args.push(format!("{i}:a:0"));args.extend(ss(&["-ar","48000","-ac","2","-c:a","pcm_f32le","-f","f32le"]));args.push(strpath(&base.join(format!("{name}48.raw")))?);}
 let resample=std::time::Instant::now();r.ff(args,None,false)?;let resample_ms=resample.elapsed().as_millis();
 for name in &SEMANTIC_NAMES[..6]{let dst=base.join(format!("{name}48.raw"));let len=pcm_count(&dst)?;if len.abs_diff(n)>2{return Err(err("resampled stem extent mismatch"))}lengths.push(len);inputs.push(BufReader::new(File::open(dst)?));}
 let mut source_pcm=BufReader::new(File::open(&raw)?);let mut writers:Vec<_>=SEMANTIC_NAMES.iter().map(|s|File::create(base.join(format!("{s}.wav"))).map(BufWriter::new)).collect::<std::io::Result<_>>()?;
 for w in &mut writers{wav_header(w,n)?;}
 let mut peaks=[0f64;7];let mut energies=[0f64;7];let mut input_energy=0f64;let mut max=0f64;let mut audit=Vec::new();
 for i in 0..n{
  if i%4096==0{r.check()?}let x=read_pair(&mut source_pcm)?;let mut s=[[0.;2];6];for j in 0..6{if i<lengths[j]{s[j]=read_pair(&mut inputs[j])?;}}
  let (res,e)=sep::reconcile_semantic(x,s)?;max=max.max(e);if audit.len()<48000{audit.push(res);}
  for v in x{input_energy+=f64::from(v).powi(2);}
  for (j,p) in s.into_iter().chain(std::iter::once(res)).enumerate(){for v in p{peaks[j]=peaks[j].max(f64::from(v).abs());energies[j]+=f64::from(v).powi(2);writers[j].write_all(&v.to_le_bytes())?;}}
 }
 if max>1e-5{return Err(err("semantic reconstruction tolerance"))}
 for w in &mut writers{w.flush()?;w.get_ref().sync_all()?;}drop(writers);
 // Use own spectral engine for a diagnostic of first second, never relabel as a semantic source.
 let residual_spectrum=if audit.iter().flatten().all(|v|v.abs()<=32.){let a=sep::separate(&audit)?;Some(a.stems.iter().map(|s|s.iter().flatten().map(|v|f64::from(*v).powi(2)).sum::<f64>()).collect::<Vec<_>>())}else{None};
 sl.verify(&||r.check().is_err())?;pl.verify(&||r.check().is_err())?;ml.verify(&||r.check().is_err())?;
 let stems:Vec<_>=SEMANTIC_NAMES.iter().enumerate().map(|(i,name)|->Result<Value>{let file=format!("{name}.wav");let p=base.join(&file);if fs::metadata(&p)?.len()!=56+n*8{return Err(err("semantic WAV size mismatch"))}Ok(json!({"name":name,"file":file,"sha256":hash(&p)?,"samples_per_channel":n,"peak":peaks[i],"rms":(energies[i]/(2*n)as f64).sqrt()}))}).collect::<Result<_>>()?;
 let tracks:Vec<_>=stems.iter().map(|s|json!({"id":s["name"],"bus":"stems","gain":1.,"balance":0.,"mute":false,"solo":false,"clips":[{"path":s["file"],"sha256":s["sha256"],"at":0,"source_start":0,"frames":n,"gain_start":1.,"gain_end":1.}]})).collect();save_new(&base.join("audio-graph.json"),&json!({"schema":1,"sample_rate":48000,"frames":n,"master_gain":1.,"buses":[{"id":"stems","gain":1.}],"tracks":tracks}))?;
 let report=json!({"engine":"e14_semantic_onnx_6s_v1","model_contract":"mix[1,2,343980]->stems[1,6,2,343980]","source_sha256":source_sha.to_ascii_lowercase(),"provider_sha256":provider_sha.to_ascii_lowercase(),"model_sha256":model_sha.to_ascii_lowercase(),"decoded_pcm_sha256":hash(&raw)?,"samples_per_channel":n,"sample_rate":48000,"channels":2,"stems":stems,"inference":inference,"resample_ms":resample_ms,"resample_processes":1,"resampled_stem_lengths":lengths,"max_reconstruction_error":max,"residual_energy_ratio":if input_energy>0.{Some(energies[6]/input_energy)}else{None},"first_second_residual_spectral_energy":residual_spectrum,"spectral_diagnostic_order":sep::NAMES,"audio_graph":"audio-graph.json","processing_ms":timer.elapsed().as_millis(),"applied":false,"semantic_quality_certified":false,"scope":"explicit trusted local six-source ONNX estimates; decoded audio origin, not video PTS"});
 save_new(&base.join("receipt.json"),&report)?;fs::create_dir(out)?;
 let publish=(||->Result<()>{for name in SEMANTIC_NAMES{let file=format!("{name}.wav");fs::hard_link(base.join(&file),out.join(&file))?;}for file in ["audio-graph.json","receipt.json"]{fs::hard_link(base.join(file),out.join(file))?;}Ok(())})();if publish.is_err(){let _=fs::remove_dir_all(out);}publish?;Ok(report)
}
