//! Independently implemented fixed-capacity SPSC stereo PCM channel.
//! Only one mutable producer and one mutable consumer exist. No unsafe code,
//! mutex, allocation or retry loop in the data-transfer operations.
//! Acquire/release publishes slots; storage uses atomic bit patterns, not raw pointers.
//! This is a data-plane candidate, not a live device clock or seek implementation.
#![forbid(unsafe_code)]
use std::sync::{Arc, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}};
use std::{fs::File, io::Read, path::Path, time::Instant};
use douno_core::Result;
use sha2::{Digest, Sha256};

pub const MAX_CAPACITY: usize = 32_768;
const CHUNK: usize = 4096;
const MAX_BYTES: u64 = 512 * 1024 * 1024;
#[repr(align(64))]
struct Cursor(AtomicUsize);
struct Shared {
    slots: Box<[AtomicU64]>,
    write: Cursor,
    read: Cursor,
    producer_closed: AtomicBool,
    consumer_closed: AtomicBool,
}
pub struct Producer { shared: Arc<Shared>, pos: usize }
pub struct Consumer { shared: Arc<Shared>, pos: usize }

pub fn channel(capacity: usize) -> Result<(Producer, Consumer)> {
    if !(2..=MAX_CAPACITY).contains(&capacity) || !capacity.is_power_of_two() {
        return Err("SPSC capacity must be a power of two from 2 to 32768".into());
    }
    let shared = Arc::new(Shared {
        slots: (0..capacity).map(|_| AtomicU64::new(0)).collect::<Vec<_>>().into_boxed_slice(),
        write: Cursor(AtomicUsize::new(0)),
        read: Cursor(AtomicUsize::new(0)),
        producer_closed: AtomicBool::new(false),
        consumer_closed: AtomicBool::new(false),
    });
    Ok((Producer { shared: shared.clone(), pos: 0 }, Consumer { shared, pos: 0 }))
}
fn pack(frame: [f32; 2]) -> u64 { frame[0].to_bits() as u64 | ((frame[1].to_bits() as u64) << 32) }
fn unpack(bits: u64) -> [f32; 2] { [f32::from_bits(bits as u32), f32::from_bits((bits >> 32) as u32)] }

impl Producer {
    /// Conservative snapshot. A concurrent consumer can only increase free space.
    pub fn queued(&self) -> usize {
        self.pos.wrapping_sub(self.shared.read.0.load(Ordering::Acquire)).min(self.shared.slots.len())
    }
    pub fn peer_closed(&self) -> bool { self.shared.consumer_closed.load(Ordering::Acquire) }
    /// Returns accepted prefix. Full queue applies backpressure without overwriting.
    /// Peer closure is advisory: an in-flight write may finish during closure.
    pub fn push(&mut self, frames: &[[f32; 2]]) -> usize {
        if self.peer_closed() { return 0; }
        let cap = self.shared.slots.len();
        let read = self.shared.read.0.load(Ordering::Acquire);
        let used = self.pos.wrapping_sub(read);
        if used > cap { return 0; } // fail closed on invalid distance
        let n = frames.len().min(cap - used);
        for (i, frame) in frames[..n].iter().enumerate() {
            self.shared.slots[self.pos.wrapping_add(i) & (cap - 1)].store(pack(*frame), Ordering::Relaxed);
        }
        if n != 0 {
            self.pos = self.pos.wrapping_add(n);
            self.shared.write.0.store(self.pos, Ordering::Release);
        }
        n
    }
}
impl Drop for Producer {
    fn drop(&mut self) { self.shared.producer_closed.store(true, Ordering::Release); }
}
impl Consumer {
    /// Discard the currently published prefix. Only the consumer advances read.
    /// Seek protocol calls this after producer quiescence has been acknowledged.
    pub(crate) fn discard_published(&mut self) -> usize {
        let cap = self.shared.slots.len();
        let write = self.shared.write.0.load(Ordering::Acquire);
        let n = write.wrapping_sub(self.pos);
        if n > cap { return 0; }
        self.pos = write;
        self.shared.read.0.store(write, Ordering::Release);
        n
    }
    pub fn peer_closed(&self) -> bool { self.shared.producer_closed.load(Ordering::Acquire) }
    /// Returns delivered prefix. Caller initializes any silence; odd tails untouched.
    pub fn pop_interleaved(&mut self, out: &mut [f32]) -> usize {
        let cap = self.shared.slots.len();
        let write = self.shared.write.0.load(Ordering::Acquire);
        let available = write.wrapping_sub(self.pos);
        if available > cap { return 0; }
        let n = (out.len() / 2).min(available);
        for (i, pair) in out[..n * 2].chunks_exact_mut(2).enumerate() {
            let bits = self.shared.slots[self.pos.wrapping_add(i) & (cap - 1)].load(Ordering::Relaxed);
            pair.copy_from_slice(&unpack(bits));
        }
        if n != 0 {
            self.pos = self.pos.wrapping_add(n);
            self.shared.read.0.store(self.pos, Ordering::Release);
        }
        n
    }
}
impl Drop for Consumer {
    fn drop(&mut self) { self.shared.consumer_closed.store(true, Ordering::Release); }
}

#[derive(Debug, serde::Serialize)]
pub struct Audit {
    pub provider: &'static str,
    pub frames: u64,
    pub capacity_frames: usize,
    pub slot_payload_bytes: usize,
    pub input_sha256: String,
    pub output_sha256: String,
    pub producer_full_events: u64,
    pub consumer_empty_events: u64,
    pub elapsed_ms: u128,
    pub hardware_tested: bool,
}

/// Read-only diagnostic of the actual premix format: little-endian stereo f32.
/// Accept regular files only, no partial frames or empty/oversized inputs.
pub fn audit_file(path: &Path, capacity: usize) -> Result<Audit> {
    if !std::fs::metadata(path)?.is_file() { return Err("PCM input must be a regular file".into()); }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() { return Err("PCM input must be a regular file".into()); }
    audit_reader(file, metadata.len(), capacity)
}
fn audit_reader<R: Read + Send>(mut reader: R, bytes: u64, capacity: usize) -> Result<Audit> {
    if bytes == 0 || bytes > MAX_BYTES || bytes % 8 != 0 {
        return Err("PCM length must be nonzero, frame-aligned and at most 512 MiB".into());
    }
    let (mut tx, mut rx) = channel(capacity)?;
    let start = Instant::now();
    let frames = bytes / 8;
    let (input, output, full, empty, delivered) = std::thread::scope(|scope| -> Result<_> {
        let worker = scope.spawn(move || -> Result<(String, u64)> {
            let mut hash = Sha256::new();
            let mut raw = vec![0u8; CHUNK * 8];
            let mut decoded = vec![[0.0; 2]; CHUNK];
            let mut remaining = frames;
            let mut full = 0u64;
            while remaining > 0 {
                let count = remaining.min(CHUNK as u64) as usize;
                let data = &mut raw[..count * 8];
                reader.read_exact(data)?;
                hash.update(&*data);
                if !crate::audio_queue::decode_pcm(data, &mut decoded[..count]) {
                    return Err("invalid PCM decode".into());
                }
                let mut at = 0;
                while at < count {
                    if tx.peer_closed() { return Err("PCM consumer closed early".into()); }
                    let n = tx.push(&decoded[at..count]);
                    if n == 0 { full += 1; std::thread::yield_now(); }
                    at += n;
                }
                remaining -= count as u64;
            }
            let mut extra = [0u8; 1];
            if reader.read(&mut extra)? != 0 { return Err("PCM grew during audit".into()); }
            Ok((format!("{:x}", hash.finalize()), full))
        });
        let mut hash = Sha256::new();
        let mut out = vec![0f32; CHUNK * 2];
        let mut raw_out = vec![0u8; CHUNK * 8];
        let mut delivered = 0u64;
        let mut empty = 0u64;
        loop {
            let mut n = rx.pop_interleaved(&mut out);
            if n == 0 && rx.peer_closed() {
                // Acquire of closure orders the final publication; recheck before EOF.
                n = rx.pop_interleaved(&mut out);
                if n == 0 { break; }
            }
            if n == 0 { empty += 1; std::thread::yield_now(); continue; }
            for (sample, bytes) in out[..n * 2].iter().zip(raw_out[..n * 8].chunks_exact_mut(4)) {
                bytes.copy_from_slice(&sample.to_bits().to_le_bytes());
            }
            hash.update(&raw_out[..n * 8]);
            delivered += n as u64;
            if delivered > frames { break; }
        }
        drop(rx);
        let (input, full) = worker.join().map_err(|_| "PCM producer panicked")??;
        Ok((input, format!("{:x}", hash.finalize()), full, empty, delivered))
    })?;
    if delivered != frames || input != output { return Err("PCM transfer integrity mismatch".into()); }
    Ok(Audit { provider: "native_atomic_spsc_diagnostic", frames, capacity_frames: capacity,
        slot_payload_bytes: capacity * std::mem::size_of::<AtomicU64>(),
        input_sha256: input, output_sha256: output, producer_full_events: full,
        consumer_empty_events: empty, elapsed_ms: start.elapsed().as_millis(), hardware_tested: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor as Input;

    #[test]
    fn limits_and_backpressure_no_overwrite() {
        for n in [0,1,3,MAX_CAPACITY+1,usize::MAX] { assert!(channel(n).is_err()); }
        let (mut p, mut c) = channel(2).unwrap();
        assert_eq!(p.push(&[[1.,2.],[3.,4.],[5.,6.]]),2);
        assert_eq!(p.push(&[[7.,8.]]),0);
        let mut out = [99.;3];
        assert_eq!(c.pop_interleaved(&mut out),1);
        assert_eq!(out,[1.,2.,99.]);
        assert_eq!(p.push(&[[5.,6.]]),1);
        let mut out = [99.;6];
        assert_eq!(c.pop_interleaved(&mut out),2);
        assert_eq!(out,[3.,4.,5.,6.,99.,99.]);
    }

    #[test]
    fn counter_wrap_and_bit_preservation() {
        let (mut p, mut c) = channel(4).unwrap();
        p.pos = usize::MAX - 1;
        c.pos = p.pos;
        p.shared.read.0.store(p.pos,Ordering::Relaxed);
        p.shared.write.0.store(p.pos,Ordering::Relaxed);
        let bits = [0x80000000u32, 0x7fc01234, 1, 0x7f800000, 5, 6, 7, 8];
        let frames: Vec<_> = bits.chunks_exact(2).map(|b|[f32::from_bits(b[0]),f32::from_bits(b[1])]).collect();
        assert_eq!(p.push(&frames),4);
        let mut out = [0.;8];
        assert_eq!(c.pop_interleaved(&mut out),4);
        assert_eq!(out.map(f32::to_bits),bits);
        assert_eq!(p.pos,2);
    }

    #[test]
    fn closure_allows_final_drain_and_rejects_new_write() {
        let (mut p,mut c)=channel(2).unwrap();
        assert_eq!(p.push(&[[1.,2.]]),1);
        drop(p);
        assert!(c.peer_closed());
        assert_eq!(c.pop_interleaved(&mut [0.;2]),1);
        assert_eq!(c.pop_interleaved(&mut [0.;2]),0);
        let (mut p,c)=channel(2).unwrap();
        drop(c);
        assert!(p.peer_closed());
        assert_eq!(p.push(&[[1.,2.]]),0);
    }

    #[test]
    fn concurrent_real_pcm_pipeline_exact_hash() {
        let bytes: Vec<u8> = (0..200_003u32).flat_map(|i| [i, !i].into_iter().flat_map(u32::to_le_bytes)).collect();
        let expected = format!("{:x}",Sha256::digest(&bytes));
        for cap in [64,1024,MAX_CAPACITY] {
            let r=audit_reader(Input::new(&bytes),bytes.len() as u64,cap).unwrap();
            assert_eq!(r.frames,200_003);
            assert_eq!(r.input_sha256,expected);
            assert_eq!(r.output_sha256,expected);
            assert!(!r.hardware_tested);
        }
    }

    #[test]
    fn malformed_and_truncated_sources_fail_without_deadlock() {
        assert!(audit_reader(Input::new(vec![]),0,2).is_err());
        assert!(audit_reader(Input::new(vec![0;7]),7,2).is_err());
        assert!(audit_reader(Input::new(vec![0;8]),16,2).is_err());
        assert!(audit_reader(Input::new(vec![0;16]),8,2).is_err());
        assert!(audit_reader(Input::new(vec![]),MAX_BYTES+8,2).is_err());
    }
}
