//! The renderer's video decoders: a bounded pool that threads share.
//!
//! A decoder belongs to one file and one HDR conversion, and it keeps its read position. A reader
//! takes a decoder for a time, uses it, and gives it back. The lock covers choosing and returning a
//! decoder only; opening and decoding happen outside it, so threads decode in parallel.

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use reframe_core::time::Ticks;
use reframe_media::{DecodeCounters, HdrToSdr, MediaError, VideoDecoder};

use crate::renderer::RenderCounters;

/// How much a renderer may hold at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Open decoders, idle and in use together.
    pub decoders: usize,
    /// Bytes of decoded pictures kept for reuse.
    pub picture_bytes: usize,
}

/// Phones are killed for memory use sooner than desktops, so they get less.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub const BUDGET: Budget = Budget {
    decoders: 4,
    picture_bytes: 96 * 1024 * 1024,
};

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub const BUDGET: Budget = Budget {
    decoders: 8,
    picture_bytes: 256 * 1024 * 1024,
};

type Key = (PathBuf, HdrToSdr);

struct Entry {
    key: Key,
    decoder: VideoDecoder,
    /// The render that last used this decoder. Older renders' decoders are closed first.
    frame: u64,
    /// Orders uses within one render: the later use is the more recent one.
    used: u64,
}

#[derive(Default)]
struct Inner {
    idle: Vec<Entry>,
    /// Decoders in use by a reader, and slots reserved for a decoder being opened.
    lent: usize,
    /// Stamps `Entry::used`.
    clock: u64,
    /// Open attempts since the totals were last reset.
    opened: u64,
    /// Work done by decoders that are closed, so the totals survive closing them.
    closed: DecodeCounters,
}

impl Inner {
    /// The idle decoder for `key` that needs the least work to reach `t`: one that can continue to
    /// `t` from where it stands, otherwise the one whose position is nearest. With `spare`, those
    /// that already served the render `spare` do not count.
    fn closest(&self, key: &Key, t: Ticks, spare: Option<u64>) -> Option<usize> {
        self.idle
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.key == *key && Some(entry.frame) != spare)
            .min_by_key(|(_, entry)| {
                let distance = entry
                    .decoder
                    .position()
                    .map_or(u64::MAX, |p| p.0.abs_diff(t.0));
                (!entry.decoder.continues_to(t), distance)
            })
            .map(|(index, _)| index)
    }

    /// Removes the idle decoder used least recently, in the oldest render, and keeps its counts.
    /// With `spare`, one that already served the render `spare` stays.
    fn evict(&mut self, spare: Option<u64>) -> Option<Entry> {
        let index = self
            .idle
            .iter()
            .enumerate()
            .filter(|(_, entry)| Some(entry.frame) != spare)
            .min_by_key(|(_, entry)| (entry.frame, entry.used))
            .map(|(index, _)| index)?;
        let entry = self.idle.swap_remove(index);
        self.retire(entry.decoder.counters());
        Some(entry)
    }

    fn retire(&mut self, counters: DecodeCounters) {
        self.closed.seeks += counters.seeks;
        self.closed.frames_converted += counters.frames_converted;
    }
}

/// One slot of the pool, held by a reader. Dropping it closes its decoder and frees the slot, so a
/// failed open, a failed read and a panic all leave the pool usable.
struct Lent<'a> {
    pool: &'a Pool,
    /// `None` until a new decoder is open.
    entry: Option<Entry>,
}

impl Lent<'_> {
    /// Returns the decoder to the pool for the next read.
    fn give_back(mut self, frame: u64) {
        let Some(mut entry) = self.entry.take() else {
            return;
        };
        entry.frame = frame;
        let mut inner = self.pool.lock();
        inner.clock += 1;
        entry.used = inner.clock;
        inner.idle.push(entry);
        // Dropping `self` takes the lock to free the slot.
        drop(inner);
    }
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        let done = self.entry.take().map(|entry| entry.decoder.counters());
        let mut inner = self.pool.lock();
        if let Some(counters) = done {
            inner.retire(counters);
        }
        inner.lent -= 1;
        drop(inner);
        self.pool.returned.notify_one();
    }
}

pub struct Pool {
    inner: Mutex<Inner>,
    /// Signalled when a decoder is returned or a slot is released.
    returned: Condvar,
    /// Open decoders allowed at once.
    limit: usize,
}

impl Pool {
    pub fn new(limit: usize) -> Pool {
        Pool {
            inner: Mutex::new(Inner::default()),
            returned: Condvar::new(),
            limit,
        }
    }

    /// Runs `decode` on a decoder for `key` that is at or near `t`, opening one with `open` when
    /// none fits. Waits while every slot is in use. `frame` is the render this read belongs to.
    ///
    /// A thread must not call this while it is inside `decode`: it would hold one slot and wait for
    /// another. Colour conversion runs on rayon, whose workers take other jobs while they wait, so
    /// renders and layer reads run on ordinary threads.
    ///
    /// A decoder whose read fails is closed, because its position is no longer known.
    pub fn read<T>(
        &self,
        key: &Key,
        t: Ticks,
        frame: u64,
        open: impl FnOnce() -> Result<VideoDecoder, MediaError>,
        decode: impl FnOnce(&mut VideoDecoder) -> Result<T, MediaError>,
    ) -> Result<T, MediaError> {
        let mut lent = self.claim(key, t, frame);
        let entry = match &mut lent.entry {
            Some(entry) => entry,
            empty => empty.insert(Entry {
                key: key.clone(),
                decoder: open()?,
                frame,
                used: 0,
            }),
        };
        let value = decode(&mut entry.decoder)?;
        lent.give_back(frame);
        Ok(value)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic in a reader leaves the counts consistent, so a poisoned lock is still usable.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A slot for reading `key` at `t`: with a decoder to use, or empty for one to open.
    ///
    /// A decoder that already served this render belongs to another layer of the same file. Moving
    /// it would make both layers seek on every frame, so it is taken only when the pool is full of
    /// decoders this render uses.
    fn claim(&self, key: &Key, t: Ticks, frame: u64) -> Lent<'_> {
        let mut inner = self.lock();
        loop {
            let full = inner.idle.len() + inner.lent >= self.limit;
            let mut evicted = None;
            let mut found = inner.closest(key, t, Some(frame));
            if found.is_none() && full {
                evicted = inner.evict(Some(frame));
                if evicted.is_none() {
                    found = inner.closest(key, t, None);
                }
                if evicted.is_none() && found.is_none() {
                    evicted = inner.evict(None);
                }
                if evicted.is_none() && found.is_none() {
                    // Every slot is lent, and each comes back when its read ends.
                    inner = self
                        .returned
                        .wait(inner)
                        .unwrap_or_else(PoisonError::into_inner);
                    continue;
                }
            }
            let entry = found.map(|index| inner.idle.swap_remove(index));
            inner.lent += 1;
            inner.opened += u64::from(entry.is_none());
            drop(inner);
            // Closed before its replacement opens, and without the lock.
            drop(evicted);
            return Lent { pool: self, entry };
        }
    }

    /// Closes every idle decoder. Decoders in use stay open until they come back.
    pub fn close_idle(&self) {
        let idle = {
            let mut inner = self.lock();
            let idle = std::mem::take(&mut inner.idle);
            for entry in &idle {
                inner.retire(entry.decoder.counters());
            }
            idle
        };
        drop(idle);
    }

    /// Closes idle decoders and starts the totals again from zero.
    pub fn clear(&self) {
        self.close_idle();
        let mut inner = self.lock();
        inner.opened = 0;
        inner.closed = DecodeCounters::default();
    }

    /// Decoders open now: idle ones and ones in use.
    pub fn open_count(&self) -> usize {
        let inner = self.lock();
        inner.idle.len() + inner.lent
    }

    /// Totals since the last [`Pool::clear`]. Decoders in use are not counted until they come back,
    /// so read the totals between renders.
    pub fn counters(&self) -> RenderCounters {
        let inner = self.lock();
        inner.idle.iter().fold(
            RenderCounters {
                decoders_opened: inner.opened,
                seeks: inner.closed.seeks,
                frames_converted: inner.closed.frames_converted,
            },
            |mut total, entry| {
                let counters = entry.decoder.counters();
                total.seeks += counters.seeks;
                total.frames_converted += counters.frames_converted;
                total
            },
        )
    }
}
