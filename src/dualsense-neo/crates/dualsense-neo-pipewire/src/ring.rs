//! The lock-free SPSC ring between a PipeWire `process` callback and the
//! device thread.
//!
//! With `RT_PROCESS`, `process` runs on PipeWire's realtime data thread, where
//! blocking is not an option: a mutex shared with our `SCHED_FIFO` writer is a
//! priority-inversion window (the RT thread waiting on whoever holds the
//! lock), and any allocation can take a heap lock or a page fault of unbounded
//! duration. So both ends are `rtrb`, wait-free, and the byte-level helpers
//! convert S16LE straight to/from the mapped PipeWire buffer - no scratch
//! allocation on the callback path.
//!
//! On overflow the **newest** samples (the ones that do not fit) are dropped:
//! in a lock-free ring the producer cannot safely evict what the consumer may
//! be mid-read on. Latency stays bounded by the ring's capacity either way,
//! and overflow only happens when the device thread stalls - which the writer
//! logs from its own side via [`Consumer::dropped`].

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Create a ring holding up to `cap` interleaved i16 samples.
pub fn with_capacity(cap: usize) -> (Producer, Consumer) {
    let (p, c) = rtrb::RingBuffer::new(cap);
    let dropped = Arc::new(AtomicUsize::new(0));
    (
        Producer {
            inner: p,
            dropped: dropped.clone(),
        },
        Consumer { inner: c, dropped },
    )
}

/// The filling end. Owned by whichever side *receives* audio: the sink's
/// `process` callback, or the capture source's hidraw reader thread.
pub struct Producer {
    inner: rtrb::Producer<i16>,
    dropped: Arc<AtomicUsize>,
}

impl Producer {
    /// Append samples, keeping what fits; the overflow is dropped and counted.
    pub fn push(&mut self, samples: &[i16]) {
        let n = samples.len().min(self.inner.slots());
        if n < samples.len() {
            self.dropped.fetch_add(samples.len() - n, Ordering::Relaxed);
        }
        // Cannot fail: n ≤ the free slots just observed, and we are the only
        // producer, so free slots can meanwhile only have grown.
        if let Ok(mut chunk) = self.inner.write_chunk(n) {
            let (a, b) = chunk.as_mut_slices();
            a.copy_from_slice(&samples[..a.len()]);
            b.copy_from_slice(&samples[a.len()..a.len() + b.len()]);
            chunk.commit_all();
        }
    }

    /// Append S16LE bytes as samples, straight from a mapped PipeWire buffer.
    ///
    /// RT-safe: no allocation, no locks. A trailing odd byte (never expected
    /// from a negotiated S16 stream) is ignored.
    pub fn push_le_bytes(&mut self, bytes: &[u8]) {
        let want = bytes.len() / 2;
        let n = want.min(self.inner.slots());
        if n < want {
            self.dropped.fetch_add(want - n, Ordering::Relaxed);
        }
        if let Ok(mut chunk) = self.inner.write_chunk(n) {
            let (a, b) = chunk.as_mut_slices();
            let mut pairs = bytes.chunks_exact(2);
            for slot in a.iter_mut().chain(b.iter_mut()) {
                // n ≤ want guarantees a pair for every slot.
                let p = pairs.next().unwrap();
                *slot = i16::from_le_bytes([p[0], p[1]]);
            }
            chunk.commit_all();
        }
    }
}

/// The draining end. Owned by whichever side *emits* audio: the sink's writer
/// thread, or the capture source's `process` callback.
pub struct Consumer {
    inner: rtrb::Consumer<i16>,
    dropped: Arc<AtomicUsize>,
}

impl Consumer {
    /// Fill `out` completely, or return `false` and leave the buffer untouched.
    ///
    /// All-or-nothing so the writer never emits a half-populated frame: a short
    /// read becomes a clean silence frame instead of a torn one.
    pub fn pull(&mut self, out: &mut [i16]) -> bool {
        let Ok(chunk) = self.inner.read_chunk(out.len()) else {
            return false;
        };
        let (a, b) = chunk.as_slices();
        out[..a.len()].copy_from_slice(a);
        out[a.len()..].copy_from_slice(b);
        chunk.commit_all();
        true
    }

    /// Fill `out` (S16LE bytes) with as many samples as available and zero the
    /// rest, returning the number of real samples written. Used by the capture
    /// source's `process` callback, which must always hand PipeWire a full
    /// buffer (silence-padded on underrun) and runs under `RT_PROCESS`: the
    /// conversion goes straight into the mapped buffer, alloc-free.
    pub fn pull_upto_le_bytes(&mut self, out: &mut [u8]) -> usize {
        let want = out.len() / 2;
        let n = want.min(self.inner.slots());
        if let Ok(chunk) = self.inner.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            for (slot, &s) in out.chunks_exact_mut(2).zip(a.iter().chain(b.iter())) {
                slot.copy_from_slice(&s.to_le_bytes());
            }
            chunk.commit_all();
        }
        out[n * 2..].fill(0);
        n
    }

    /// Current occupancy in interleaved samples. Drives the writer's pacing.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.inner.slots()
    }

    /// Maximum occupancy in interleaved samples.
    pub fn capacity(&self) -> usize {
        self.inner.buffer().capacity()
    }

    /// Total samples discarded to overflow since creation.
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_is_all_or_nothing() {
        let (mut p, mut c) = with_capacity(100);
        p.push(&[1, 2, 3, 4]);
        let mut out = [0i16; 6];
        assert!(!c.pull(&mut out), "not enough yet");
        assert_eq!(c.len(), 4, "a short pull must not consume anything");
        p.push(&[5, 6]);
        assert!(c.pull(&mut out));
        assert_eq!(out, [1, 2, 3, 4, 5, 6]);
        assert_eq!(c.len(), 0);
    }

    #[test]
    fn overflow_drops_the_newest_and_counts_it() {
        let (mut p, mut c) = with_capacity(4);
        p.push(&[1, 2, 3, 4]);
        p.push(&[5, 6]); // no room: dropped, not silently absorbed
        assert_eq!(c.dropped(), 2);
        let mut out = [0i16; 4];
        assert!(c.pull(&mut out));
        assert_eq!(out, [1, 2, 3, 4], "what was already queued survives");
    }

    #[test]
    fn le_bytes_roundtrip_across_the_wraparound_seam() {
        let (mut p, mut c) = with_capacity(6);
        // Advance the indices so the next chunk straddles the ring's seam.
        p.push(&[0, 0, 0, 0]);
        let mut sink = [0i16; 4];
        assert!(c.pull(&mut sink));
        let samples: [i16; 4] = [-1, 257, i16::MIN, i16::MAX];
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        p.push_le_bytes(&bytes);
        let mut out = [0u8; 12]; // room for 6 samples: expect 4 real + 2 zeroed
        assert_eq!(c.pull_upto_le_bytes(&mut out), 4);
        for (i, s) in samples.iter().enumerate() {
            assert_eq!(out[i * 2..i * 2 + 2], s.to_le_bytes());
        }
        assert_eq!(&out[8..], &[0, 0, 0, 0], "the shortfall is silence");
    }

    #[test]
    fn push_le_bytes_counts_overflow_in_samples() {
        let (mut p, c) = with_capacity(2);
        p.push_le_bytes(&[1, 0, 2, 0, 3, 0, 4, 0]); // 4 samples into 2 slots
        assert_eq!(c.dropped(), 2);
        assert_eq!(c.len(), 2);
    }
}
