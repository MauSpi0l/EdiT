//! E15 verified, non-destructive dialogue restoration. Output float WAV plus residual.
use super::*;
use douno_audio_analysis::dialogue::{self,Settings};
use std::io::BufWriter;
fn lease(p:&Path,s:&str,r:&Runner)->Result<douno_media_io::verified_lease::VerifiedMediaLease>{
 if s.len()!=64||!s.bytes().all(|b|b.is_ascii_hexdigit()){return Err(err("explicit SHA256 required"))}
 douno_media_io::verified_lease::VerifiedMediaLease::open(p,&s.to_ascii_lowercase(),&||r.check().is_err())
}
fn decode(p:&Path,out:&Path,limit:u64,r:&Runner)->Result<u64>{
 let info=r.probe(p,false)?;let audio:Vec<_>=info["streams"].as_array().ok_or("Missing streams")?.iter().filter(|s|s["codec_type"]=="audio").collect();
 if audio.len()!=1||!matches!(audio[0]["channels"].as_u64(),Some(1|2)){return Err(err("E15 requires one mono or stereo audio stream"))}
 let mut a=ss(&["-i"]);a.push(strpath(p)?);a.extend(ss(&["-map","0:a:0","-vn","-sn","-dn","-t"]));a.push((limit+1).to_string());a.extend(ss(&["-ar","48000","-ac","2","-c:a","pcm_f32le","-f","f32le"]));a.push(strpath(out)?);r.ff(a,None,false)?;
 let n=fs::metadata(out)?.len();if n%8!=0||n==0||n/8>limit*48000{return Err(err("decoded audio duration outside budget"))}Ok(n/8)
}
fn header(w:&mut impl Write,n:u64)->Result<()>{
 let bytes=u32::try_from(n.checked_mul(8).ok_or("WAV overflow")?)?;
 w.write_all(b"RIFF")?;w.write_all(&(bytes.checked_add(48).ok_or("WAV size")?).to_le_bytes())?;w.write_all(b"WAVEfmt ")?;w.write_all(&16u32.to_le_bytes())?;w.write_all(&3u16.to_le_bytes())?;w.write_all(&2u16.to_le_bytes())?;w.write_all(&48000u32.to_le_bytes())?;w.write_all(&384000u32.to_le_bytes())?;w.write_all(&8u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;w.write_all(b"fact")?;w.write_all(&4u32.to_le_bytes())?;w.write_all(&u32::try_from(n)?.to_le_bytes())?;w.write_all(b"data")?;w.write_all(&bytes.to_le_bytes())?;Ok(())
}
pub fn run(source:&Path,source_sha:&str,noise:&Path,noise_sha:&str,config:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists(){return Err(err("new E15 output directory required"))}
 let s=source.canonicalize()?;let z=noise.canonicalize()?;let sl=lease(&s,source_sha,r)?;let zl=lease(&z,noise_sha,r)?;
 if fs::metadata(config)?.len()>4096{return Err(err("settings too large"))}let settings:Settings=serde_json::from_reader(File::open(config)?)?;
 let temp=Temp::new(parent(out))?;let input=temp.0.join("source.raw");let calibration=temp.0.join("noise.raw");let n=decode(&s,&input,1800,r)?;let nc=decode(&z,&calibration,10,r)?;
 if nc<12000{return Err(err("noise-only calibration requires at least 0.25 seconds"))}
 let a=temp.0.join("dialogue.wav");let b=temp.0.join("removed.wav");let mut aw=BufWriter::new(File::create(&a)?);let mut bw=BufWriter::new(File::create(&b)?);header(&mut aw,n)?;header(&mut bw,n)?;
 let start=std::time::Instant::now();
 let report=dialogue::restore(BufReader::new(File::open(&input)?),BufReader::new(File::open(&calibration)?),&mut aw,&mut bw,settings,&||r.check().is_err())?;
 let elapsed=start.elapsed().as_micros();
 aw.flush()?;bw.flush()?;aw.get_ref().sync_all()?;bw.get_ref().sync_all()?;drop(aw);drop(bw);
 if report.samples_per_channel!=n||report.calibration_samples!=nc||report.max_reconstruction_error>1e-5||fs::metadata(&a)?.len()!=56+n*8||fs::metadata(&b)?.len()!=56+n*8{return Err(err("E15 length/reconstruction gate"))}
 sl.verify(&||r.check().is_err())?;zl.verify(&||r.check().is_err())?;
 let receipt=json!({"engine":"native_e15_calibrated_stereo_v1","settings":settings,"source_sha256":source_sha.to_ascii_lowercase(),"noise_sha256":noise_sha.to_ascii_lowercase(),"decoded_source_sha256":hash(&input)?,"decoded_noise_sha256":hash(&calibration)?,"sample_rate":48000,"channels":2,"samples_per_channel":n,"dialogue_sha256":hash(&a)?,"removed_sha256":hash(&b)?,"dsp_us":elapsed,"statistics":report,"applied":false,"scope":"calibrated stationary noise enhancement and optional known single reflection; not semantic speech isolation, blind dereverberation or intelligibility proof; decoded audio origin, not video PTS"});
 save_new(&temp.0.join("receipt.json"),&receipt)?;fs::create_dir(out)?;
 let publish=(||->Result<()>{for name in ["dialogue.wav","removed.wav","receipt.json"]{fs::hard_link(temp.0.join(name),out.join(name))?;}Ok(())})();if publish.is_err(){let _=fs::remove_dir_all(out);}publish?;Ok(receipt)
}

#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct ReferenceConfig{pub calibration_start:u64,pub calibration_end:u64,pub noise_start:u64,pub noise_end:u64,pub reduction_db:f32}
fn interval(a:u64,b:u64,n:u64,min:u64)->Result<(usize,usize)>{if a>=b||b>n||b-a<min||b-a>480000{return Err(err("invalid calibration interval"))}Ok((a as usize,b as usize))}
fn pairs(f:&mut File,a:usize,b:usize)->Result<Vec<[f32;2]>>{let mut x=vec![0u8;(b-a)*8];f.seek(SeekFrom::Start(a as u64*8))?;f.read_exact(&mut x)?;Ok(x.chunks_exact(8).map(|v|[f32::from_le_bytes(v[..4].try_into().unwrap()),f32::from_le_bytes(v[4..].try_into().unwrap())]).collect())}
fn pair_bytes(p:[f32;2])->[u8;8]{let mut b=[0;8];b[..4].copy_from_slice(&p[0].to_le_bytes());b[4..].copy_from_slice(&p[1].to_le_bytes());b}
fn pair_read(f:&mut impl Read)->Result<[f32;2]>{let mut b=[0;8];f.read_exact(&mut b)?;Ok([f32::from_le_bytes(b[..4].try_into().unwrap()),f32::from_le_bytes(b[4..].try_into().unwrap())])}
pub fn reference(source:&Path,source_sha:&str,reference:&Path,reference_sha:&str,config:&Path,out:&Path,r:&Runner)->Result<Value>{
 if out.exists()||fs::metadata(config)?.len()>4096{return Err(err("new output and bounded configuration required"))}
 let cfg:ReferenceConfig=serde_json::from_reader(File::open(config)?)?;if !(0.0..=24.).contains(&cfg.reduction_db){return Err(err("invalid reduction"))}
 let s=source.canonicalize()?;let z=reference.canonicalize()?;let sl=lease(&s,source_sha,r)?;let zl=lease(&z,reference_sha,r)?;
 let temp=Temp::new(parent(out))?;let raw=temp.0.join("source.raw");let rr=temp.0.join("reference.raw");let n=decode(&s,&raw,600,r)?;
 if decode(&z,&rr,600,r)?!=n{return Err(err("known reference must have identical decoded sample length"))}
 let mut a=File::open(&raw)?;let mut b=File::open(&rr)?;let (lo,hi)=interval(cfg.calibration_start,cfg.calibration_end,n,24000)?;
 let fit=dialogue::fit_reference(&pairs(&mut a,lo,hi)?,&pairs(&mut b,lo,hi)?)?;
 let (lo,hi)=interval(cfg.noise_start,cfg.noise_end,n,12000)?;
 let mut noise=Vec::with_capacity((hi-lo)*8);for(x,v)in pairs(&mut a,lo,hi)?.into_iter().zip(pairs(&mut b,lo,hi)?){noise.extend_from_slice(&pair_bytes(dialogue::remove_reference(x,v,fit)?));}
 let timer=std::time::Instant::now();let work=temp.0.join("subtracted.raw");let mut w=BufWriter::new(File::create(&work)?);
 for start in (0..n as usize).step_by(4096){r.check()?;let end=(start+4096).min(n as usize);for(x,v)in pairs(&mut a,start,end)?.into_iter().zip(pairs(&mut b,start,end)?){w.write_all(&pair_bytes(dialogue::remove_reference(x,v,fit)?))?;}}w.flush()?;drop(w);
 let clean=temp.0.join("dialogue.wav");let removed=temp.0.join("removed.wav");
 let mut aw=BufWriter::new(File::create(&clean)?);header(&mut aw,n)?;
 let stats=dialogue::restore(BufReader::new(File::open(&work)?),&noise[..],&mut aw,io::sink(),Settings{reduction_db:cfg.reduction_db,echo:None},&||r.check().is_err())?;aw.flush()?;aw.get_ref().sync_all()?;drop(aw);
 if stats.samples_per_channel!=n||fs::metadata(&clean)?.len()!=56+n*8{return Err(err("E15 enhanced extent mismatch"))}
 let mut src=BufReader::new(File::open(&raw)?);let mut y=BufReader::new(File::open(&clean)?);y.seek(SeekFrom::Start(56))?;let mut bw=BufWriter::new(File::create(&removed)?);header(&mut bw,n)?;let mut max=0f64;
 for i in 0..n{if i%4096==0{r.check()?}let x=pair_read(&mut src)?;let p=pair_read(&mut y)?;let q=std::array::from_fn(|ch|(f64::from(x[ch])-f64::from(p[ch]))as f32);for ch in 0..2{max=max.max((f64::from(x[ch])-f64::from(p[ch])-f64::from(q[ch])).abs());}if q.iter().any(|v|!v.is_finite()){return Err(err("nonfinite residual"))}bw.write_all(&pair_bytes(q))?;}bw.flush()?;bw.get_ref().sync_all()?;drop(bw);
 if max>1e-5||fs::metadata(&removed)?.len()!=56+n*8{return Err(err("E15 reference reconstruction gate"))}sl.verify(&||r.check().is_err())?;zl.verify(&||r.check().is_err())?;
 let receipt=json!({"engine":"e15_known_reference_v1","source_sha256":source_sha.to_ascii_lowercase(),"reference_sha256":reference_sha.to_ascii_lowercase(),"decoded_source_sha256":hash(&raw)?,"sample_rate":48000,"channels":2,"samples_per_channel":n,"reference_gains":fit.gains,"min_calibration_correlation":fit.min_correlation,"max_reconstruction_error":max,"dialogue_sha256":hash(&clean)?,"removed_sha256":hash(&removed)?,"processing_ms":timer.elapsed().as_millis(),"applied":false,"scope":"known aligned reference with fixed gain, calibrated stationary noise; not blind music isolation"});
 save_new(&temp.0.join("receipt.json"),&receipt)?;fs::create_dir(out)?;let publish=(||->Result<()>{for name in ["dialogue.wav","removed.wav","receipt.json"]{fs::hard_link(temp.0.join(name),out.join(name))?;}Ok(())})();if publish.is_err(){let _=fs::remove_dir_all(out);}publish?;Ok(receipt)
}
