use super::backend::OutputBackend;
use super::ring::Ring;
use crate::error::{AudioError, Result, invalid};
use crate::mixer::Mixer;
use reframe_core::Ticks;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Bits of `Shared::clock` that count frames; the epoch lives above them.
const COUNT_BITS: u32 = 40;
const COUNT_MASK: u64 = (1 << COUNT_BITS) - 1;
const EPOCH_MASK: u64 = (1 << (64 - COUNT_BITS)) - 1;
/// Largest ring, in frames (about 6 minutes at 48 kHz).
const MAX_RING_FRAMES: usize = 1 << 24;

/// Buffer sizing for a [`Player`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerConfig {
    /// Frames the ring between renderer and device can hold: the playback buffer.
    pub ring_frames: usize,
    /// Frames rendered per mixer call.
    pub block_frames: usize,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        PlayerConfig {
            ring_frames: 16_384,
            block_frames: 1024,
        }
    }
}

/// Counters describing how playback is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlaybackStats {
    /// Frames the device consumed since the last seek.
    pub frames_played: u64,
    /// Device callbacks that wanted more audio than the renderer had ready.
    pub underruns: u64,
    /// Silent frames inserted by underruns.
    pub underrun_frames: u64,
    /// Frames rendered into the ring since creation.
    pub frames_rendered: u64,
    /// Frames sitting in the ring right now.
    pub buffered_frames: u64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Producer {
    mixer: Mixer,
    scratch: Vec<f32>,
    /// Next timeline frame to render.
    next: i64,
    /// Timeline frame the current epoch started from.
    origin: i64,
    loop_range: Option<(i64, i64)>,
}

struct Shared {
    channels: usize,
    sample_rate: u32,
    latency_frames: u64,
    ring: Ring,
    playing: AtomicBool,
    done: AtomicBool,
    epoch: AtomicU64,
    flush_to: AtomicU64,
    /// `epoch << 40 | frames consumed in that epoch`; written by the device callback.
    clock: AtomicU64,
    underruns: AtomicU64,
    underrun_frames: AtomicU64,
    rendered: AtomicU64,
    producer: Mutex<Producer>,
}

impl Shared {
    fn end_frame(p: &Producer) -> i64 {
        p.mixer.end_frame()
    }

    fn epoch_pending(&self) -> bool {
        (self.clock.load(Ordering::Acquire) >> COUNT_BITS)
            != self.epoch.load(Ordering::Acquire) & EPOCH_MASK
    }

    /// Samples in the ring that belong to the current epoch (stale pre-seek audio the device has
    /// not yet discarded does not count).
    fn live_samples(&self) -> usize {
        let mut tail = self.ring.tail();
        if self.epoch_pending() {
            tail = tail.max(self.flush_to.load(Ordering::Acquire));
        }
        self.ring.head().saturating_sub(tail) as usize
    }

    /// Render ahead until the ring is full or the content ends. Returns frames rendered.
    fn pump(&self) -> Result<usize> {
        let mut p = lock(&self.producer);
        if self.done.load(Ordering::Acquire) {
            return Ok(0);
        }
        let ch = self.channels;
        let mut free = self.ring.free() / ch;
        let mut total = 0;
        let end = Shared::end_frame(&p);
        while free > 0 {
            let limit = match p.loop_range {
                Some((a, b)) => {
                    if p.next >= b {
                        p.next = a;
                    }
                    b
                }
                None => end,
            };
            if p.next >= limit {
                self.done.store(true, Ordering::Release);
                break;
            }
            let n = free
                .min(p.scratch.len() / ch)
                .min((limit - p.next) as usize);
            let at = p.next;
            let Producer { mixer, scratch, .. } = &mut *p;
            mixer.render_block(at, &mut scratch[..n * ch])?;
            let written = self.ring.push(&p.scratch[..n * ch]);
            debug_assert_eq!(written, n * ch);
            p.next += n as i64;
            free -= n;
            total += n;
        }
        if p.loop_range.is_none() && p.next >= end {
            self.done.store(true, Ordering::Release);
        }
        self.rendered.fetch_add(total as u64, Ordering::Relaxed);
        Ok(total)
    }
}

/// The device-side half. Owned by the device callback; allocation-free and lock-free.
struct Consumer {
    shared: Arc<Shared>,
    epoch: u64,
}

impl Consumer {
    fn pull(&mut self, out: &mut [f32]) {
        let sh = &*self.shared;
        let e = sh.epoch.load(Ordering::Acquire) & EPOCH_MASK;
        if e != self.epoch {
            sh.ring.discard_to(sh.flush_to.load(Ordering::Acquire));
            self.epoch = e;
            sh.clock.store(e << COUNT_BITS, Ordering::Release);
        }
        if !sh.playing.load(Ordering::Acquire) {
            out.fill(0.0);
            return;
        }
        let ch = sh.channels;
        let wanted = out.len() / ch * ch;
        let got = sh.ring.pop(&mut out[..wanted]);
        out[got..].fill(0.0);
        let frames = (got / ch) as u64;
        if frames > 0 {
            sh.clock.fetch_add(frames, Ordering::AcqRel);
        }
        if got < wanted && !sh.done.load(Ordering::Acquire) {
            sh.underruns.fetch_add(1, Ordering::Relaxed);
            sh.underrun_frames
                .fetch_add(((wanted - got) / ch) as u64, Ordering::Relaxed);
        }
    }
}

struct PumpThread {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// Plays a [`Mixer`] through an [`OutputBackend`], with the device as the master clock.
///
/// Call [`Player::pump`] regularly (or [`Player::spawn_pump_thread`]) to keep the ring full; the
/// device callback only copies out of the ring and counts frames. Position is derived from the
/// frames the device consumed, so it stays exact through underruns, pauses and loops.
pub struct Player {
    shared: Arc<Shared>,
    backend: Box<dyn OutputBackend>,
    pump_thread: Option<PumpThread>,
}

impl Player {
    pub fn new(
        mixer: Mixer,
        mut backend: Box<dyn OutputBackend>,
        config: PlayerConfig,
    ) -> Result<Player> {
        let mc = mixer.config();
        let dc = backend.config();
        if (mc.sample_rate, mc.channels) != (dc.sample_rate, dc.channels) {
            return Err(AudioError::FormatMismatch {
                expected: dc.sample_rate,
                expected_channels: dc.channels,
                got: mc.sample_rate,
                got_channels: mc.channels,
            });
        }
        if config.ring_frames == 0 || config.ring_frames > MAX_RING_FRAMES {
            return Err(invalid("ring_frames", "must be within 1 to 16777216"));
        }
        if config.block_frames == 0 || config.block_frames > config.ring_frames {
            return Err(invalid("block_frames", "must be within 1 to ring_frames"));
        }
        let ch = usize::from(mc.channels);
        let shared = Arc::new(Shared {
            channels: ch,
            sample_rate: mc.sample_rate,
            latency_frames: u64::from(dc.latency_frames),
            ring: Ring::new(config.ring_frames * ch),
            playing: AtomicBool::new(false),
            done: AtomicBool::new(mixer.end_frame() <= 0),
            epoch: AtomicU64::new(0),
            flush_to: AtomicU64::new(0),
            clock: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            underrun_frames: AtomicU64::new(0),
            rendered: AtomicU64::new(0),
            producer: Mutex::new(Producer {
                mixer,
                scratch: vec![0.0; config.block_frames * ch],
                next: 0,
                origin: 0,
                loop_range: None,
            }),
        });
        let mut consumer = Consumer {
            shared: Arc::clone(&shared),
            epoch: 0,
        };
        backend.start(Box::new(move |out| consumer.pull(out)))?;
        Ok(Player {
            shared,
            backend,
            pump_thread: None,
        })
    }

    /// Start (or resume) playback. At the end of the content, restarts from the beginning.
    pub fn play(&self) -> Result<()> {
        if self.finished() {
            self.seek(Ticks::ZERO)?;
        }
        self.shared.playing.store(true, Ordering::Release);
        Ok(())
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Release);
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Acquire)
    }

    /// Jump to `position` (negative clamps to 0, past the end clamps to the end). Buffered audio
    /// is discarded by the device callback on its next call.
    pub fn seek(&self, position: Ticks) -> Result<()> {
        let frame = position.to_samples_floor(self.shared.sample_rate)?.max(0);
        let mut p = lock(&self.shared.producer);
        self.reposition(&mut p, frame);
        Ok(())
    }

    fn reposition(&self, p: &mut Producer, frame: i64) {
        let end = Shared::end_frame(p);
        let frame = match p.loop_range {
            Some((a, b)) if frame >= b => a,
            Some(_) => frame,
            None => frame.min(end),
        };
        p.next = frame;
        p.origin = frame;
        self.shared
            .done
            .store(p.loop_range.is_none() && frame >= end, Ordering::Release);
        self.shared
            .flush_to
            .store(self.shared.ring.head(), Ordering::Release);
        self.shared.epoch.fetch_add(1, Ordering::AcqRel);
    }

    /// Loop `range` (end-exclusive); `None` plays through to the end. Takes effect immediately
    /// from the current position (like a seek, so a little buffered audio is re-rendered).
    pub fn set_loop(&self, range: Option<Range<Ticks>>) -> Result<()> {
        let rate = self.shared.sample_rate;
        let bounds = match range {
            None => None,
            Some(r) => {
                let (a, b) = (
                    r.start.to_samples_floor(rate)?,
                    r.end.to_samples_floor(rate)?,
                );
                if a < 0 || b <= a {
                    return Err(AudioError::BadRange);
                }
                Some((a, b))
            }
        };
        let here = self.position_frames();
        let mut p = lock(&self.shared.producer);
        p.loop_range = bounds;
        self.reposition(&mut p, here);
        Ok(())
    }

    pub fn loop_range(&self) -> Option<Range<Ticks>> {
        let (a, b) = lock(&self.shared.producer).loop_range?;
        let rate = self.shared.sample_rate;
        Some(Ticks::from_samples(rate, a).ok()?..Ticks::from_samples(rate, b).ok()?)
    }

    /// Render ahead to fill the ring; returns the frames rendered. Cheap when the ring is full.
    pub fn pump(&self) -> Result<usize> {
        self.shared.pump()
    }

    /// Keep the ring topped up from a background thread every `interval` until the player is
    /// dropped. Render errors stop the thread (the ring then underruns, which is reported).
    pub fn spawn_pump_thread(&mut self, interval: Duration) -> Result<()> {
        if self.pump_thread.is_some() {
            return Err(invalid("pump_thread", "already running"));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, shared) = (Arc::clone(&stop), Arc::clone(&self.shared));
        let handle = std::thread::Builder::new()
            .name("reframe-audio-render".into())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    if shared.pump().is_err() {
                        break;
                    }
                    std::thread::sleep(interval);
                }
            })
            .map_err(|e| AudioError::Device(format!("render thread: {e}")))?;
        self.pump_thread = Some(PumpThread { stop, handle });
        Ok(())
    }

    /// Timeline frame currently audible: where the device is, minus its output latency.
    pub fn position_frames(&self) -> i64 {
        let sh = &*self.shared;
        let p = lock(&sh.producer);
        let clock = sh.clock.load(Ordering::Acquire);
        let seen = (clock >> COUNT_BITS) == sh.epoch.load(Ordering::Acquire) & EPOCH_MASK;
        let consumed = if seen { clock & COUNT_MASK } else { 0 };
        let n = consumed.saturating_sub(sh.latency_frames) as i64;
        let end = Shared::end_frame(&p);
        match p.loop_range {
            None => p.origin.saturating_add(n).min(end.max(p.origin)),
            Some((a, b)) => {
                let at = p.origin.saturating_add(n);
                if at < b { at } else { a + (at - b) % (b - a) }
            }
        }
    }

    /// The audio clock as a timeline position.
    pub fn position(&self) -> Ticks {
        Ticks::from_samples(self.shared.sample_rate, self.position_frames())
            .unwrap_or(Ticks(i64::MAX))
    }

    /// True once a non-looping player has played its last frame.
    pub fn finished(&self) -> bool {
        self.shared.done.load(Ordering::Acquire) && self.shared.live_samples() == 0
    }

    /// `reference - audio clock`, in ticks: how far the audio clock lags a reference clock.
    pub fn drift_against(&self, reference: Ticks) -> Ticks {
        Ticks(reference.0.saturating_sub(self.position().0))
    }

    pub fn stats(&self) -> PlaybackStats {
        let sh = &*self.shared;
        let clock = sh.clock.load(Ordering::Acquire);
        let seen = (clock >> COUNT_BITS) == sh.epoch.load(Ordering::Acquire) & EPOCH_MASK;
        PlaybackStats {
            frames_played: if seen { clock & COUNT_MASK } else { 0 },
            underruns: sh.underruns.load(Ordering::Relaxed),
            underrun_frames: sh.underrun_frames.load(Ordering::Relaxed),
            frames_rendered: sh.rendered.load(Ordering::Relaxed),
            buffered_frames: (sh.live_samples() / sh.channels) as u64,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.shared.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.shared.channels as u16
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(t) = self.pump_thread.take() {
            t.stop.store(true, Ordering::Release);
            let _ = t.handle.join();
        }
        self.backend.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::{AudioSource, MixConfig};
    use crate::playback::NullBackend;
    use reframe_core::TICKS_PER_SECOND;
    use reframe_frame::Audio;

    const R: u32 = 48_000;

    /// A mono ramp where sample `i` equals `i / 1e6`, so every output sample names its frame.
    fn ramp(frames: usize) -> Audio {
        Audio::from_interleaved(R, 1, (0..frames).map(|i| i as f32 / 1e6).collect()).unwrap()
    }

    fn make(frames: usize, ring: usize, block: usize) -> (Player, NullBackend) {
        make_with(ramp(frames), ring, block, 0)
    }

    fn make_with(a: Audio, ring: usize, block: usize, latency: u32) -> (Player, NullBackend) {
        let dev = NullBackend::with_latency(R, a.channels(), latency).unwrap();
        let mixer = Mixer::new(
            MixConfig::new(R, a.channels()),
            vec![AudioSource::from_audio(a)],
        )
        .unwrap();
        let p = Player::new(
            mixer,
            Box::new(dev.clone()),
            PlayerConfig {
                ring_frames: ring,
                block_frames: block,
            },
        )
        .unwrap();
        (p, dev)
    }

    fn frame_of(sample: f32) -> i64 {
        (sample * 1e6).round() as i64
    }

    fn t(frames: i64) -> Ticks {
        Ticks::from_samples(R, frames).unwrap()
    }

    #[test]
    fn plays_content_in_order_then_finishes() {
        let (p, dev) = make(1000, 256, 64);
        p.play().unwrap();
        let mut got = Vec::new();
        while !p.finished() {
            p.pump().unwrap();
            got.extend(dev.run(100));
        }
        let want: Vec<f32> = (0..1000).map(|i| i as f32 / 1e6).collect();
        assert_eq!(&got[..1000], &want[..]);
        assert!(got[1000..].iter().all(|&v| v == 0.0));
        assert_eq!(p.position_frames(), 1000);
        assert_eq!(p.stats().underruns, 0);
        assert!(!p.is_playing() || p.finished());
    }

    #[test]
    fn clock_counts_only_frames_actually_played() {
        let (p, dev) = make(10_000, 4096, 512);
        assert_eq!(p.position(), Ticks::ZERO);
        p.pump().unwrap();
        // Paused: the device gets silence and the clock does not move.
        assert!(dev.run(300).iter().all(|&v| v == 0.0));
        assert_eq!(p.position_frames(), 0);
        p.play().unwrap();
        dev.run(300);
        assert_eq!(p.position_frames(), 300);
        assert_eq!(p.position(), t(300));
        p.pause();
        dev.run(300);
        assert_eq!(p.position_frames(), 300);
        p.play().unwrap();
        let out = dev.run(10);
        assert_eq!(frame_of(out[0]), 300);
    }

    #[test]
    fn underrun_inserts_silence_and_does_not_advance_the_clock() {
        let (p, dev) = make(10_000, 4096, 100);
        p.play().unwrap();
        p.pump().unwrap();
        // Drain more than is buffered: the ring holds 4096 frames.
        let out = dev.run(5000);
        assert!(
            out[..4096]
                .iter()
                .enumerate()
                .all(|(i, &v)| frame_of(v) == i as i64)
        );
        assert!(out[4096..].iter().all(|&v| v == 0.0));
        let s = p.stats();
        assert_eq!(
            (s.underruns, s.underrun_frames, s.frames_played),
            (1, 904, 4096)
        );
        assert_eq!(p.position_frames(), 4096);
        // Catching up resumes exactly where the audio left off.
        p.pump().unwrap();
        assert_eq!(frame_of(dev.run(1)[0]), 4096);
    }

    #[test]
    fn seek_discards_buffered_audio() {
        let (p, dev) = make(20_000, 4096, 256);
        p.play().unwrap();
        p.pump().unwrap();
        dev.run(100);
        p.seek(t(10_000)).unwrap();
        // Right after the seek (before the device noticed) the clock already reads the target.
        assert_eq!(p.position_frames(), 10_000);
        p.pump().unwrap();
        let out = dev.run(8);
        assert_eq!(frame_of(out[0]), 10_000);
        assert_eq!(p.position_frames(), 10_008);
        // Negative clamps to zero; beyond the end clamps to the end.
        p.seek(Ticks(-5)).unwrap();
        p.pump().unwrap();
        assert_eq!(frame_of(dev.run(1)[0]), 0);
        p.seek(t(1_000_000)).unwrap();
        assert_eq!(p.position_frames(), 20_000);
        assert!(p.finished());
        // Seeking while paused works and is silent.
        p.pause();
        p.seek(t(500)).unwrap();
        assert!(dev.run(4).iter().all(|&v| v == 0.0));
        p.pump().unwrap();
        p.play().unwrap();
        assert_eq!(frame_of(dev.run(1)[0]), 500);
    }

    #[test]
    fn seek_is_sample_exact_for_every_offset() {
        let (p, dev) = make(5000, 1024, 100);
        p.play().unwrap();
        for target in [0i64, 1, 99, 100, 101, 1023, 1024, 2500, 4999] {
            p.seek(t(target)).unwrap();
            p.pump().unwrap();
            assert_eq!(frame_of(dev.run(1)[0]), target, "{target}");
        }
    }

    #[test]
    fn looping_wraps_the_clock_and_the_audio() {
        let (p, dev) = make(1000, 256, 64);
        p.set_loop(Some(t(100)..t(300))).unwrap();
        assert_eq!(p.loop_range(), Some(t(100)..t(300)));
        p.seek(t(250)).unwrap();
        p.play().unwrap();
        let mut got = Vec::new();
        for _ in 0..5 {
            p.pump().unwrap();
            got.extend(dev.run(100));
        }
        let frames: Vec<i64> = got.iter().map(|&v| frame_of(v)).collect();
        let want: Vec<i64> = (0..500)
            .map(|i| {
                if 250 + i < 300 {
                    250 + i
                } else {
                    100 + (250 + i - 300) % 200
                }
            })
            .collect();
        assert_eq!(frames, want);
        assert_eq!(p.position_frames(), 100 + (250 + 500 - 300) % 200);
        assert!(!p.finished());
        // Clearing the loop plays on to the real end.
        p.set_loop(None).unwrap();
        assert_eq!(p.loop_range(), None);
        for _ in 0..30 {
            p.pump().unwrap();
            dev.run(100);
        }
        assert!(p.finished());
    }

    #[test]
    fn seek_past_loop_end_goes_to_loop_start_and_bad_loops_fail() {
        let (p, dev) = make(1000, 256, 64);
        p.set_loop(Some(t(100)..t(200))).unwrap();
        p.seek(t(500)).unwrap();
        p.pump().unwrap();
        p.play().unwrap();
        assert_eq!(frame_of(dev.run(1)[0]), 100);
        assert_eq!(p.set_loop(Some(t(5)..t(5))), Err(AudioError::BadRange));
        assert_eq!(p.set_loop(Some(t(9)..t(5))), Err(AudioError::BadRange));
        assert_eq!(p.set_loop(Some(Ticks(-4)..t(5))), Err(AudioError::BadRange));
        // A failed set_loop leaves the old loop in place.
        assert_eq!(p.loop_range(), Some(t(100)..t(200)));
        assert!(p.set_loop(Some(Ticks(1)..t(5))).is_ok()); // inexact tick floors to frame 0
    }

    #[test]
    fn play_at_end_restarts() {
        let (p, dev) = make(200, 256, 64);
        p.play().unwrap();
        p.pump().unwrap();
        dev.run(300);
        assert!(p.finished());
        p.play().unwrap();
        assert!(!p.finished());
        p.pump().unwrap();
        assert_eq!(frame_of(dev.run(1)[0]), 0);
    }

    #[test]
    fn latency_is_subtracted_from_the_reported_position() {
        let (p, dev) = make_with(ramp(5000), 2048, 128, 100);
        p.play().unwrap();
        p.pump().unwrap();
        dev.run(50);
        assert_eq!(p.position_frames(), 0);
        dev.run(150);
        assert_eq!(p.position_frames(), 100);
    }

    #[test]
    fn stereo_and_empty_content() {
        let st = Audio::from_interleaved(R, 2, (0..200).map(|i| i as f32 / 1e3).collect()).unwrap();
        let (p, dev) = make_with(st.clone(), 128, 32, 0);
        p.play().unwrap();
        p.pump().unwrap();
        assert_eq!(&dev.run(50)[..], &st.samples()[..100]);
        let (empty, dev2) = make_with(Audio::silence(R, 1, 0).unwrap(), 64, 16, 0);
        empty.play().unwrap();
        assert!(empty.finished());
        assert_eq!(empty.pump().unwrap(), 0);
        assert!(dev2.run(8).iter().all(|&v| v == 0.0));
        assert_eq!(empty.position_frames(), 0);
    }

    #[test]
    fn drift_is_reference_minus_audio() {
        let (p, dev) = make(5000, 1024, 100);
        p.play().unwrap();
        p.pump().unwrap();
        dev.run(480);
        let pos = p.position();
        assert_eq!(p.drift_against(Ticks(pos.0 + 7)), Ticks(7));
        assert_eq!(p.drift_against(Ticks(pos.0 - 7)), Ticks(-7));
        assert!(p.drift_against(Ticks(i64::MIN)).0 < 0);
        assert_eq!(p.position().as_secs_f64(), 480.0 / f64::from(R));
        assert_eq!(TICKS_PER_SECOND / i64::from(R) * 480, p.position().0);
    }

    #[test]
    fn construction_errors() {
        let mixer = || Mixer::new(MixConfig::new(R, 2), vec![]).unwrap();
        let dev = |r, c| Box::new(NullBackend::new(r, c).unwrap());
        let cfg = PlayerConfig::default();
        assert!(matches!(
            Player::new(mixer(), dev(44_100, 2), cfg),
            Err(AudioError::FormatMismatch { .. })
        ));
        assert!(matches!(
            Player::new(mixer(), dev(R, 1), cfg),
            Err(AudioError::FormatMismatch { .. })
        ));
        let bad = |ring, block| {
            Player::new(
                mixer(),
                dev(R, 2),
                PlayerConfig {
                    ring_frames: ring,
                    block_frames: block,
                },
            )
        };
        assert!(bad(0, 1).is_err());
        assert!(bad(1 << 25, 1).is_err());
        assert!(bad(64, 0).is_err());
        assert!(bad(64, 65).is_err());
        let failing = Box::new(NullBackend::failing(R, 2).unwrap());
        assert!(matches!(
            Player::new(mixer(), failing, cfg),
            Err(AudioError::Device(_))
        ));
        assert_eq!(PlayerConfig::default().block_frames, 1024);
        assert!(bad(64, 64).is_ok());
    }

    #[test]
    fn drop_stops_the_device() {
        let (p, dev) = make(100, 64, 16);
        assert!(dev.is_running());
        assert_eq!((p.sample_rate(), p.channels()), (R, 1));
        drop(p);
        assert!(!dev.is_running());
    }

    #[test]
    fn background_pump_thread_keeps_the_ring_full() {
        let (mut p, dev) = make(48_000, 4096, 512);
        p.spawn_pump_thread(Duration::from_millis(1)).unwrap();
        assert!(p.spawn_pump_thread(Duration::from_millis(1)).is_err());
        p.play().unwrap();
        let mut got: Vec<f32> = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while got.len() < 20_000 && std::time::Instant::now() < deadline {
            // Only keep frames that were real audio (skip underrun silence at the start).
            let before = p.stats().frames_played;
            let out = dev.run(256);
            let real = (p.stats().frames_played - before) as usize;
            got.extend_from_slice(&out[..real]);
            std::thread::sleep(Duration::from_micros(200));
        }
        assert!(got.len() >= 20_000, "only {} frames", got.len());
        assert!(
            got.iter()
                .enumerate()
                .all(|(i, &v)| frame_of(v) == i as i64)
        );
    }

    #[test]
    fn pump_reports_frames_then_zero() {
        let (p, _dev) = make(10, 64, 16);
        assert_eq!(p.pump().unwrap(), 10);
        assert_eq!(p.pump().unwrap(), 0);
    }
}
