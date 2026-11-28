//! Wait-free single-producer / single-consumer ring of `f32` samples. Built from atomics only
//! (sample bits live in `AtomicU32`), so it needs no `unsafe`, never blocks and never allocates
//! after construction: it is what the render thread and the device callback share.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

#[derive(Debug)]
pub(crate) struct Ring {
    buf: Vec<AtomicU32>,
    head: AtomicU64,
    tail: AtomicU64,
}

impl Ring {
    /// A ring holding `capacity` samples (at least one).
    pub(crate) fn new(capacity: usize) -> Ring {
        Ring {
            buf: (0..capacity.max(1)).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicU64::new(0),
            tail: AtomicU64::new(0),
        }
    }

    pub(crate) fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Total samples ever written; the producer's position.
    pub(crate) fn head(&self) -> u64 {
        self.head.load(Ordering::Acquire)
    }

    /// Total samples ever consumed or discarded; the consumer's position.
    pub(crate) fn tail(&self) -> u64 {
        self.tail.load(Ordering::Acquire)
    }

    /// Samples currently buffered.
    pub(crate) fn len(&self) -> usize {
        let h = self.head.load(Ordering::Acquire);
        let t = self.tail.load(Ordering::Acquire);
        h.saturating_sub(t) as usize
    }

    pub(crate) fn free(&self) -> usize {
        self.capacity() - self.len().min(self.capacity())
    }

    /// Producer side: write as much of `src` as fits and return how many samples were taken.
    pub(crate) fn push(&self, src: &[f32]) -> usize {
        let cap = self.buf.len() as u64;
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        let free = cap - h.saturating_sub(t).min(cap);
        let n = (src.len() as u64).min(free) as usize;
        for (i, &s) in src[..n].iter().enumerate() {
            self.buf[((h + i as u64) % cap) as usize].store(s.to_bits(), Ordering::Relaxed);
        }
        self.head.store(h + n as u64, Ordering::Release);
        n
    }

    /// Consumer side: read up to `dst.len()` samples and return how many were read.
    pub(crate) fn pop(&self, dst: &mut [f32]) -> usize {
        let cap = self.buf.len() as u64;
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let n = (dst.len() as u64).min(h.saturating_sub(t)) as usize;
        for (i, d) in dst[..n].iter_mut().enumerate() {
            *d = f32::from_bits(self.buf[((t + i as u64) % cap) as usize].load(Ordering::Relaxed));
        }
        self.tail.store(t + n as u64, Ordering::Release);
        n
    }

    /// Consumer side: drop everything written before absolute position `pos` (clamped to the
    /// head). Never moves the tail backwards.
    pub(crate) fn discard_to(&self, pos: u64) {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let to = pos.min(h);
        if to > t {
            self.tail.store(to, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn push_pop_round_trip_and_wrap() {
        let r = Ring::new(8);
        assert_eq!((r.capacity(), r.len(), r.free()), (8, 0, 8));
        assert_eq!(r.push(&[1.0, 2.0, 3.0, 4.0, 5.0]), 5);
        let mut out = [0.0; 3];
        assert_eq!(r.pop(&mut out), 3);
        assert_eq!(out, [1.0, 2.0, 3.0]);
        // Wraps around the end of the storage.
        assert_eq!(r.push(&[6.0, 7.0, 8.0, 9.0, 10.0, 11.0]), 6);
        assert_eq!((r.len(), r.free()), (8, 0));
        assert_eq!(r.push(&[99.0]), 0);
        let mut all = [0.0; 12];
        assert_eq!(r.pop(&mut all), 8);
        assert_eq!(&all[..8], &[4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0]);
        assert_eq!(r.pop(&mut all), 0);
        assert_eq!(r.head(), 11);
    }

    #[test]
    fn partial_push_when_nearly_full_and_zero_capacity_clamps() {
        let r = Ring::new(4);
        assert_eq!(r.push(&[1.0; 10]), 4);
        assert_eq!(Ring::new(0).capacity(), 1);
    }

    #[test]
    fn discard_moves_forward_only() {
        let r = Ring::new(8);
        r.push(&[1.0, 2.0, 3.0, 4.0]);
        r.discard_to(2);
        let mut o = [0.0; 4];
        assert_eq!(r.pop(&mut o), 2);
        assert_eq!(&o[..2], &[3.0, 4.0]);
        r.discard_to(0); // backwards: ignored
        r.push(&[5.0]);
        r.discard_to(1_000); // clamped to head
        assert_eq!(r.len(), 0);
    }

    #[test]
    fn nan_bits_survive() {
        let r = Ring::new(2);
        r.push(&[f32::NAN, f32::INFINITY]);
        let mut o = [0.0; 2];
        r.pop(&mut o);
        assert!(o[0].is_nan() && o[1].is_infinite());
    }

    #[test]
    fn spsc_across_threads_preserves_order() {
        let r = Arc::new(Ring::new(64));
        let p = Arc::clone(&r);
        const N: usize = 50_000;
        let t = std::thread::spawn(move || {
            let mut next = 0usize;
            while next < N {
                let chunk: Vec<f32> = (next..(next + 10).min(N)).map(|v| v as f32).collect();
                let w = p.push(&chunk);
                next += w;
                if w == 0 {
                    std::thread::yield_now();
                }
            }
        });
        let mut got = Vec::with_capacity(N);
        let mut buf = [0.0f32; 16];
        while got.len() < N {
            let n = r.pop(&mut buf);
            got.extend_from_slice(&buf[..n]);
            if n == 0 {
                std::thread::yield_now();
            }
        }
        t.join().unwrap();
        assert!(got.iter().enumerate().all(|(i, &v)| v == i as f32));
    }
}
