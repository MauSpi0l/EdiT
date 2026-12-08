//! Native video and PCM paired by exact integer frame/sample mapping.
#![forbid(unsafe_code)]
use super::*;
const SPF:u64=1600;
#[derive(Default)]
pub struct Audio{cache:Option<Temp>}
impl Audio{
 pub fn render(&mut self,j:&Path,batch:&mut luma_preview::Batch,rev:u64,digest:&str,start:u64,count:u32,mut mix:sequence_audio::Mix)->Result<Vec<u8>>{
  if !(1..=8).contains(&count){return Err(err("A/V batch requires 1–8 frames"))}
  if mix.expected_revision.is_some_and(|v|v!=rev)||mix.expected_document_sha256.as_ref().is_some_and(|v|v!=digest){return Err(err("Stale A/V mix profile"))}
  mix.expected_revision=Some(rev);mix.expected_document_sha256=Some(digest.into());
  let at=start.checked_mul(SPF).ok_or("A/V sample offset overflow")?;let samples=count as u64*SPF;
  let mut video=batch.render(j,rev,digest,start,count)?;
  if self.cache.is_none(){self.cache=Some(Temp::new(&env::temp_dir())?)}
  let root=&self.cache.as_ref().unwrap().0;let unit=Temp::new(root)?;let raw=unit.0.join("audio.raw");
  let receipt=sequence_audio::render_cached(j,&raw,&root.join("sources"),at,samples,&mix,&Runner::default(),256,&root.join("blocks"),32)?;
  if receipt["revision"].as_u64()!=Some(rev)||receipt["document_sha256"].as_str()!=Some(digest)||fs::metadata(&raw)?.len()!=samples*8{return Err(err("A/V PCM identity or length mismatch"))}
  let pcm=fs::read(&raw)?;let sha=format!("{:x}",Sha256::digest(&pcm));
  if receipt["mix"]["output_sha256"].as_str()!=Some(sha.as_str())||pcm.chunks_exact(4).any(|x|{let v=f32::from_le_bytes(x.try_into().unwrap());!v.is_finite()||v.abs()>1.}){return Err(err("A/V PCM failed integrity or amplitude check"))}
  let current=commands::status(j)?;if current.revision!=rev||current.document_sha256!=digest{return Err(err("A/V journal changed"))}
  video[..4].copy_from_slice(b"LAV1");video.extend_from_slice(&pcm);Ok(video)
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn exact_ratio(){assert_eq!(SPF*30,48000);assert_eq!(8*SPF*8,102400);}}
