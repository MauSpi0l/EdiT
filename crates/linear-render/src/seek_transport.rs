//! Seek-generation handshake layered on the existing SPSC queue.
//! One control owner, producer and consumer. No unsafe, mutex or allocation
//! in the data/control operations. No promise about physical device buffers.
#![forbid(unsafe_code)]
use crate::{audio_queue::{AudioQueue, decode_pcm}, spsc_pcm::{self, Producer, Consumer}};
use douno_core::Result;
use sha2::{Digest, Sha256};
use std::{fs::File, io::{Read, Seek, SeekFrom}, path::Path,
          sync::{Arc, atomic::{AtomicU64, Ordering}}, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);
impl Ticket {
    pub fn generation(self) -> u32 { (self.0 >> 32) as u32 }
    pub fn sample(self) -> u32 { self.0 as u32 }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill { ticket: Ticket, pub at: u32, pub count: usize }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadBlock { pub ticket: Ticket, pub at: u32, pub count: usize }
struct Shared {
    request: AtomicU64,
    producer_ack: AtomicU64,
    consumer_ack: AtomicU64,
    total: u32,
}
pub struct Control { shared: Arc<Shared>, generation: u32 }
pub struct Writer { shared: Arc<Shared>, queue: Producer, active: Ticket, next: u32 }
pub struct Reader { shared: Arc<Shared>, queue: Consumer, active: Ticket, next: u32 }
pub fn channel(capacity: usize, total: u32) -> Result<(Control, Writer, Reader)> {
    let (tx, rx) = spsc_pcm::channel(capacity)?;
    let s = Arc::new(Shared { request: AtomicU64::new(0), producer_ack: AtomicU64::new(0),
        consumer_ack: AtomicU64::new(0), total });
    Ok((Control { shared: s.clone(), generation: 0 },
        Writer { shared: s.clone(), queue: tx, active: Ticket(0), next: 0 },
        Reader { shared: s, queue: rx, active: Ticket(0), next: 0 }))
}
impl Shared {
    fn requested(&self) -> Ticket { Ticket(self.request.load(Ordering::Acquire)) }
}
impl Control {
    /// Publish generation and sample atomically. EOF allowed, overflow rejected.
    pub fn seek(&mut self, sample: u32) -> Result<Ticket> {
        if sample > self.shared.total { return Err("seek outside PCM".into()); }
        let generation = self.generation.checked_add(1).ok_or("seek generation exhausted")?;
        let t = Ticket(((generation as u64) << 32) | sample as u64);
        self.generation = generation;
        self.shared.request.store(t.0, Ordering::Release);
        Ok(t)
    }
}
impl Writer {
    /// Acknowledging a request means the sole producer is quiescent for the old ticket.
    /// Do not publish until consumer flushes and acknowledges this same ticket.
    pub fn prepare(&mut self, max: usize) -> Option<Fill> {
        let t = self.shared.requested();
        if self.active != t {
            self.active = t;
            self.next = t.sample();
            self.shared.producer_ack.store(t.0, Ordering::Release);
        }
        if self.queue.peer_closed() || self.shared.consumer_ack.load(Ordering::Acquire) != t.0
            || self.shared.requested() != t { return None; }
        let count = max.min((self.shared.total - self.next) as usize);
        (count != 0).then_some(Fill { ticket: t, at: self.next, count })
    }
    /// An old read completion cannot publish after prepare observes a newer seek.
    /// In-flight publications are discarded by the consumer before acknowledging.
    /// Returns accepted prefix; caller must obtain a fresh plan before retrying.
    pub fn publish(&mut self, fill: Fill, frames: &[[f32; 2]]) -> usize {
        if fill.ticket != self.active || fill.at != self.next || fill.count != frames.len()
            || fill.count > (self.shared.total - self.next) as usize
            || self.shared.requested() != self.active
            || self.shared.consumer_ack.load(Ordering::Acquire) != self.active.0 {
            return 0;
        }
        let n = self.queue.push(frames);
        self.next += n as u32;
        n
    }
}
impl Reader {
    /// Silence while a seek is pending. After producer quiescence, drop the old
    /// published prefix in O(1), reanchor and acknowledge. No other thread drains.
    pub fn read(&mut self, out: &mut [f32]) -> Option<ReadBlock> {
        out.fill(0.0);
        let t = self.shared.requested();
        if self.active != t {
            if self.shared.producer_ack.load(Ordering::Acquire) != t.0 { return None; }
            self.queue.discard_published();
            self.active = t;
            self.next = t.sample();
            self.shared.consumer_ack.store(t.0, Ordering::Release);
        }
        if self.shared.requested() != t { return None; }
        let at = self.next;
        let limit = (out.len() / 2).min((self.shared.total - at) as usize);
        let n = self.queue.pop_interleaved(&mut out[..limit * 2]);
        self.next += n as u32;
        if self.shared.requested() != t {
            out.fill(0.0);
            return None;
        }
        Some(ReadBlock { ticket: t, at, count: n })
    }
}
fn hash_samples(hash: &mut Sha256, samples: &[f32]) {
    for v in samples { hash.update(v.to_bits().to_le_bytes()); }
}
#[derive(Debug, serde::Serialize)]
pub struct SeekAudit {
    pub provider: &'static str,
    pub source_frames: u32,
    pub capacity_frames: usize,
    pub seeks_verified: usize,
    pub stale_publications_rejected: usize,
    pub verified_frames: u64,
    pub hardware_tested: bool,
}
/// Exercise real premix PCM at several positions, including repeated seeks and EOF.
/// No hardware or OS audio clock, no concurrent file mutation certification.
pub fn audit_seek(path: &Path, capacity: usize) -> Result<SeekAudit> {
    if !std::fs::metadata(path)?.is_file() { return Err("PCM must be a regular file".into()); }
    let mut f = File::open(path)?;
    let m = f.metadata()?;
    let bytes = m.len();
    if !m.is_file() || bytes == 0 || bytes > 512 * 1024 * 1024 || bytes % 8 != 0 {
        return Err("PCM length must be aligned, nonzero and <=512 MiB".into());
    }
    let total = (bytes / 8) as u32;
    let (mut control, mut writer, mut reader) = channel(capacity, total)?;
    let chunk = capacity.min(4096);
    let mut raw = vec![0; chunk * 8];
    let mut decoded = vec![[0.; 2]; chunk];
    let mut out = vec![0.; chunk * 2];
    let mut verified = 0u64;
    let mut rejected = 0;
    let targets = [total/2, 0, total.saturating_sub(1), total/2, total];
    for target in targets {
        // Leave previously queued PCM outstanding whenever the source permits.
        let old = writer.prepare(chunk);
        if let Some(plan) = old {
            f.seek(SeekFrom::Start(plan.at as u64 * 8))?;
            f.read_exact(&mut raw[..plan.count * 8])?;
            if !decode_pcm(&raw[..plan.count * 8], &mut decoded[..plan.count]) { return Err("invalid PCM".into()); }
            if writer.publish(plan, &decoded[..plan.count]) != plan.count { return Err("could not prime old queue".into()); }
        }
        let pending = writer.prepare(chunk);
        let ticket = control.seek(target)?;
        if reader.read(&mut out).is_some() || out.iter().any(|v| v.to_bits() != 0) {
            return Err("seek did not silence stale PCM".into());
        }
        if let Some(p) = pending {
            if writer.publish(p, &decoded[..p.count]) != 0 { return Err("stale PCM accepted".into()); }
            rejected += 1;
        }
        if writer.prepare(chunk).is_some() { return Err("writer advanced before flush".into()); }
        let ack = reader.read(&mut out).ok_or("consumer did not acknowledge seek")?;
        if ack.ticket != ticket || ack.at != target || ack.count != 0 { return Err("stale data survived seek".into()); }
        if let Some(plan) = writer.prepare(chunk) {
            f.seek(SeekFrom::Start(plan.at as u64 * 8))?;
            f.read_exact(&mut raw[..plan.count * 8])?;
            if !decode_pcm(&raw[..plan.count * 8], &mut decoded[..plan.count]) { return Err("invalid PCM".into()); }
            if writer.publish(plan, &decoded[..plan.count]) != plan.count { return Err("short publish".into()); }
            let b = reader.read(&mut out).ok_or("unexpected pending seek")?;
            let mut actual = Sha256::new();
            hash_samples(&mut actual, &out[..b.count * 2]);
            if b.ticket != ticket || b.at != target || b.count != plan.count
                || actual.finalize()[..] != Sha256::digest(&raw[..plan.count * 8])[..] {
                return Err("seek PCM integrity mismatch".into());
            }
            verified += b.count as u64;
        } else if target != total { return Err("unexpected EOF".into()); }
    }
    if f.metadata()?.len() != bytes { return Err("PCM size changed during audit".into()); }
    Ok(SeekAudit { provider: "native_spsc_seek_diagnostic", source_frames: total,
        capacity_frames: capacity, seeks_verified: targets.len(),
        stale_publications_rejected: rejected, verified_frames: verified, hardware_tested: false })
}

#[derive(Debug, serde::Serialize)]
pub struct Bench {
    pub scope: &'static str, pub capacity_frames: usize, pub frames: u64,
    pub reference_ns: u128, pub atomic_ns: u128, pub reference_sha256: String,
    pub atomic_sha256: String, pub hardware_tested: bool,
}
/// Same-thread, identical synthetic input, allocations before timing.
/// Includes hashing in both paths. This is not a contended or device benchmark.
pub fn benchmark(capacity: usize, frames: u64) -> Result<Bench> {
    if !(1..=10_000_000).contains(&frames) { return Err("frames must be 1..10000000".into()); }
    let (mut tx, mut rx) = spsc_pcm::channel(capacity)?;
    let mut reference = AudioQueue::new(capacity);
    let chunk = capacity.min(4096);
    let data: Vec<_> = (0..chunk).map(|i| [i as f32 / 4096., -(i as f32) / 4096.]).collect();
    let mut out = vec![0.; chunk * 2];
    let mut hash = Sha256::new();
    let start = Instant::now();
    let mut at = 0;
    while at < frames {
        let plan = reference.plan(0, at, frames, chunk).ok_or("reference fill failed")?;
        if !reference.commit_frames(plan, 0, at, &data[..plan.count]) { return Err("reference commit failed".into()); }
        let n = reference.drain_interleaved(&mut out, plan.count);
        if n != plan.count { return Err("reference drain failed".into()); }
        hash_samples(&mut hash, &out[..n*2]);
        at += n as u64;
    }
    let reference_ns = start.elapsed().as_nanos();
    let reference_sha256 = format!("{:x}", hash.finalize());
    let mut hash = Sha256::new();
    let start = Instant::now();
    let mut at = 0;
    while at < frames {
        let count = (frames-at).min(chunk as u64) as usize;
        if tx.push(&data[..count]) != count { return Err("atomic fill failed".into()); }
        let n = rx.pop_interleaved(&mut out[..count*2]);
        if n != count { return Err("atomic drain failed".into()); }
        hash_samples(&mut hash, &out[..n*2]);
        at += n as u64;
    }
    let atomic_ns = start.elapsed().as_nanos();
    let atomic_sha256 = format!("{:x}", hash.finalize());
    if reference_sha256 != atomic_sha256 { return Err("benchmark PCM differs".into()); }
    Ok(Bench { scope: "single_thread_transfer_and_hash_no_mutex_or_device", capacity_frames: capacity,
        frames, reference_ns, atomic_ns, reference_sha256, atomic_sha256, hardware_tested: false })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seek_rejects_pending_and_flushes_published() {
        let (mut c,mut w,mut r)=channel(4,100).unwrap();
        let p=w.prepare(2).unwrap();
        assert_eq!(w.publish(p,&[[1.,2.];2]),2);
        let old=w.prepare(2).unwrap();
        let t=c.seek(40).unwrap();
        let mut out=[9.;8];
        assert!(r.read(&mut out).is_none()); assert_eq!(out,[0.;8]);
        assert_eq!(w.publish(old,&[[3.,4.];2]),0);
        assert!(w.prepare(2).is_none());
        assert_eq!(r.read(&mut out).unwrap(),ReadBlock{ticket:t,at:40,count:0});
        let p=w.prepare(2).unwrap(); assert_eq!(p.at,40);
        assert_eq!(w.publish(p,&[[5.,6.];2]),2);
        assert_eq!(r.read(&mut out).unwrap(),ReadBlock{ticket:t,at:40,count:2});
        assert_eq!(out,[5.,6.,5.,6.,0.,0.,0.,0.]);
    }
    #[test]
    fn superseded_and_repeated_position_are_distinct() {
        let (mut c,mut w,mut r)=channel(2,10).unwrap();
        let a=c.seek(3).unwrap(); assert!(w.prepare(2).is_none());
        let b=c.seek(3).unwrap(); assert_ne!(a,b);
        assert!(r.read(&mut [0.;4]).is_none());
        assert!(w.prepare(2).is_none());
        assert_eq!(r.read(&mut [0.;4]).unwrap().ticket,b);
        let p=w.prepare(3).unwrap(); assert_eq!(w.publish(p,&[[1.,1.];3]),2);
        assert_eq!(w.publish(p,&[[1.,1.];3]),0);
        assert_eq!(r.read(&mut [0.;4]).unwrap().count,2);
        assert!(c.seek(11).is_err());
        let t=c.seek(10).unwrap();
        assert!(w.prepare(2).is_none());
        assert_eq!(r.read(&mut [0.;4]).unwrap(),ReadBlock{ticket:t,at:10,count:0});
        assert!(w.prepare(2).is_none());
        c.generation=u32::MAX; assert!(c.seek(0).is_err());
    }
    #[test]
    fn thread_handoff_does_not_deliver_old_generation() {
        let (mut c,mut w,mut r)=channel(8,100).unwrap();
        let p=w.prepare(8).unwrap(); assert_eq!(w.publish(p,&[[9.,9.];8]),8);
        let ticket=c.seek(70).unwrap();
        let mut out=[0.;8];
        assert!(r.read(&mut out).is_none());
        let mut w=std::thread::spawn(move||{assert!(w.prepare(4).is_none());w}).join().unwrap();
        let (r,ack)=std::thread::spawn(move||{let mut buf=[0.;8];let ack=r.read(&mut buf).unwrap();(r,ack)}).join().unwrap();
        assert_eq!(ack,ReadBlock{ticket,at:70,count:0});
        let p=w.prepare(4).unwrap(); assert_eq!(w.publish(p,&[[7.,8.];4]),4);
        let mut r=r; assert_eq!(r.read(&mut out).unwrap().at,70);
        assert_eq!(out,[7.,8.,7.,8.,7.,8.,7.,8.]);
    }
    #[test]
    fn benchmark_hashes_match_with_partial_final_block() {
        let b=benchmark(64,4099).unwrap();
        assert_eq!(b.reference_sha256,b.atomic_sha256);
        assert!(benchmark(3,1).is_err());
        assert!(benchmark(64,0).is_err());
    }
}
