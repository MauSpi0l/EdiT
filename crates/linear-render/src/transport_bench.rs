//! Concurrent synthetic A/B transport diagnostic. Not a device benchmark.
#![forbid(unsafe_code)]
use crate::{audio_queue::AudioQueue,spsc_pcm};
use douno_core::Result;
use sha2::{Digest,Sha256};
use std::{sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};

#[derive(serde::Serialize,Debug)]
pub struct Run {
    pub provider: &'static str, pub elapsed_ns: u128, pub frames: u64,
    pub full_events: u64, pub empty_events: u64, pub sha256: String,
}
#[derive(serde::Serialize,Debug)]
pub struct Comparison {
    pub scope: &'static str, pub capacity_frames: usize,
    pub reference: Run, pub atomic: Run, pub hardware_tested: bool,
}
fn frame(i:u64)->[f32;2] {
    let a=(i%65521) as f32/65536.;
    [a,-a]
}
fn expired(cancel:&AtomicBool,deadline:Instant)->bool {
    cancel.load(Ordering::Acquire)||Instant::now()>=deadline
}
fn run<P,C>(name:&'static str,capacity:usize,total:u64,mut push:P,mut pop:C,cancel:&AtomicBool,limit:Duration)->Result<Run>
where P:FnMut(u64,&[[f32;2]])->usize+Send,C:FnMut(u64,&mut [f32])->usize {
    let started=Instant::now();let deadline=started+limit;let chunk=capacity.min(1024);
    let (full,empty,hash)=std::thread::scope(|scope|->Result<_>{
        let producer=scope.spawn(move||->Result<u64>{
            let mut block=vec![[0.;2];chunk];let mut at=0u64;let mut full=0;
            while at<total {
                if expired(cancel,deadline){return Err("transport producer cancelled or timed out".into())}
                let n=(total-at).min(chunk as u64) as usize;
                for (i,x) in block[..n].iter_mut().enumerate(){*x=frame(at+i as u64);}
                let accepted=push(at,&block[..n]);
                if accepted>n{return Err("producer overreported".into())}
                if accepted==0{full+=1;std::thread::yield_now();}
                at+=accepted as u64;
            }
            Ok(full)
        });
        let result=(||->Result<_>{
            let mut out=vec![0.;chunk*2];let mut at=0u64;let mut empty=0;let mut hash=Sha256::new();
            while at<total{
                if expired(cancel,deadline){return Err("transport consumer cancelled or timed out".into())}
                let n=(total-at).min(chunk as u64) as usize;
                let got=pop(at,&mut out[..n*2]);
                if got>n{return Err("consumer overreported".into())}
                if got==0{empty+=1;std::thread::yield_now();continue;}
                for (i,pair) in out[..got*2].chunks_exact(2).enumerate(){
                    let expected=frame(at+i as u64);
                    if pair[0].to_bits()!=expected[0].to_bits()||pair[1].to_bits()!=expected[1].to_bits(){
                        return Err("transport changed, duplicated or reordered PCM".into())
                    }
                    hash.update(pair[0].to_bits().to_le_bytes());hash.update(pair[1].to_bits().to_le_bytes());
                }
                at+=got as u64;
            }
            Ok((empty,format!("{:x}",hash.finalize())))
        })();
        if result.is_err(){cancel.store(true,Ordering::Release);}
        let full=producer.join().map_err(|_|"transport producer panicked")??;
        let (empty,hash)=result?;Ok((full,empty,hash))
    })?;
    Ok(Run{provider:name,elapsed_ns:started.elapsed().as_nanos(),frames:total,full_events:full,empty_events:empty,sha256:hash})
}
pub fn compare(capacity:usize,total:u64)->Result<Comparison>{
    if !(1..=2_000_000).contains(&total){return Err("frames must be 1..2000000".into())}
    let (mut tx,mut rx)=spsc_pcm::channel(capacity)?;
    let reference=Arc::new(Mutex::new((AudioQueue::new(capacity),0u64)));
    let write=reference.clone();let read=reference.clone();
    let cancel=AtomicBool::new(false);
    let a=run("reference_mutex",capacity,total,move|at,frames|{
        let mut s=write.lock().unwrap_or_else(|e|e.into_inner());
        let cursor=s.1;
        let Some(plan)=s.0.plan(0,cursor,total,frames.len()) else{return 0};
        if plan.at!=at{return 0}
        if s.0.commit_frames(plan,0,cursor,&frames[..plan.count]){plan.count}else{0}
    },move|at,out|{
        let mut s=read.lock().unwrap_or_else(|e|e.into_inner());
        if s.1!=at{return 0}
        let limit=out.len()/2;let n=s.0.drain_interleaved(out,limit);s.1+=n as u64;n
    },&cancel,Duration::from_secs(30))?;
    let b=run("atomic_spsc",capacity,total,move|_,frames|tx.push(frames),move|_,out|rx.pop_interleaved(out),&cancel,Duration::from_secs(30))?;
    if a.sha256!=b.sha256{return Err("transport comparison mismatch".into())}
    Ok(Comparison{scope:"two_thread_synthetic_transfer_validation_and_hash",capacity_frames:capacity,reference:a,atomic:b,hardware_tested:false})
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn concurrent_identical_with_partial_tail(){
        let c=compare(64,20003).unwrap();assert_eq!(c.reference.sha256,c.atomic.sha256);assert_eq!(c.atomic.frames,20003);
        assert!(compare(3,10).is_err());assert!(compare(64,0).is_err());
    }
    #[test]fn cancellation_and_stalled_producer_terminate(){
        let cancel=AtomicBool::new(true);
        assert!(run("cancelled",64,10,|_,_|0,|_,_|0,&cancel,Duration::from_secs(1)).is_err());
        let cancel=AtomicBool::new(false);
        assert!(run("stalled",64,10,|_,_|0,|_,_|0,&cancel,Duration::from_millis(10)).is_err());
    }
}
