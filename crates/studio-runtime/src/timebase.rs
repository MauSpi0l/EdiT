//! One rational editorial clock. Source assets retain their own PTS; sequence
//! frame boundaries map to absolute 48k sample boundaries, not rounded durations.
use super::*;
use douno_core::{project_v2::Source,time::{Rate,RationalTime,Rounding,TimeRange}};
pub const MAX_SECONDS:u64=7200;
pub const RATES:[Rate;8]=[Rate::FPS_23_976,Rate::FPS_24,Rate::FPS_25,Rate::FPS_29_97,Rate::FPS_30,Rate::FPS_50,Rate::FPS_59_94,Rate::FPS_60];
#[derive(Clone,Copy,Debug,Serialize)]pub struct Clock{pub rate:Rate}
impl Clock{
 pub fn new(rate:Rate)->Result<Self>{rate.validate()?;let rate=rate.reduced();if !RATES.contains(&rate){return Err(err("Unsupported editorial frame rate"))}Ok(Self{rate})}
 pub fn max_frames(self)->u64{MAX_SECONDS*u64::from(self.rate.num)/u64::from(self.rate.den)}
 pub fn boundary(self,frame:u64)->Result<u64>{Ok(RationalTime::new(frame.try_into()?,self.rate)?.convert(Rate::AUDIO_48K,Rounding::Floor)?.ticks.try_into()?)}
 pub fn span(self,a:u64,b:u64)->Result<u64>{if a>b{return Err(err("Inverted frame interval"))}Ok(self.boundary(b)?.checked_sub(self.boundary(a)?).ok_or("Sample span underflow")?)}
 pub fn bytes(self,a:u64,b:u64)->Result<usize>{Ok(self.span(a,b)?.checked_mul(8).ok_or("PCM byte overflow")?.try_into()?)}
 pub fn check_duration(self,frames:u64)->Result<()>{if frames==0||frames>self.max_frames(){return Err(err("Sequence exceeds two-hour editorial budget"))}Ok(())}
 pub fn convert(self,frame:i64,target:Self,floor:bool)->Result<i64>{let t=RationalTime::new(frame,self.rate)?;Ok(if floor{t.convert(target.rate,Rounding::Floor)?}else{t.convert_exact(target.rate)?}.ticks)}
}
/// Exact by default. Explicit floor mode quantizes absolute timeline boundaries,
/// preserving source starts and rebuilding source ends; bounds/links revalidate.
pub(crate) fn change(d:&mut migration::Document,num:u32,den:u32,floor:bool)->Result<()>{
 let old=Clock::new(d.sequence.profile.fps)?;let next=Clock::new(Rate::new(num,den)?)?;
 if old.rate==next.rate{return Err(err("Sequence already uses requested rate"))}
 // Frame-indexed effects and graphics require dedicated retiming, never silent conversion.
 if !d.effects.is_empty()||!d.sequence.compositions.is_empty()||d.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.locked){return Err(err("Rate conversion requires unlocked sequence without frame-indexed effects or graphics"))}
 let frames=if d.native_start() && d.sequence.tracks.iter().all(|t|t.items.is_empty()){1}else{old.convert(d.sequence.frames,next,floor)?};next.check_duration(frames.try_into()?)?;
 for t in &mut d.sequence.tracks{for i in &mut t.items{
  let a=old.convert(i.timeline.start.ticks,next,floor)?;let b=old.convert(i.timeline.end_exclusive.ticks,next,floor)?;
  if a<0||b<=a{return Err(err("Rate conversion collapses clip interval"))}
  i.timeline=TimeRange::new_timeline(RationalTime::new(a,next.rate)?,RationalTime::new(b,next.rate)?)?;
  if !matches!(i.source,Source::Media(_)|Source::Loop(_)){return Err(err("Unsupported rate conversion source"))}
  let n:i64=next.span(a.try_into()?,b.try_into()?)?.try_into()?;
  i.source_range.end_exclusive.ticks=i.source_range.start.ticks.checked_add(n).ok_or("Source duration overflow")?;
 }}
 d.sequence.profile.fps=next.rate;d.sequence.frames=frames;d.sequence.samples=next.boundary(frames.try_into()?)?.try_into()?;
 d.check_edit()?;Ok(())
}
pub fn report(rate:Rate,start:u64,count:u64)->Result<Value>{let c=Clock::new(rate)?;let end=start.checked_add(count).ok_or("Range overflow")?;c.check_duration(end)?;if count==0{return Err(err("Empty timebase range"))}Ok(json!({"rate":c.rate,"start_frame":start,"frames":count,"sample_start":c.boundary(start)?,"sample_end":c.boundary(end)?,"samples":c.span(start,end)?,"max_sequence_frames":c.max_frames(),"max_sequence_seconds":MAX_SECONDS}))}
#[cfg(test)]mod tests{use super::*;
 #[test]fn all_rates_and_telescoping(){for r in RATES{let c=Clock::new(r).unwrap();let max=c.max_frames();let mut sum=0;for f in 0..max{sum+=c.span(f,f+1).unwrap();}assert_eq!(sum,c.boundary(max).unwrap());assert!(sum<=MAX_SECONDS*48000);assert!(c.check_duration(max+1).is_err());}}
 #[test]fn ntsc_absolute_boundaries(){let c=Clock::new(Rate::FPS_29_97).unwrap();assert_eq!(c.boundary(1).unwrap(),1601);assert_eq!(c.boundary(5).unwrap(),8008);assert_eq!(c.span(4,5).unwrap(),1602);let a=Clock::new(Rate::FPS_30).unwrap();let b=Clock::new(Rate::FPS_60).unwrap();assert_eq!(a.convert(31,b,false).unwrap(),62);assert!(a.convert(1,c,false).is_err());assert_eq!(a.convert(30,c,true).unwrap(),29);}
}

/// Exact constant-rate timestamp transform, anchored at source origin.
/// Signed input supports negative source PTS; output uses mathematical floor.
pub fn retime_pts(pts:i64,origin:i64,speed_num:u32,speed_den:u32)->Result<i64>{
    if speed_num==0||speed_den==0{return Err(err("Invalid speed ratio"));}
    let delta=i128::from(pts)-i128::from(origin);
    Ok((delta*i128::from(speed_den)).div_euclid(i128::from(speed_num)).try_into()?)
}
/// Inverse mapping on the 48k clock, retaining fractional source sample phase.
pub fn source_phase(clock:Clock,frame:u64,origin:u64,speed_num:u32,speed_den:u32)->Result<(u64,u64,u64)>{
    if speed_num==0||speed_den==0||frame>clock.max_frames(){return Err(err("Invalid temporal mapping"));}
    let den=u128::from(clock.rate.num)*u128::from(speed_den);
    let num=u128::from(frame)*48000*u128::from(clock.rate.den)*u128::from(speed_num);
    let whole=u64::try_from(num/den)?;
    Ok((origin.checked_add(whole).ok_or("Source overflow")?,(num%den).try_into()?,den.try_into()?))
}
#[cfg(test)]mod native_pts_tests{
    use super::*;
    #[test]fn signed_and_exact(){
        assert_eq!(retime_pts(900,100,5,4).unwrap(),640);
        assert_eq!(retime_pts(99,100,5,4).unwrap(),-1);
        assert!(retime_pts(0,0,0,1).is_err());
        let c=Clock::new(Rate::FPS_29_97).unwrap();
        let (whole,rem,den)=source_phase(c,1,0,1,1).unwrap();
        assert_eq!(whole,1601);assert_eq!(rem*5,den*3);
        assert_eq!(source_phase(c,30000,0,1,1).unwrap().0,48048000);
    }
}

/// Decoded PCM window, in sample frames (not scalar channel samples).
/// No allocation, no timestamp rebasing, exclusive end.
pub fn trim_pcm<T>(pcm:&[T],channels:usize,start:usize,end:usize)->Result<&[T]>{
    if channels==0||channels>32||pcm.len()%channels!=0||start>end||end>pcm.len()/channels{
        return Err(err("Invalid PCM window"));
    }
    Ok(&pcm[start*channels..end*channels])
}
/// Presentation-ordered decoded video timestamps, in a common timebase.
/// Duplicate or unordered PTS are rejected, not silently repaired.
pub struct FrameIndex<'a>{pts:&'a [i64],end:i64}
impl<'a> FrameIndex<'a>{
    pub fn new(pts:&'a [i64],end:i64)->Result<Self>{
        if pts.is_empty()||pts.windows(2).any(|p|p[0]>=p[1])||end<=pts[pts.len()-1]{
            return Err(err("Invalid presentation index"));
        }
        Ok(Self{pts,end})
    }
    pub fn trim(&self,start:i64,end:i64)->Result<std::ops::Range<usize>>{
        if start>end{return Err(err("Inverted picture window"));}
        Ok(self.pts.partition_point(|p|*p<start)..self.pts.partition_point(|p|*p<end))
    }
    /// Sample at an exact rational timestamp. No implicit padding outside source.
    /// Returns bracketing frame indices and fractional interpolation weight.
    pub fn sample(&self,num:i128,den:u64)->Result<(usize,usize,f64)>{
        if den==0{return Err(err("Invalid timestamp denominator"));}
        let d=i128::from(den);
        if num<i128::from(self.pts[0])*d||num>=i128::from(self.end)*d{
            return Err(err("Outside picture coverage"));
        }
        let a=self.pts.partition_point(|p|i128::from(*p)*d<=num)-1;
        let b=(a+1).min(self.pts.len()-1);
        let fraction=if a==b{0.}else{
            (num-i128::from(self.pts[a])*d) as f64/((i128::from(self.pts[b])-i128::from(self.pts[a]))*d) as f64
        };
        Ok((a,b,fraction))
    }
    /// CFR output frame mapped to source 48k PTS without accumulated rounding.
    pub fn cfr(&self,clock:Clock,frame:u64,origin:u64,speed_num:u32,speed_den:u32)->Result<(usize,usize,f64)>{
        let (whole,rem,den)=source_phase(clock,frame,origin,speed_num,speed_den)?;
        let num=i128::from(whole).checked_mul(i128::from(den)).and_then(|n|n.checked_add(i128::from(rem))).ok_or("PTS overflow")?;
        self.sample(num,den)
    }
}
#[cfg(test)]mod native_window_tests{
    use super::*;
    #[test]fn pcm_window(){assert_eq!(trim_pcm(&[1,2,3,4,5,6],2,1,3).unwrap(),&[3,4,5,6]);assert!(trim_pcm(&[1,2,3],2,0,1).is_err());}
    #[test]fn vfr_and_cfr(){
        let p=FrameIndex::new(&[0,1600,4000,4800],6400).unwrap();
        assert_eq!(p.trim(1600,4800).unwrap(),1..3);
        assert_eq!(p.sample(2800,1).unwrap(),(1,2,0.5));
        assert!(p.sample(6400,1).is_err());
        assert_eq!(p.cfr(Clock::new(Rate::FPS_60).unwrap(),1,0,1,1).unwrap(),(0,1,0.5));
        assert!(FrameIndex::new(&[0,0],1).is_err());
    }
}


/// Experimental piecewise-linear playback speed, anchored to the existing
/// absolute editorial clock. Rates are per mille. Integral is accumulated in
/// 1/2000 sample units at knots; never round each segment independently.
/// This maps time only: no decoding, audio stretch, journal edit or rendering.
#[derive(Clone, Debug)]
pub struct SpeedRamp {
    clock: Clock,
    first_frame: u64,
    last_frame: u64,
    samples: Vec<(u64, u32, u128)>,
}
impl SpeedRamp {
    pub fn new(clock: Clock, knots: &[(u64, u32)]) -> Result<Self> {
        if !(2..=64).contains(&knots.len())
            || knots.iter().any(|k| !(500..=2000).contains(&k.1))
            || knots.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(err("Invalid speed ramp knots"));
        }
        let (first_frame, last_frame) = (knots[0].0, knots[knots.len()-1].0);
        clock.check_duration(last_frame)?;
        let duration = clock.span(first_frame, last_frame)?;
        if duration == 0 || duration > 30*48000 {
            return Err(err("Speed ramp exceeds 30-second sample budget"));
        }
        let mut samples = Vec::with_capacity(knots.len());
        let mut prefix = 0u128;
        for (i, &(frame, rate)) in knots.iter().enumerate() {
            let sample = clock.span(first_frame, frame)?;
            if i > 0 {
                let (prev_sample, prev_rate, _): (u64, u32, u128) = samples[i-1];
                prefix += u128::from(sample-prev_sample)*u128::from(prev_rate+rate);
            }
            samples.push((sample, rate, prefix));
        }
        Ok(Self {clock, first_frame, last_frame, samples})
    }
    /// Exact source offset in sample units (whole, numerator, denominator).
    pub fn phase_at_frame(&self, frame: u64) -> Result<(u64, u64, u64)> {
        if frame < self.first_frame || frame > self.last_frame {
            return Err(err("Frame outside speed ramp"));
        }
        self.phase_at_sample(self.clock.span(self.first_frame, frame)?)
    }
    pub fn phase_at_sample(&self, sample: u64) -> Result<(u64, u64, u64)> {
        let last = self.samples.last().ok_or("Missing speed ramp")?;
        if sample > last.0 {return Err(err("Sample outside speed ramp"));}
        let i = self.samples.partition_point(|k| k.0 <= sample)-1;
        let (a, ra, prefix) = self.samples[i];
        let (num, den) = if i+1 == self.samples.len() {
            (prefix, 2000u128)
        } else {
            let (b, rb, _) = self.samples[i+1];
            let d = u128::from(b-a);
            let x = u128::from(sample-a);
            // Integral over a linear segment, positive even for deceleration.
            (prefix*d + x*(u128::from(ra)*(2*d-x)+u128::from(rb)*x), 2000*d)
        };
        Ok((u64::try_from(num/den)?,u64::try_from(num%den)?,u64::try_from(den)?))
    }
    /// Conservative exclusive coverage: reserve a fractional last sample.
    pub fn coverage_through_frame(&self, frame: u64) -> Result<u64> {
        let (whole, rem, _) = self.phase_at_frame(frame)?;
        Ok(whole+u64::from(rem != 0))
    }
    pub fn consumed_samples(&self) -> Result<u64> {
        self.coverage_through_frame(self.last_frame)
    }
    /// Query existing presentation index without creating a second decoder.
    /// The exclusive end is not a renderable output frame.
    pub fn picture(&self, index: &FrameIndex<'_>, frame: u64, origin: u64) -> Result<(usize,usize,f64)> {
        if frame >= self.last_frame {return Err(err("Outside ramp picture range"));}
        let (whole, rem, den) = self.phase_at_frame(frame)?;
        let absolute = origin.checked_add(whole).ok_or("Ramp source overflow")?;
        index.sample(i128::from(absolute)*i128::from(den)+i128::from(rem), den)
    }
}

#[cfg(test)]
mod progressive_speed_tests {
    use super::*;
    #[test]
    fn linear_acceleration_and_deceleration() {
        let c = Clock::new(Rate::FPS_30).unwrap();
        let r = SpeedRamp::new(c, &[(0,1000),(30,2000)]).unwrap();
        assert_eq!(r.phase_at_frame(15).unwrap().0,30000);
        assert_eq!(r.consumed_samples().unwrap(),72000);
        let d = SpeedRamp::new(c, &[(0,2000),(30,1000)]).unwrap();
        assert_eq!(d.phase_at_frame(15).unwrap().0,42000);
        assert_eq!(d.consumed_samples().unwrap(),72000);
    }
    #[test]
    fn fractional_coverage_no_segment_rounding() {
        let c = Clock::new(Rate::FPS_29_97).unwrap();
        let r = SpeedRamp::new(c, &[(1,1000),(2,1001),(3,1000)]).unwrap();
        let n = c.span(1,3).unwrap();
        assert_eq!(r.consumed_samples().unwrap(),(n*2001).div_ceil(2000));
        let flat = SpeedRamp::new(c, &[(1,1000),(3,1000)]).unwrap();
        assert_eq!(flat.consumed_samples().unwrap(),n);
        assert!(r.phase_at_frame(0).is_err());
        assert!(r.phase_at_frame(4).is_err());
    }
    #[test]
    fn picture_and_invalid_inputs() {
        let c = Clock::new(Rate::FPS_60).unwrap();
        let r = SpeedRamp::new(c, &[(0,1000),(2,2000)]).unwrap();
        let p = FrameIndex::new(&[0,800,1600,2400],3200).unwrap();
        assert_eq!(r.picture(&p,1,0).unwrap(),(1,2,0.25));
        assert!(r.picture(&p,2,0).is_err());
        assert!(SpeedRamp::new(c,&[(0,1000),(0,2000)]).is_err());
        assert!(SpeedRamp::new(c,&[(0,499),(2,1000)]).is_err());
        assert!(SpeedRamp::new(c,&[(0,1000),(1801,1000)]).is_err());
    }
}
