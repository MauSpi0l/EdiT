//! Device callback control and diagnostics independent of the PCM state lock.
//! No I/O, allocation, blocking or unsafe code in these methods.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Default)]
pub struct TransportControl {
    fault: AtomicBool,
    requested: AtomicU64,
    delivered: AtomicU64,
    missing: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockStats {
    pub requested_frames: u64,
    pub delivered_frames: u64,
    pub missing_frames: u64,
}

impl TransportControl {
    /// Fault is sticky for the life of the session, including across seeks.
    pub fn signal_device_fault(&self) { self.fault.store(true, Ordering::Release); }
    pub fn device_fault(&self) -> bool { self.fault.load(Ordering::Acquire) }

    /// Only count active, post-preroll PCM demand, not pause or EOF padding.
    /// A lock miss is counted separately by the caller because demand is unknown.
    pub fn record_block(&self, requested: usize, delivered: usize) {
        let actual = delivered.min(requested);
        self.requested.fetch_add(requested as u64, Ordering::Relaxed);
        self.delivered.fetch_add(actual as u64, Ordering::Relaxed);
        self.missing.fetch_add((requested - actual) as u64, Ordering::Relaxed);
    }

    /// Individual counters are atomic, but a live snapshot may straddle a callback.
    /// Exact accounting identity holds after producer/consumer activity has stopped.
    pub fn stats(&self) -> BlockStats {
        BlockStats {
            requested_frames: self.requested.load(Ordering::Relaxed),
            delivered_frames: self.delivered.load(Ordering::Relaxed),
            missing_frames: self.missing.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn fault_is_sticky_across_threads() {
        let c = Arc::new(TransportControl::default());
        assert!(!c.device_fault());
        let worker = c.clone();
        std::thread::spawn(move || worker.signal_device_fault()).join().unwrap();
        assert!(c.device_fault());
        c.record_block(128, 128);
        assert!(c.device_fault());
    }

    #[test]
    fn active_block_accounting_clamps_and_counts_deficits() {
        let c = TransportControl::default();
        c.record_block(256, 200);
        c.record_block(128, 128);
        c.record_block(0, 0);
        c.record_block(5, 10);
        assert_eq!(c.stats(), BlockStats { requested_frames: 389, delivered_frames: 333, missing_frames: 56 });
    }

    #[test]
    fn concurrent_accounting_exact_after_join() {
        let c = Arc::new(TransportControl::default());
        let threads: Vec<_> = (0..4).map(|_| {
            let c = c.clone();
            std::thread::spawn(move || for _ in 0..1000 { c.record_block(64, 60); })
        }).collect();
        for t in threads { t.join().unwrap(); }
        assert_eq!(c.stats(), BlockStats { requested_frames: 256000, delivered_frames: 240000, missing_frames: 16000 });
    }
}
