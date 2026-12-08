//! Fixed-capacity stereo PCM transport shared by CLI and Studio.
//! Single feeder and single consumer, serialized by the caller's state lock.
//! No growth or heap allocation after construction. Not a lock-free queue.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillPlan {
    epoch: u64,
    pub at: u64,
    pub count: usize,
}

pub struct AudioQueue {
    slots: Box<[[f32; 2]]>,
    head: usize,
    len: usize,
}

impl AudioQueue {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0);
        Self { slots: vec![[0.0; 2]; capacity].into_boxed_slice(), head: 0, len: 0 }
    }

    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    pub fn clear(&mut self) { self.head = 0; self.len = 0; }

    /// Reserve a logical tail range, not physical slots. I/O happens outside the lock.
    pub fn plan(&self, epoch: u64, cursor: u64, total: u64, max: usize) -> Option<FillPlan> {
        let at = cursor.checked_add(self.len as u64)?;
        let remaining = usize::try_from(total.checked_sub(at)?).unwrap_or(usize::MAX);
        let count = (self.slots.len() - self.len).min(remaining).min(max);
        (count != 0).then_some(FillPlan { epoch, at, count })
    }

    /// Atomically reject stale or malformed blocks before changing the queue.
    /// Consumption during I/O is valid: cursor increases as len decreases.
    pub fn commit(&mut self, plan: FillPlan, epoch: u64, cursor: u64, bytes: &[u8]) -> bool {
        if plan.epoch != epoch
            || cursor.checked_add(self.len as u64) != Some(plan.at)
            || plan.count == 0
            || plan.count > self.slots.len() - self.len
            || plan.count.checked_mul(8) != Some(bytes.len())
        { return false; }
        let cap = self.slots.len();
        let mut tail = (self.head + self.len) % cap;
        for b in bytes.chunks_exact(8) {
            self.slots[tail] = [
                f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            ];
            tail = (tail + 1) % cap;
        }
        self.len += plan.count;
        true
    }

    pub fn pop(&mut self) -> Option<[f32; 2]> {
        if self.len == 0 { return None; }
        let frame = self.slots[self.head];
        self.head = (self.head + 1) % self.slots.len();
        self.len -= 1;
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pcm(frames: &[[f32; 2]]) -> Vec<u8> {
        frames.iter().flat_map(|f| f.iter().flat_map(|s| s.to_le_bytes())).collect()
    }

    #[test]
    fn wraps_without_growth_and_preserves_fifo() {
        let mut q = AudioQueue::new(3);
        let a = q.plan(0, 0, 5, 10).unwrap();
        assert_eq!(a.count, 3);
        assert!(q.commit(a, 0, 0, &pcm(&[[1., 2.], [3., 4.], [5., 6.]])));
        assert!(q.plan(0, 0, 5, 10).is_none());
        assert_eq!(q.pop(), Some([1., 2.]));
        assert_eq!(q.pop(), Some([3., 4.]));
        let b = q.plan(0, 2, 5, 10).unwrap();
        assert_eq!((b.at, b.count), (3, 2));
        assert!(q.commit(b, 0, 2, &pcm(&[[7., 8.], [9., 10.]])));
        assert_eq!(q.pop(), Some([5., 6.]));
        assert_eq!(q.pop(), Some([7., 8.]));
        assert_eq!(q.pop(), Some([9., 10.]));
        assert!(q.is_empty());
        assert!(q.plan(0, 5, 5, 10).is_none());
    }

    #[test]
    fn consumption_during_io_keeps_tail_valid() {
        let mut q = AudioQueue::new(4);
        let a = q.plan(2, 10, 20, 2).unwrap();
        assert!(q.commit(a, 2, 10, &pcm(&[[1., 1.], [2., 2.]])));
        let b = q.plan(2, 10, 20, 2).unwrap();
        assert_eq!(q.pop(), Some([1., 1.]));
        assert!(q.commit(b, 2, 11, &pcm(&[[3., 3.], [4., 4.]])));
        assert_eq!(q.pop(), Some([2., 2.]));
        assert_eq!(q.pop(), Some([3., 3.]));
        assert_eq!(q.pop(), Some([4., 4.]));
    }

    #[test]
    fn stale_seek_duplicate_and_bad_payload_never_mutate_queue() {
        let mut q = AudioQueue::new(2);
        let old = q.plan(4, 10, 12, 2).unwrap();
        q.clear();
        let data = pcm(&[[1., 2.], [3., 4.]]);
        assert!(!q.commit(old, 5, 10, &data));
        assert!(q.is_empty());
        let new = q.plan(5, 10, 12, 2).unwrap();
        assert!(!q.commit(new, 5, 11, &data));
        assert!(!q.commit(new, 5, 10, &data[..15]));
        assert!(q.is_empty());
        assert!(q.commit(new, 5, 10, &data));
        assert!(!q.commit(new, 5, 10, &data));
        assert_eq!(q.len(), 2);
    }

    #[test]
    fn overflow_and_end_are_not_fill_requests() {
        let mut q = AudioQueue::new(2);
        let p = q.plan(0, u64::MAX - 1, u64::MAX, 2).unwrap();
        assert_eq!(p.count, 1);
        assert!(q.commit(p, 0, u64::MAX - 1, &pcm(&[[0., 0.]])));
        assert!(q.plan(0, u64::MAX, u64::MAX, 2).is_none());
        assert!(q.plan(0, 10, 0, 2).is_none());
    }
}
