use douno_core::*;
// Conservative acoustic activity proxy, NOT speech recognition or source separation.
// Any appreciable sound is protected; merge nearby activity and add padding.
pub fn candidates(x:&[f32])->Vec<Span>{let n=960;let mut out:Vec<Span>=vec![];for (i,w) in x.chunks(n).enumerate(){let rms=(w.iter().map(|v|v*v).sum::<f32>()/w.len() as f32).sqrt();if rms<0.008{continue;}let s=(i*n) as u64;let start=s.saturating_sub(SR/10);let end=(s+n as u64+SR/10).min(x.len() as u64);if let Some(last)=out.last_mut(){if start<=last.end+SR/5{last.end=last.end.max(end);continue;}}out.push(Span{start,end});}out}
#[cfg(test)]mod tests{use super::*;#[test]fn silence(){assert!(candidates(&[0.;960]).is_empty());}#[test]fn audible(){assert_eq!(candidates(&[0.1;960]).len(),1);}}
