//! Bounded, verified waveform sync using the existing native FFT analyzer.
//! Reports are immutable analysis cache, not edits. Offset target - reference.
use crate::*;
use douno_audio_analysis::sync as fft;
use douno_core::time::{Rate,RationalTime,Rounding};
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum Method{Waveform,Timecode}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report{
 pub revision:u64,pub digest:String,pub reference:String,pub target:String,pub method:Method,
 pub status:String,pub offset_ticks:Option<i64>,pub drift_ppm:Option<f64>,pub anchors:Vec<fft::Anchor>,pub residual_samples_8k:Option<f64>,
}
pub fn timecode_ticks(tc:&str,rate:Rate)->Result<i64>{
 rate.validate()?;let rate=rate.reduced();
 let nominal=(i64::from(rate.num)+i64::from(rate.den)/2)/i64::from(rate.den);
 if !(1..=120).contains(&nominal){return Err(err("Invalid TC nominal rate"))}
 let drop=tc.contains(';');if tc.len()>16||tc.matches(';').count()>1||drop&&!tc.rsplit_once(';').is_some_and(|(_,v)|v.len()==2){return Err(err("Invalid timecode"))}
 let p=tc.split([':', ';']).map(str::parse::<i64>).collect::<std::result::Result<Vec<_>,_>>()?;
 if p.len()!=4||!(0..24).contains(&p[0])||!(0..60).contains(&p[1])||!(0..60).contains(&p[2])||!(0..nominal).contains(&p[3]){return Err(err("Timecode fields out of range"))}
 let minutes=p[0]*60+p[1];let mut f=((minutes*60+p[2])*nominal)+p[3];
 if drop{let skip=match(rate.num,rate.den){(30000,1001)=>2,(60000,1001)=>4,_=>return Err(err("Drop-frame requires 29.97/59.94"))};
  if p[1]%10!=0&&p[2]==0&&p[3]<skip{return Err(err("Nonexistent drop-frame label"))}f-=skip*(minutes-minutes/10);}
 Ok(RationalTime::new(f,rate)?.convert(Rate::AUDIO_48K,Rounding::Nearest)?.ticks)
}
fn metadata(path:&Path,r:&Runner)->Result<i64>{
 let p=r.probe(path,false)?;let v=p["streams"].as_array().and_then(|a|a.iter().find(|s|s["codec_type"]=="video")).ok_or("No video timecode stream")?;
 let rate=v["avg_frame_rate"].as_str().ok_or("Missing rate")?;let (n,d)=rate.split_once('/').ok_or("Invalid rate")?;
 let tc=v["tags"]["timecode"].as_str().or_else(||p["format"]["tags"]["timecode"].as_str()).ok_or("No embedded timecode; use manual or waveform")?;
 timecode_ticks(tc,Rate::new(n.parse()?,d.parse()?)?)
}
fn stamp(n:u64)->String{format!("{}.{:06}",n/8000,(n%8000)*125)}
fn mono(path:&Path,start:u64,count:u64,r:&Runner)->Result<Vec<f32>>{
 if count==0||count>62*8000{return Err(err("Sync PCM window budget"))}
 let args=vec!["-ss".into(),stamp(start),"-i".into(),strpath(path)?,"-t".into(),stamp(count),"-map".into(),"0:a:0".into(),"-vn".into(),"-ac".into(),"1".into(),"-ar".into(),"8000".into(),"-f".into(),"f32le".into(),"pipe:1".into()];
 let (b,_)=r.ff(args,None,false)?;if b.len()%4!=0||b.len()/4>count as usize+2048{return Err(err("Invalid sync PCM length"))}
 let x=b.chunks_exact(4).map(|b|f32::from_le_bytes(b.try_into().unwrap())).collect::<Vec<_>>();
 if x.iter().any(|x|!x.is_finite()){return Err(err("Nonfinite PCM"))}Ok(x)
}
pub fn analyze(journal:&Path,revision:u64,digest:&str,reference:&str,target:&str,method:Method,search_seconds:u32,r:&Runner)->Result<Report>{
 if reference==target||!(1..=30).contains(&search_seconds){return Err(err("Invalid sync pair/search window"))}
 let(doc,_,status)=commands::render_snapshot(journal)?;if status.revision!=revision||status.document_sha256!=digest{return Err(err("Stale sync request"))}
 let(_,a)=super::video(&doc,reference)?;let(_,b)=super::video(&doc,target)?;
 let(douno_core::project_v2::Source::Media(sa),douno_core::project_v2::Source::Media(sb))=(&a.source,&b.source)else{return Err(err("Sync requires media"))};
 let aa=&doc.sequence.assets[sa];let bb=&doc.sequence.assets[sb];let pa=Path::new(&aa.path);let pb=Path::new(&bb.path);
 if hash(pa)?!=*sa||hash(pb)?!=*sb{return Err(err("Sync source changed"))}
 if method==Method::Waveform&&(!aa.audio||!bb.audio){return Err(err("Both sources need audio"))}
 let provider=if method==Method::Waveform{env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into())}else{env::var("DOUNO_FFPROBE").unwrap_or_else(|_|"ffprobe".into())};
 let (version,_)=r.run(&provider,&ss(&["-version"]),None)?;
 let cachekey=key(&("sync-v1",sa,sb,method,search_seconds,&version))?;
 let dir=journal.join("analysis-sync");fs::create_dir_all(&dir)?;let path=dir.join(format!("{cachekey}.json"));
 let mut report=Report{revision,digest:digest.into(),reference:reference.into(),target:target.into(),method,status:"insufficient_evidence".into(),offset_ticks:None,drift_ppm:None,anchors:vec![],residual_samples_8k:None};
 if path.is_file(){
  let f=File::open(&path)?;let mut bytes=vec![];f.take(65537).read_to_end(&mut bytes)?;if bytes.len()>65536{return Err(err("Sync cache budget"))}
  let (k,saved,check):(String,Report,String)=serde_json::from_slice(&bytes)?;
  if k!=cachekey||key(&saved)?!=check||saved.method!=method{return Err(err("Sync cache identity mismatch"))}
  report.status=saved.status;report.offset_ticks=saved.offset_ticks;report.drift_ppm=saved.drift_ppm;report.anchors=saved.anchors;report.residual_samples_8k=saved.residual_samples_8k;
 }else{
  if method==Method::Timecode{report.status="timecode".into();report.offset_ticks=Some(metadata(pa,r)?.checked_sub(metadata(pb,r)?).ok_or("TC overflow")?);}
  else{
   let na=(aa.available_samples.ok_or("Unknown source duration")?/6)as u64;let nb=(bb.available_samples.ok_or("Unknown target duration")?/6)as u64;let common=na.min(nb);
   if common<4*8000{return Err(err("Waveform sync requires at least four seconds of overlap"))}
   let radius=u64::from(search_seconds)*8000;let length=16000u64;
   let mut points=vec![0,(common-length)/4,(common-length)/2,(common-length)*3/4,common-length];points.sort_unstable();points.dedup();
   let mut anchors=vec![];
   for at in points{r.check()?;let low=at.saturating_sub(radius);let high=(at+radius+length).min(nb);if high-low<length{continue}
    let x=mono(pa,at,length,r)?;let y=mono(pb,low,high-low,r)?;if let Some(a)=fft::anchor(&x,&y,at,low){anchors.push(a);}
   }
   let fit=fft::fit(anchors);report.status=fit.status;report.drift_ppm=Some(fit.drift_ppm);report.residual_samples_8k=Some(fit.residual_samples);report.anchors=fit.anchors;
   if matches!(report.status.as_str(),"constant"|"linear_drift"){report.offset_ticks=Some((fit.offset_samples*6.).round()as i64);}
  }
  r.check()?;if hash(pa)?!=*sa||hash(pb)?!=*sb{return Err(err("Sync source changed during analysis"))}
  let check=key(&report)?;if !path.exists(){save_new(&path,&(&cachekey,&report,check))?;}
 }
 let now=commands::status(journal)?;if now.revision!=revision||now.document_sha256!=digest{return Err(err("Sync report superseded"))}Ok(report)
}
/// Project a reviewed constant offset into the current clip geometry. Drift
/// is not silently corrected. Rounds once to the nearest sequence frame.
pub fn plan(doc:&migration::Document,reference:&str,target:&str,offset_ticks:i64)->Result<(i64,i64,commands::Action)>{
 let(_,a)=super::video(doc,reference)?;let(t,b)=super::video(doc,target)?;
 let clock=timebase::Clock::new(doc.sequence.profile.fps)?;
 let at=i64::try_from(clock.boundary(a.timeline.start.ticks.try_into()?)?)?;
 let ticks=at.checked_add(b.source_range.start.ticks).and_then(|v|v.checked_sub(a.source_range.start.ticks)).and_then(|v|v.checked_sub(offset_ticks)).ok_or("Sync overflow")?;
 if ticks<0{return Err(err("Alignment precedes sequence; reposition reference"))}
 let frame=RationalTime::new(ticks,Rate::AUDIO_48K)?.convert(clock.rate,Rounding::Nearest)?.ticks;
 let applied=i64::try_from(clock.boundary(frame.try_into()?)?)?;let residual=applied-ticks;
 let action=editorial_tools::validated(doc,commands::Edit::MoveVideo{id:target.into(),track:t.id.clone(),start_frame:frame})?;Ok((frame,residual,action))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn organization_timecode_drop_frame(){let r=Rate::FPS_29_97;assert!(timecode_ticks("00:01:00;00",r).is_err());assert_eq!(timecode_ticks("00:10:00;00",r).unwrap(),28_799_971);assert_eq!(timecode_ticks("00:00:01:00",Rate::FPS_30).unwrap(),48000);assert!(timecode_ticks("00:00:00;00",Rate::FPS_25).is_err());}
}
