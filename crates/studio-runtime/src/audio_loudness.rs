//! Stereo 48 kHz excerpt loudness, based on ITU-R BS.1770-5 Annex 1.
//! Coefficients are published mathematical constants, not upstream code.
//! Zero initial filter state at excerpt boundary. No true peak or compliance claim.
#![forbid(unsafe_code)]
use super::*;
const HOP:usize=4800;const MAX:usize=30*48000;
const SHELF:[f64;5]=[1.53512485958697,-2.69169618940638,1.19839281085285,-1.69065929318241,0.73248077421585];
const RLB:[f64;5]=[1.,-2.,1.,-1.99004745483398,0.99007225036621];
#[derive(Clone,Copy,Default)]struct Filter{z:[f64;2]}
impl Filter{fn step(&mut self,x:f64,c:[f64;5])->f64{let y=c[0]*x+self.z[0];self.z=[c[1]*x-c[3]*y+self.z[1],c[2]*x-c[4]*y];y}}
fn lu(e:f64)->f64{-0.691+10.*e.max(1e-30).log10()}
fn mean(x:&[f64])->Option<f64>{if x.is_empty(){None}else{Some(x.iter().sum::<f64>()/x.len()as f64)}}
fn gate(blocks:&[f64])->(Option<f64>,usize,usize,Option<f64>){
 let abs:Vec<_>=blocks.iter().copied().filter(|v|lu(*v)>-70.).collect();
 let Some(avg)=mean(&abs)else{return(None,0,0,None)};
 let relative=lu(avg)-10.;let selected:Vec<_>=abs.iter().copied().filter(|v|lu(*v)>relative).collect();
 (mean(&selected).map(lu),abs.len(),selected.len(),Some(relative))
}
#[derive(Clone,Debug,Serialize)]
pub struct Meter{pub integrated_lufs:Option<f64>,pub momentary_max_lufs:Option<f64>,pub short_term_max_lufs:Option<f64>,pub absolute_gate_blocks:usize,pub relative_gate_blocks:usize,pub complete_blocks:usize,pub relative_gate_lufs:Option<f64>,pub stereo_correlation:Option<f64>,pub mono_fold_loss_db:Option<f64>,pub left_dc:f64,pub right_dc:f64,pub left_rms_dbfs:Option<f64>,pub right_rms_dbfs:Option<f64>}
fn power_db(e:f64)->Option<f64>{(e>1e-20).then(||10.*e.log10())}
pub fn measure(x:&[[f32;2]],r:&Runner)->Result<Meter>{measure_scaled(x,1.,r)}
pub(crate) fn measure_scaled(x:&[[f32;2]],gain:f64,r:&Runner)->Result<Meter>{
 if x.is_empty()||x.len()>MAX||!gain.is_finite()||!(0.0..=1.).contains(&gain){return Err(err("Invalid excerpt meter range/gain"))}
 let mut filters=[[Filter::default();2];2];let mut hops=Vec::with_capacity(x.len()/HOP);let mut segment=0.;let(mut l,mut rr,mut cross,mut dc_l,mut dc_r)=(0.,0.,0.,0.,0.);
 for (i,p) in x.iter().enumerate(){
  if i%HOP==0{r.check()?}
  let a=p[0]as f64*gain;let b=p[1]as f64*gain;
  if p.iter().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid meter sample"))}
  l+=a*a;rr+=b*b;cross+=a*b;dc_l+=a;dc_r+=b;
  for (ch,v) in [a,b].into_iter().enumerate(){let y=filters[ch][0].step(v,SHELF);let y=filters[ch][1].step(y,RLB);segment+=y*y;}
  if (i+1)%HOP==0{hops.push(segment/HOP as f64);segment=0.;}
 }
 let blocks:Vec<_>=hops.windows(4).map(|w|w.iter().sum::<f64>()/4.).collect();
 let short=hops.windows(30).map(|w|w.iter().sum::<f64>()/30.).max_by(f64::total_cmp).filter(|e|*e>1e-20).map(lu);
 let (integrated,abs,rel,threshold)=gate(&blocks);
 let n=x.len()as f64;
 Ok(Meter{integrated_lufs:integrated,momentary_max_lufs:blocks.iter().copied().max_by(f64::total_cmp).filter(|e|*e>1e-20).map(lu),short_term_max_lufs:short,absolute_gate_blocks:abs,relative_gate_blocks:rel,complete_blocks:blocks.len(),relative_gate_lufs:threshold,stereo_correlation:if l*rr>1e-20{Some((cross/(l*rr).sqrt()).clamp(-1.,1.))}else{None},mono_fold_loss_db:if l+rr>1e-20{Some(10.*((l+rr+2.*cross)/(2.*(l+rr))).clamp(1e-15,1.).log10())}else{None},left_dc:dc_l/n,right_dc:dc_r/n,left_rms_dbfs:power_db(l/n),right_rms_dbfs:power_db(rr/n)})
}
#[cfg(test)]mod tests{
 use super::*;
 fn tone(hz:f64,amp:f64,seconds:usize,phase:f32)->Vec<[f32;2]>{(0..seconds*48000).map(|i|{let v=(amp*(2.*std::f64::consts::PI*hz*i as f64/48000.).sin())as f32;[v,v*phase]}).collect()}
 #[test]fn reference_tone_and_gain(){let r=Runner::default();let x=tone(997.,0.1,3,1.);let a=measure(&x,&r).unwrap();let b=measure_scaled(&x,0.5,&r).unwrap();assert!((a.integrated_lufs.unwrap()+20.).abs()<0.15,"{:?}",a);assert!((a.integrated_lufs.unwrap()-b.integrated_lufs.unwrap()-6.0206).abs()<0.001);assert_eq!(a.complete_blocks,27);assert!(a.short_term_max_lufs.is_some());}
 #[test]fn phase_and_short_silence(){let r=Runner::default();let a=measure(&tone(440.,0.1,1,-1.),&r).unwrap();assert!(a.stereo_correlation.unwrap()< -0.999);assert!(a.mono_fold_loss_db.unwrap()< -100.);assert!(a.integrated_lufs.is_some());let b=measure(&vec![[0.;2];48000],&r).unwrap();assert!(b.integrated_lufs.is_none());assert!(b.stereo_correlation.is_none());assert!(measure(&vec![[0.1;2];19199],&r).unwrap().integrated_lufs.is_none());}
 #[test]fn gates_exclude_quiet(){let r=Runner::default();let mut x=tone(997.,0.1,2,1.);x.extend(tone(997.,0.0001,2,1.));let a=measure(&x,&r).unwrap();assert!(a.relative_gate_blocks<a.complete_blocks);assert!(a.integrated_lufs.unwrap()> -22.);assert!(measure(&[[f32::NAN,0.]],&r).is_err());}
}

// Bounded offline pass after audition. Same K weighting and gating as measure().
// Uses the Annex 2 reference coefficients; full EBU corpus compliance is not yet established.
#[derive(Clone,Debug)]
pub struct ExcerptSummary{
 pub integrated_lufs:Option<f64>,pub momentary_max_lufs:Option<f64>,
 pub short_term_max_lufs:Option<f64>,pub estimated_true_peak_db:Option<f64>
}
// ITU-R BS.1770-5 (11/2023), Annex 2, pp.18–19: published numerical
// 48 coefficient, four-phase interpolator. Float64 needs no integer headroom shift.
const TP_COEFF:[[f64;12];4]=[
 [0.001708984375,0.010986328125,-0.0196533203125,0.033203125,-0.0594482421875,0.1373291015625,0.97216796875,-0.102294921875,0.047607421875,-0.026611328125,0.014892578125,-0.00830078125],
 [-0.0291748046875,0.029296875,-0.0517578125,0.089111328125,-0.16650390625,0.465087890625,0.77978515625,-0.2003173828125,0.1015625,-0.0582275390625,0.0330810546875,-0.0189208984375],
 [-0.0189208984375,0.0330810546875,-0.0582275390625,0.1015625,-0.2003173828125,0.77978515625,0.465087890625,-0.16650390625,0.089111328125,-0.0517578125,0.029296875,-0.0291748046875],
 [-0.00830078125,0.014892578125,-0.026611328125,0.047607421875,-0.102294921875,0.97216796875,0.1373291015625,-0.0594482421875,0.033203125,-0.0196533203125,0.010986328125,0.001708984375]
];
struct InterPeak{history:[[f64;2];12],pos:usize,peak:f64}
impl InterPeak{
 fn new()->Self{Self{history:[[0.;2];12],pos:0,peak:0.}}
 fn step(&mut self,p:[f64;2]){
  self.peak=self.peak.max(p[0].abs()).max(p[1].abs());
  self.history[self.pos]=p;self.pos=(self.pos+1)%12;
  for c in &TP_COEFF{let mut out=[0.;2];for (k,v) in c.iter().enumerate(){let f=self.history[(self.pos+k)%12];out[0]+=v*f[0];out[1]+=v*f[1];}self.peak=self.peak.max(out[0].abs()).max(out[1].abs());}
 }
}
pub(crate) fn measure_raw_excerpt(path:&Path,count:u64,r:&Runner)->Result<ExcerptSummary>{
 if count==0||count>MAX as u64||fs::metadata(path)?.len()!=count*8{return Err(err("Invalid raw excerpt"))}
 let mut f=File::open(path)?;measure_raw_stream(&mut f,count,r)
}
pub(crate) fn measure_raw_stream(f:&mut impl Read,count:u64,r:&Runner)->Result<ExcerptSummary>{
 if count==0||count>LIVE_MAX{return Err(err("Invalid raw excerpt length"))}
 let mut buf=[0u8;4096*8];let mut filters=[[Filter::default();2];2];let mut hops=Vec::with_capacity(count as usize/HOP);
 let mut peak=InterPeak::new();let(mut seg,mut n)=(0.,0usize);let mut left=count as usize;
 while left!=0{r.check()?;let take=left.min(4096);f.read_exact(&mut buf[..take*8])?;
  for b in buf[..take*8].chunks_exact(8){
   let p=[f32::from_le_bytes(b[..4].try_into()?)as f64,f32::from_le_bytes(b[4..].try_into()?)as f64];
   if p.iter().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid meter sample"))}
   peak.step(p);
   for (ch,v) in p.into_iter().enumerate(){let y=filters[ch][0].step(v,SHELF);let y=filters[ch][1].step(y,RLB);seg+=y*y;}
   n+=1;if n%HOP==0{hops.push(seg/HOP as f64);seg=0.;}
  }left-=take;
 }
 for _ in 0..12{peak.step([0.;2]);}
 let blocks:Vec<_>=hops.windows(4).map(|w|w.iter().sum::<f64>()/4.).collect();
 let max_lu=|x:Option<f64>|x.filter(|e|*e>1e-20).map(lu);
 Ok(ExcerptSummary{integrated_lufs:gate(&blocks).0,momentary_max_lufs:max_lu(blocks.iter().copied().max_by(f64::total_cmp)),short_term_max_lufs:max_lu(hops.windows(30).map(|w|w.iter().sum::<f64>()/30.).max_by(f64::total_cmp)),estimated_true_peak_db:(peak.peak>0.).then(||20.*peak.peak.log10())})
}
#[test]fn audio_meter_interpolated_peak_detects_intersample(){
 let mut p=InterPeak::new();for n in 0..2048{let x=0.9*(std::f64::consts::FRAC_PI_2*n as f64+std::f64::consts::FRAC_PI_4).sin();p.step([x,x]);}
 assert!(p.peak>0.85&&p.peak<1.1,"{}",p.peak);
}
#[test]fn audio_meter_streamed_loudness_matches_excerpt(){
 let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let path=tmp.0.join("meter.raw");
 let x:Vec<[f32;2]>=(0..48000).map(|i|{let v=(0.1*(2.*std::f64::consts::PI*997.*i as f64/48000.).sin())as f32;[v,v]}).collect();
 let mut f=File::create(&path).unwrap();for p in &x{for s in p{f.write_all(&s.to_le_bytes()).unwrap();}}drop(f);
 let a=measure(&x,&r).unwrap();let b=measure_raw_excerpt(&path,x.len()as u64,&r).unwrap();assert!((a.integrated_lufs.unwrap()-b.integrated_lufs.unwrap()).abs()<1e-10);
 assert_eq!(a.momentary_max_lufs,b.momentary_max_lufs);assert_eq!(a.short_term_max_lufs,b.short_term_max_lufs);
}

#[test]fn audio_meter_ebu_3341_synthetic_15_to_19(){
 // Analytically generated versions, not the official downloaded recordings.
 for (freq,amp,phase,target) in [(12000.,0.5,0.,-6.),(12000.,0.5,45.,-6.),(8000.,0.5,60.,-6.),(6000.,0.5,67.5,-6.),(12000.,1.41,45.,3.)]{
  let mut p=InterPeak::new();let n=48000usize;
  for i in 0..n{let fade=(i.min(n-1-i)as f64/480.).min(1.);let x=amp*fade*(2.*std::f64::consts::PI*freq*i as f64/48000.+phase*std::f64::consts::PI/180.).sin();p.step([x,x]);}
  for _ in 0..12{p.step([0.;2]);}
  let db=20.*p.peak.log10();assert!((target-0.4..=target+0.2).contains(&db),"{} Hz, {} deg: {}",freq,phase,db);
 }
}

/// Internal, authorized reference recordings only. No files are converted on disk,
/// no audio is played, and the original recordings never enter CI artifacts.
#[test]
#[ignore = "requires authorized local EBU originals v5.0, cases 15–23, FFmpeg and ffprobe"]
fn audio_meter_ebu_official_corpus(){
 use std::process::{Command,Stdio};
 assert_eq!(env::var("EDIT_EBU_AUTHORIZED").ok().as_deref(),Some("1"),"Confirm permitted internal R&D use or separate EBU permission first");
 let dir=PathBuf::from(env::var_os("EDIT_EBU_TP_DIR").expect("set EDIT_EBU_TP_DIR to authorized original WAV folder"));
 let runner=Runner::default();
 for i in 15..=23{
  let prefix=format!("seq-3341-{i}-");
  let matches:Vec<_>=fs::read_dir(&dir).unwrap().map(|e|e.unwrap().path()).filter(|p|p.file_name().and_then(|n|n.to_str()).is_some_and(|s|s.to_ascii_lowercase().starts_with(&prefix)&&s.to_ascii_lowercase().ends_with(".wav"))).collect();
  assert_eq!(matches.len(),1,"Missing or ambiguous original EBU case {i}");
  let path=&matches[0];let source_hash=hash(path).unwrap();
  let probe=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_entries","stream=codec_name,channels,sample_rate,duration_ts,time_base","-of","json"]).arg(path).output().unwrap();
  assert!(probe.status.success(),"ffprobe failed");
  let info:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();let s=&info["streams"][0];
  assert_eq!(s["sample_rate"],"48000");assert_eq!(s["channels"],2);assert_eq!(s["time_base"],"1/48000");assert!(s["codec_name"].as_str().is_some_and(|v|v.starts_with("pcm_")));
  let count=s["duration_ts"].as_u64().unwrap();assert!(count>0&&count<=MAX as u64);
  let mut child=Command::new("ffmpeg").args(["-nostdin","-v","error","-i"]).arg(path).args(["-map","0:a:0","-c:a","pcm_f32le","-f","f32le","pipe:1"]).stdout(Stdio::piped()).spawn().unwrap();
  let report=(||->Result<ExcerptSummary>{let mut stream=child.stdout.take().ok_or("Missing decoded PCM")?;let result=measure_raw_stream(&mut stream,count,&runner)?;let mut tail=[0;1];if stream.read(&mut tail)?!=0{return Err(err("Unexpected decoded PCM length"))}Ok(result)})();
  if report.is_err(){let _=child.kill();}assert!(child.wait().unwrap().success(),"EBU decoding failed");let report=report.unwrap();
  assert_eq!(hash(path).unwrap(),source_hash,"Original WAV changed during evaluation");
  let peak=report.estimated_true_peak_db.unwrap();let expected=if i<=18{-6.}else if i==19{3.}else{0.};
  println!("EBU case {i} © EBU original_sha256={source_hash} dBTP={peak:.5} expected={expected}");assert!((expected-0.4..=expected+0.2).contains(&peak),"EBU case {i}: {peak}");
 }
}

// Streaming stereo K-weighted analysis on the PCM feeder, never the device callback.
// Exact 100 ms hops, 400 ms/3 s sliding windows, full-session two-stage gate.
// Exact gated prefix, bounded by the existing two-hour sequence timebase.
#[derive(Clone,Copy,Debug,PartialEq,Serialize)]
pub struct LiveReading{pub end_frame:u64,pub momentary:Option<f64>,pub short_term:Option<f64>,pub integrated:Option<f64>}
pub(crate) const LIVE_MAX:u64=48000*crate::timebase::MAX_SECONDS;
// AVL order-statistic energy index. Positive finite energies only; duplicate
// values coalesce. Augmented subtree count/sum makes gated queries O(log n).
type EnergyTree=Option<Box<EnergyNode>>;
struct EnergyNode{e:f64,multiplicity:u64,height:i32,count:u64,sum:f64,left:EnergyTree,right:EnergyTree}
impl EnergyNode{
 fn height(t:&EnergyTree)->i32{t.as_ref().map_or(0,|n|n.height)}
 fn aggregate(t:&EnergyTree)->(u64,f64){t.as_ref().map_or((0,0.),|n|(n.count,n.sum))}
 fn refresh(&mut self){let(a,x)=Self::aggregate(&self.left);let(b,y)=Self::aggregate(&self.right);self.count=a+b+self.multiplicity;self.sum=x+y+self.e*self.multiplicity as f64;self.height=1+Self::height(&self.left).max(Self::height(&self.right));}
 fn rotate_right(mut n:Box<Self>)->Box<Self>{let mut x=n.left.take().expect("AVL left");n.left=x.right.take();n.refresh();x.right=Some(n);x.refresh();x}
 fn rotate_left(mut n:Box<Self>)->Box<Self>{let mut x=n.right.take().expect("AVL right");n.right=x.left.take();n.refresh();x.left=Some(n);x.refresh();x}
 fn insert(t:EnergyTree,e:f64)->Box<Self>{
  let Some(mut n)=t else{return Box::new(Self{e,multiplicity:1,height:1,count:1,sum:e,left:None,right:None})};
  match e.total_cmp(&n.e){std::cmp::Ordering::Less=>n.left=Some(Self::insert(n.left.take(),e)),std::cmp::Ordering::Greater=>n.right=Some(Self::insert(n.right.take(),e)),std::cmp::Ordering::Equal=>n.multiplicity+=1}
  n.refresh();let bal=Self::height(&n.left)-Self::height(&n.right);
  if bal>1{let l=n.left.as_ref().unwrap();if Self::height(&l.left)<Self::height(&l.right){n.left=Some(Self::rotate_left(n.left.take().unwrap()));}return Self::rotate_right(n)}
  if bal< -1{let r=n.right.as_ref().unwrap();if Self::height(&r.right)<Self::height(&r.left){n.right=Some(Self::rotate_right(n.right.take().unwrap()));}return Self::rotate_left(n)}
  n
 }
 fn above(t:&EnergyTree,threshold:f64)->(u64,f64){
  let Some(n)=t else{return(0,0.)};
  if lu(n.e)<=threshold{return Self::above(&n.right,threshold)}
  let(a,x)=Self::aggregate(&n.right);let(b,y)=Self::above(&n.left,threshold);
  (a+b+n.multiplicity,x+y+n.e*n.multiplicity as f64)
 }
 fn integrated(t:&EnergyTree)->Option<f64>{let(n,s)=Self::aggregate(t);if n==0{return None}let(k,v)=Self::above(t,lu(s/n as f64)-10.);(k>0).then(||lu(v/k as f64))}
}
pub(crate) struct LiveAnalyzer{filters:[[Filter;2];2],sum:f64,frames:u64,hops:std::collections::VecDeque<f64>,blocks:EnergyTree}
impl Default for LiveAnalyzer{fn default()->Self{Self{filters:[[Filter::default();2];2],sum:0.,frames:0,hops:std::collections::VecDeque::with_capacity(30),blocks:None}}}
impl LiveAnalyzer{
 // Feed the existing packed stereo window using fixed stack scratch, not a second PCM allocation.
 pub(crate) fn feed_bytes(&mut self,at:u64,pcm:&[u8])->Result<Vec<LiveReading>>{
  if pcm.len()%8!=0||at!=self.frames{return Err(err("Live PCM identity/length mismatch"))}
  let mut rows=Vec::with_capacity(pcm.len()/8/HOP+1);let mut scratch=[[0f32;2];256];let mut cursor=at;
  for bytes in pcm.chunks(256*8){let n=bytes.len()/8;for (dst,p) in scratch[..n].iter_mut().zip(bytes.chunks_exact(8)){*dst=[f32::from_le_bytes(p[..4].try_into().unwrap()),f32::from_le_bytes(p[4..].try_into().unwrap())];}
   if !self.feed(cursor,&scratch[..n],&mut rows){return Err(err("Invalid live PCM samples"))}cursor+=n as u64;
  }Ok(rows)
 }
 pub(crate) fn feed(&mut self,at:u64,pcm:&[[f32;2]],out:&mut Vec<LiveReading>)->bool{
  if at!=self.frames||pcm.len() as u64>LIVE_MAX-self.frames||pcm.iter().flatten().any(|x|!x.is_finite()||x.abs()>16.){return false}
  for p in pcm{
   for (ch,v) in p.iter().enumerate(){let y=self.filters[ch][0].step(*v as f64,SHELF);let y=self.filters[ch][1].step(y,RLB);self.sum+=y*y;}
   self.frames+=1;
   if self.frames%HOP as u64==0{
    if self.hops.len()==30{self.hops.pop_front();}self.hops.push_back(self.sum/HOP as f64);self.sum=0.;
    let n=self.hops.len();let power=|width:usize|if n>=width{Some(self.hops.iter().skip(n-width).sum::<f64>()/width as f64)}else{None};
    let moment=power(4);let short=power(30);
    if let Some(e)=moment.filter(|e|lu(*e)>-70.){self.blocks=Some(EnergyNode::insert(self.blocks.take(),e));}
    let integrated=EnergyNode::integrated(&self.blocks);
    let display=|v:Option<f64>|v.filter(|x|*x>1e-20).map(lu);
    out.push(LiveReading{end_frame:self.frames,momentary:display(moment),short_term:display(short),integrated});
   }
  }true
 }
}
#[test]fn audio_meter_live_loudness_chunk_and_prefix_parity(){
 let r=Runner::default();let x:Vec<[f32;2]>=(0..192000).map(|i|{let amp=if i<96000{0.1}else{0.025};let v=(amp*(2.*std::f64::consts::PI*997.*i as f64/48000.).sin())as f32;[v,-v]}).collect();
 let mut a=LiveAnalyzer::default();let mut out=Vec::new();let mut at=0;
 for chunk in x.chunks(4093){assert!(a.feed(at,chunk,&mut out));at+=chunk.len()as u64;}
 assert_eq!(out.len(),40);assert!(out[2].momentary.is_none());assert!(out[28].short_term.is_none());
 for i in [3,19,29,39]{let read=out[i];let prefix=measure(&x[..read.end_frame as usize],&r).unwrap();assert!((read.integrated.unwrap()-prefix.integrated_lufs.unwrap()).abs()<1e-10);}
 assert!(!a.feed(0,&x[..1],&mut out));assert_eq!(out.len(),40);
}

#[test]fn audio_meter_live_loudness_exceeds_old_thirty_second_limit(){
 let mut a=LiveAnalyzer::default();let mut out=Vec::new();let pcm=vec![[0.0,0.0];4800];for i in 0..310{assert!(a.feed(i*4800,&pcm,&mut out));}assert_eq!(a.hops.len(),30);assert_eq!(out.last().unwrap().end_frame,31*48000);assert!(out.last().unwrap().integrated.is_none());
}

#[test]fn audio_meter_live_loudness_tree_matches_reference(){let mut t=None;let mut values=vec![];for i in 0..72000{let e=10f64.powf(-6.+((i*7919)%72000)as f64/12000.);if lu(e)>-70.{values.push(e);t=Some(EnergyNode::insert(t,e));}if [100,1000,10000,71999].contains(&i){let a=EnergyNode::integrated(&t).unwrap();let b=gate(&values).0.unwrap();assert!((a-b).abs()<1e-9);assert!(EnergyNode::height(&t)<40);}}}
#[test]fn audio_meter_live_loudness_packed_chunks(){let pcm=[0.1f32.to_le_bytes(),(-0.1f32).to_le_bytes()].concat().repeat(19200);let mut a=LiveAnalyzer::default();let rows=a.feed_bytes(0,&pcm).unwrap();assert_eq!(rows.len(),4);assert_eq!(rows[3].end_frame,19200);assert!(rows[3].momentary.is_some());assert!(a.feed_bytes(0,&pcm).is_err());}
