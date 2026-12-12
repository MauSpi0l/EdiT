//! Single-producer, latest-window meter mailbox for submitted stereo PCM.
//! One atomic payload, no queue of PCM, no mutex, allocation or waiting in the tap.
use std::sync::atomic::{AtomicU64,AtomicU8,Ordering};

pub const WINDOW:usize=960; // 20 ms at 48 kHz.
const SCALE:f64=32767.0;

#[derive(Default)]
pub struct Meter {
    packed:AtomicU64,
    // 0 preparing, 1 submitted but no full window, 2 live, 3 finished.
    phase:AtomicU8,
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Reading { pub peak:[f64;2], pub rms:[f64;2] }
impl Meter {
    pub fn phase(&self)->u8 { self.phase.load(Ordering::Acquire) }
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
        assert_eq!(std::mem::size_of::<Meter>(),16);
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
