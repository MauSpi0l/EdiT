//! Native spectral restoration, independently calibrated per stereo channel.
use super::*;
use std::io::BufWriter;
struct Checked<R>{inner:R,cancel:Arc<AtomicBool>}
impl<R:Read> Read for Checked<R>{fn read(&mut self,b:&mut [u8])->io::Result<usize>{if self.cancel.load(Ordering::Relaxed){return Err(io::Error::other("Cancelled"))}self.inner.read(b)}}
pub fn restore(p:&Project,s:&Shot,dir:&Path,r:&Runner,out:&Path)->Result<()> {
 let samples=s.frames*SPF;let start=format!("{:.9}",s.start as f64/30.);
 for ch in 0..2{r.check()?;let pan=format!("pan=mono|c0=c{ch}");let noise=dir.join(format!("noise{ch}.raw"));let input=dir.join(format!("input{ch}.raw"));let result=dir.join(format!("clean{ch}.raw"));let filter=format!("aformat=channel_layouts=stereo,{pan},aresample=48000");
 r.ff(ss(&["-i",&p.room_tone,"-map","0:a:0","-vn","-af",&filter,"-t","10.001","-f","f32le",&strpath(&noise)?]),None,false)?;
 r.ff(ss(&["-ss",&start,"-i",&s.path,"-map","0:a:0","-vn","-af",&format!("{filter},apad,atrim=end_sample={samples}"),"-f","f32le",&strpath(&input)?]),None,false)?;
 let n=douno_audio_analysis::dsp::restore(Checked{inner:BufReader::new(File::open(input)?),cancel:r.cancel.clone()},BufReader::new(File::open(noise)?),BufWriter::new(File::create(&result)?),p.noise_db,None)?;if n!=samples||fs::metadata(result)?.len()!=samples*4{return Err(err("Native DSP sample count mismatch"))}
 }
 let mut l=BufReader::new(File::open(dir.join("clean0.raw"))?);let mut rr=BufReader::new(File::open(dir.join("clean1.raw"))?);let stereo=dir.join("stereo.raw");let mut dst=BufWriter::new(File::create(&stereo)?);let mut a=[0;4];let mut b=[0;4];for i in 0..samples{if i%4096==0{r.check()?}l.read_exact(&mut a)?;rr.read_exact(&mut b)?;dst.write_all(&a)?;dst.write_all(&b)?;}dst.flush()?;drop(dst);
 r.ff(ss(&["-f","f32le","-ar","48000","-ac","2","-i",&strpath(&stereo)?,"-af",&format!("highpass=f=80,equalizer=f=250:t=q:w=1:g=-2,acompressor=threshold=0.125:ratio=2:attack=10:release=120,apad,atrim=end_sample={samples}"),"-ac","2","-ar","48000","-f","f32le",&strpath(out)?]),None,false)?;Ok(())
}
