//! Single-producer, latest-window meter mailbox for submitted stereo PCM.
//! One atomic payload, no queue of PCM, no mutex, allocation or waiting in the tap.
use std::sync::{OnceLock,atomic::{AtomicU64,AtomicU8,Ordering}};

pub const WINDOW:usize=960; // 20 ms at 48 kHz.
const SCALE:f64=32767.0;

#[derive(Default)]
pub struct Meter {
    packed:AtomicU64,
    // 0 preparing, 1 submitted but no full window, 2 live, 3 finished.
    phase:AtomicU8,
    hold:AtomicU64,submitted:AtomicU64,misses:AtomicU64,underruns:AtomicU64,lag:AtomicU64,tap_max_ns:AtomicU64,first:AtomicU64,
    prepared:OnceLock<Prepared>,
    advanced:OnceLock<crate::audio_loudness::ExcerptSummary>,
    live:std::sync::Mutex<Vec<crate::audio_loudness::LiveReading>>,
    live_invalid:AtomicU8,
}
pub struct Prepared{pub timeline:crate::audio_graph::MeterTimeline,pub tracks:Vec<String>,pub buses:Vec<String>}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Reading { pub peak:[f64;2], pub rms:[f64;2] }
impl Meter {
    pub fn prepared(&self)->Option<&Prepared>{self.prepared.get()}
    pub(crate) fn prepare(&self,p:Prepared){let _=self.prepared.set(p);}
    pub fn submitted(&self)->u64{self.submitted.load(Ordering::Acquire)}
    pub fn held(&self)->[f64;2]{let p=self.hold.load(Ordering::Acquire);[f32::from_bits(p as u32)as f64,f32::from_bits((p>>32)as u32)as f64]}
    pub fn diagnostics(&self)->(u64,u64,Option<u64>,u64,Option<u64>){(self.misses.load(Ordering::Relaxed),self.underruns.load(Ordering::Relaxed),self.lag.load(Ordering::Relaxed).checked_sub(1),self.tap_max_ns.load(Ordering::Relaxed),self.first.load(Ordering::Relaxed).checked_sub(1))}
    pub(crate) fn miss(&self){self.misses.fetch_add(1,Ordering::Relaxed);}
    pub(crate) fn delivery(&self,got:usize,want:usize,lag:Option<u64>,ns:u64,first_us:u64){
     if got<want{self.underruns.fetch_add(1,Ordering::Relaxed);}
     self.lag.store(lag.map_or(0,|v|v.saturating_add(1)),Ordering::Relaxed);
     self.tap_max_ns.fetch_max(ns,Ordering::Relaxed);
     if got!=0{if self.submitted.load(Ordering::Relaxed)==0{self.first.store(first_us.saturating_add(1),Ordering::Relaxed);}self.submitted.fetch_add(got as u64,Ordering::Release);}
    }
    pub(crate) fn feed_loudness(&self,a:&mut crate::audio_loudness::LiveAnalyzer,at:u64,pcm:&[[f32;2]]){
        // Only the non-real-time PCM feeder takes this lock. UI uses try_lock.
        if self.live_invalid.load(Ordering::Relaxed)!=0{return}
        if let Ok(mut rows)=self.live.lock(){if !a.feed(at,pcm,&mut rows){self.live_invalid.store(1,Ordering::Release);}let excess=rows.len().saturating_sub(64);if excess>0{rows.drain(..excess);}}
        else{self.live_invalid.store(1,Ordering::Release);}
    }
    pub fn live_loudness_invalid(&self)->bool{self.live_invalid.load(Ordering::Acquire)!=0}
    pub fn live_loudness(&self)->Option<crate::audio_loudness::LiveReading>{
        if self.live_loudness_invalid(){return None}
        let n=self.submitted()/4800;let rows=self.live.try_lock().ok()?;
        let end=n.checked_mul(4800)?;rows.binary_search_by_key(&end,|r|r.end_frame).ok().and_then(|i|rows.get(i)).copied()
    }
    pub fn phase(&self)->u8 { self.phase.load(Ordering::Acquire) }
    pub fn advanced(&self)->Option<&crate::audio_loudness::ExcerptSummary>{self.advanced.get()}
    pub(crate) fn set_advanced(&self,p:crate::audio_loudness::ExcerptSummary){let _=self.advanced.set(p);}
    pub(crate) fn analyzing(&self){self.phase.store(4,Ordering::Release);}
    pub fn finish(&self){self.phase.store(3,Ordering::Release);}
    pub fn reading(&self)->Option<Reading>{
        if self.phase()!=2{return None}
        let p=self.packed.load(Ordering::Acquire);
        let level=|i:u32| ((p>>(i*16))&65535) as f64/SCALE;
        Some(Reading{peak:[level(0),level(1)],rms:[level(2),level(3)]})
    }
}

#[derive(Default)]
pub struct Tap { count:usize, peak:[f64;2], squares:[f64;2] }
impl Tap {
    /// Observe only frames actually drained into the device buffer. No silence
    /// padding or unsubmitted source samples are counted.
    pub fn observe(&mut self,data:&[f32],meter:&Meter,final_block:bool){
        if !data.is_empty()&&meter.phase.load(Ordering::Relaxed)==0 {
            meter.phase.store(1,Ordering::Release);
        }
        for pair in data.chunks_exact(2){
            for ch in 0..2{
                // Non-finite samples are ignored for metering only; never alter PCM.
                let x=if pair[ch].is_finite(){f64::from(pair[ch])}else{0.};
                self.peak[ch]=self.peak[ch].max(x.abs());
                self.squares[ch]+=x*x;
            }
            self.count+=1;
            if self.count==WINDOW{self.publish(meter);}
        }
        if final_block&&self.count!=0{self.publish(meter);}
    }
    fn publish(&mut self,meter:&Meter){
        let rms=self.squares.map(|x|(x/self.count as f64).sqrt());
        let values=[self.peak[0],self.peak[1],rms[0],rms[1]];
        let mut packed=0u64;
        for (i,v) in values.into_iter().enumerate(){
            // Floor preserves the below-full-scale distinction; saturate above +6 dBFS.
            packed|=((v*SCALE).clamp(0.,65535.) as u64)<<(i*16);
        }
        let old=meter.held();let l=(old[0].max(self.peak[0])as f32).to_bits()as u64;let rr=(old[1].max(self.peak[1])as f32).to_bits()as u64;
        meter.hold.store(l|(rr<<32),Ordering::Release);
        meter.packed.store(packed,Ordering::Release);
        meter.phase.store(2,Ordering::Release);
        *self=Self::default();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn meter_stereo_peak_rms_and_partial_windows(){
        let m=Meter::default();let mut t=Tap::default();
        let pcm=[0.5,-1.0,0.0,0.0];
        t.observe(&pcm[..2],&m,false);assert_eq!(m.phase(),1);assert!(m.reading().is_none());
        t.observe(&pcm[2..],&m,true);
        let r=m.reading().unwrap();
        assert!((r.peak[0]-0.5).abs()<1./SCALE);assert_eq!(r.peak[1],1.);
        assert!((r.rms[0]-0.5/2f64.sqrt()).abs()<1./SCALE);
        assert!((r.rms[1]-1./2f64.sqrt()).abs()<1./SCALE);
        assert_eq!(t.count,0);
        m.finish();assert!(m.reading().is_none());
    }
    #[test] fn meter_latest_slot_silence_and_over_range(){
        let m=Meter::default();let mut t=Tap::default();
        let pcm=[1.5,-0.99999].repeat(WINDOW);
        t.observe(&pcm,&m,false);
        let r=m.reading().unwrap();assert!(r.peak[0]>1.);assert!(r.peak[1]<1.);
        t.observe(&[0.,0.].repeat(WINDOW),&m,false);
        assert_eq!(m.reading().unwrap(),Reading{peak:[0.;2],rms:[0.;2]});
        assert_eq!(m.held()[0],1.5);assert!(m.held()[1]<1.);assert_eq!(std::mem::size_of::<AtomicU64>(),8);
    }
    #[test] fn meter_callback_partition_invariance(){
        let pcm=[0.25,-0.75].repeat(WINDOW*2+11);
        let a=Meter::default();let b=Meter::default();
        let mut x=Tap::default();let mut y=Tap::default();
        x.observe(&pcm,&a,true);
        for block in pcm.chunks(74){y.observe(block,&b,false);}
        y.observe(&[],&b,true);
        assert_eq!(a.reading(),b.reading());
    }
}

#[test]fn audio_meter_live_loudness_only_exposes_submitted_windows(){
 let meter=Meter::default();let mut analyzer=crate::audio_loudness::LiveAnalyzer::default();let pcm=vec![[0.1,-0.1];19200];meter.feed_loudness(&mut analyzer,0,&pcm);
 assert!(meter.live_loudness().is_none());meter.delivery(4800,4800,None,0,0);let first=meter.live_loudness().unwrap();assert_eq!(first.end_frame,4800);assert!(first.momentary.is_none());
 meter.delivery(14400,14400,None,0,0);assert_eq!(meter.live_loudness().unwrap().end_frame,19200);assert!(meter.live_loudness().unwrap().momentary.is_some());
 meter.feed_loudness(&mut analyzer,0,&pcm[..1]);assert!(meter.live_loudness_invalid());assert!(meter.live_loudness().is_none());
}
