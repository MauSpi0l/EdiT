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
