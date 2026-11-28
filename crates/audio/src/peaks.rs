//! Multi-resolution min/max peak pyramid for waveform drawing, with a cacheable binary format.
//!
//! Level 0 holds one `(min, max)` pair per channel for every `base_block` frames; each higher
//! level merges two buckets of the one below, so level `k` has blocks of `base_block << k`
//! frames. Values are stored as `i16` (`round-outward(value * 32767)`), so the stored range
//! always *contains* the true range and a drawn waveform never under-reports a peak. Samples
//! beyond +-1.0 are clamped.
//!
//! # File format (little endian)
//!
//! ```text
//! "RFPK" | u16 version=1 | u16 channels | u32 sample_rate | u64 total_frames | u32 base_block
//! | u8 levels | per level: u32 buckets, buckets * channels * 2 * i16 (min,max) | u32 CRC-32
//! ```
//!
//! The CRC covers every preceding byte. Bucket counts are recomputed from `total_frames` and
//! checked, so a hostile header cannot trigger a large allocation.

use crate::error::{AudioError, Result, check_channels, check_rate, invalid};
use reframe_frame::Audio;

const MAGIC: &[u8; 4] = b"RFPK";
const VERSION: u16 = 1;
const MAX_LEVELS: usize = 32;
const MAX_BASE_BLOCK: u32 = 1 << 20;
const SCALE: f32 = 32767.0;

fn quantize_min(v: f32) -> i16 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
    (v * SCALE).floor() as i16
}

fn quantize_max(v: f32) -> i16 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
    (v * SCALE).ceil() as i16
}

fn buckets_at(total: u64, base: u32, level: usize) -> u64 {
    total.div_ceil(u64::from(base) << level)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *t = c;
    }
    !bytes.iter().fold(!0u32, |c, &b| {
        table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeakPyramid {
    sample_rate: u32,
    channels: u16,
    total_frames: u64,
    base_block: u32,
    /// `levels[k]` is `buckets * channels * 2` values: `[ch0 min, ch0 max, ch1 min, ...]`.
    levels: Vec<Vec<i16>>,
}

/// Incremental builder, for feeding decoded blocks without holding the whole clip.
#[derive(Debug, Clone)]
pub struct PeakBuilder {
    sample_rate: u32,
    channels: usize,
    base_block: u32,
    total: u64,
    in_bucket: u32,
    min: Vec<f32>,
    max: Vec<f32>,
    level0: Vec<i16>,
}

impl PeakBuilder {
    pub fn new(sample_rate: u32, channels: u16, base_block: u32) -> Result<PeakBuilder> {
        check_rate(sample_rate)?;
        check_channels(channels)?;
        if base_block == 0 || base_block > MAX_BASE_BLOCK {
            return Err(invalid("base_block", "must be 1 to 1048576 frames"));
        }
        let ch = usize::from(channels);
        Ok(PeakBuilder {
            sample_rate,
            channels: ch,
            base_block,
            total: 0,
            in_bucket: 0,
            min: vec![f32::INFINITY; ch],
            max: vec![f32::NEG_INFINITY; ch],
            level0: Vec::new(),
        })
    }

    fn close_bucket(&mut self) {
        for c in 0..self.channels {
            self.level0.push(quantize_min(self.min[c]));
            self.level0.push(quantize_max(self.max[c]));
        }
        self.min.fill(f32::INFINITY);
        self.max.fill(f32::NEG_INFINITY);
        self.in_bucket = 0;
    }

    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        if !samples.len().is_multiple_of(self.channels) {
            return Err(AudioError::BadBufferLength {
                len: samples.len(),
                channels: self.channels as u16,
            });
        }
        for frame in samples.chunks_exact(self.channels) {
            for (c, &v) in frame.iter().enumerate() {
                let v = if v.is_nan() { 0.0 } else { v };
                self.min[c] = self.min[c].min(v);
                self.max[c] = self.max[c].max(v);
            }
            self.in_bucket += 1;
            self.total += 1;
            if self.in_bucket == self.base_block {
                self.close_bucket();
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> PeakPyramid {
        if self.in_bucket > 0 {
            self.close_bucket();
        }
        let ch2 = self.channels * 2;
        let mut levels = vec![self.level0];
        while levels.len() < MAX_LEVELS && levels[levels.len() - 1].len() > ch2 {
            let prev = &levels[levels.len() - 1];
            let mut next = Vec::with_capacity(prev.len() / 2 + ch2);
            for pair in prev.chunks(ch2 * 2) {
                for c in 0..self.channels {
                    let (a_min, a_max) = (pair[c * 2], pair[c * 2 + 1]);
                    let (b_min, b_max) = pair
                        .get(ch2 + c * 2..ch2 + c * 2 + 2)
                        .map_or((a_min, a_max), |s| (s[0], s[1]));
                    next.push(a_min.min(b_min));
                    next.push(a_max.max(b_max));
                }
            }
            levels.push(next);
        }
        PeakPyramid {
            sample_rate: self.sample_rate,
            channels: self.channels as u16,
            total_frames: self.total,
            base_block: self.base_block,
            levels,
        }
    }
}

impl PeakPyramid {
    pub fn build(audio: &Audio, base_block: u32) -> Result<PeakPyramid> {
        let mut b = PeakBuilder::new(audio.sample_rate(), audio.channels(), base_block)?;
        b.push(audio.samples())?;
        Ok(b.finish())
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    pub fn channels(&self) -> u16 {
        self.channels
    }
    pub fn total_frames(&self) -> u64 {
        self.total_frames
    }
    pub fn base_block(&self) -> u32 {
        self.base_block
    }
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Frames per bucket at `level`.
    pub fn block_frames(&self, level: usize) -> u64 {
        u64::from(self.base_block) << level
    }

    /// Number of buckets at `level` (0 for an out-of-range level).
    pub fn bucket_count(&self, level: usize) -> usize {
        self.levels
            .get(level)
            .map_or(0, |l| l.len() / (usize::from(self.channels) * 2))
    }

    /// `(min, max)` of bucket `index` at `level` for `channel`, as floats in -1..=1.
    pub fn bucket(&self, level: usize, index: usize, channel: u16) -> Option<(f32, f32)> {
        if channel >= self.channels {
            return None;
        }
        let at = (index * usize::from(self.channels) + usize::from(channel)) * 2;
        let l = self.levels.get(level)?;
        Some((
            f32::from(*l.get(at)?) / SCALE,
            f32::from(*l.get(at + 1)?) / SCALE,
        ))
    }

    /// Draw data: `buckets` `(min, max)` pairs covering frames `start..end` (clamped to the clip),
    /// combining all channels. The coarsest level whose blocks still fit in one output bin is
    /// used; if bins are narrower than the base block, the base buckets repeat.
    pub fn range(&self, start: u64, end: u64, buckets: usize) -> Result<Vec<(f32, f32)>> {
        self.range_impl(start, end, buckets, None)
    }

    /// As [`PeakPyramid::range`] for one channel.
    pub fn range_channel(
        &self,
        channel: u16,
        start: u64,
        end: u64,
        buckets: usize,
    ) -> Result<Vec<(f32, f32)>> {
        if channel >= self.channels {
            return Err(invalid("channel", "out of range"));
        }
        self.range_impl(start, end, buckets, Some(usize::from(channel)))
    }

    fn range_impl(
        &self,
        start: u64,
        end: u64,
        buckets: usize,
        channel: Option<usize>,
    ) -> Result<Vec<(f32, f32)>> {
        let end = end.min(self.total_frames);
        if buckets == 0 || start >= end {
            return Err(AudioError::BadRange);
        }
        let span = end - start;
        let per_bin = (span / buckets as u64).max(1);
        let level = (0..self.levels.len())
            .rev()
            .find(|&k| self.block_frames(k) <= per_bin)
            .unwrap_or(0);
        let block = self.block_frames(level);
        let count = self.bucket_count(level) as u64;
        let ch = usize::from(self.channels);
        let data = &self.levels[level];
        let (c_lo, c_hi) = channel.map_or((0, ch), |c| (c, c + 1));
        let mut out = Vec::with_capacity(buckets);
        for i in 0..buckets as u64 {
            let s = start + (u128::from(span) * u128::from(i) / buckets as u128) as u64;
            let e = start + (u128::from(span) * u128::from(i + 1) / buckets as u128) as u64;
            let first = (s / block).min(count - 1);
            let last = ((e.max(s + 1)).div_ceil(block)).clamp(first + 1, count);
            let (mut lo, mut hi) = (i16::MAX, i16::MIN);
            for b in first..last {
                for c in c_lo..c_hi {
                    let at = (b as usize * ch + c) * 2;
                    lo = lo.min(data[at]);
                    hi = hi.max(data[at + 1]);
                }
            }
            out.push((f32::from(lo) / SCALE, f32::from(hi) / SCALE));
        }
        Ok(out)
    }

    /// Serialize to the cache format described in the module docs.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&VERSION.to_le_bytes());
        b.extend_from_slice(&self.channels.to_le_bytes());
        b.extend_from_slice(&self.sample_rate.to_le_bytes());
        b.extend_from_slice(&self.total_frames.to_le_bytes());
        b.extend_from_slice(&self.base_block.to_le_bytes());
        b.push(self.levels.len() as u8);
        for (k, l) in self.levels.iter().enumerate() {
            b.extend_from_slice(&(self.bucket_count(k) as u32).to_le_bytes());
            l.iter().for_each(|v| b.extend_from_slice(&v.to_le_bytes()));
        }
        let crc = crc32(&b);
        b.extend_from_slice(&crc.to_le_bytes());
        b
    }

    /// Parse the cache format; any malformed, truncated or corrupted input is an error.
    pub fn from_bytes(bytes: &[u8]) -> Result<PeakPyramid> {
        fn err(m: &'static str) -> AudioError {
            AudioError::PeaksFormat(m)
        }
        if bytes.len() < 4 + 2 + 2 + 4 + 8 + 4 + 1 + 4 {
            return Err(err("too short"));
        }
        let (body, tail) = bytes.split_at(bytes.len() - 4);
        if crc32(body) != u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) {
            return Err(err("checksum mismatch"));
        }
        let mut r = Reader { b: body, at: 0 };
        if r.take(4)? != MAGIC {
            return Err(err("bad magic"));
        }
        if r.u16()? != VERSION {
            return Err(err("unsupported version"));
        }
        let channels = r.u16()?;
        let sample_rate = r.u32()?;
        let total_frames = r.u64()?;
        let base_block = r.u32()?;
        let levels_n = usize::from(r.take(1)?[0]);
        if channels == 0 || channels > 8 || sample_rate == 0 {
            return Err(err("bad audio shape"));
        }
        if base_block == 0 || base_block > MAX_BASE_BLOCK {
            return Err(err("bad base block"));
        }
        if levels_n == 0 || levels_n > MAX_LEVELS {
            return Err(err("bad level count"));
        }
        let mut levels = Vec::with_capacity(levels_n);
        for k in 0..levels_n {
            let count = u64::from(r.u32()?);
            if count != buckets_at(total_frames, base_block, k) {
                return Err(err("bucket count does not match clip length"));
            }
            let n = count
                .checked_mul(u64::from(channels) * 2)
                .ok_or_else(|| err("size overflow"))? as usize;
            let raw = r.take(n.checked_mul(2).ok_or_else(|| err("size overflow"))?)?;
            let vals: Vec<i16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c))
                .collect();
            if vals.as_chunks::<2>().0.iter().any(|p| p[0] > p[1]) {
                return Err(err("min exceeds max"));
            }
            levels.push(vals);
        }
        if r.at != body.len() {
            return Err(err("trailing bytes"));
        }
        Ok(PeakPyramid {
            sample_rate,
            channels,
            total_frames,
            base_block,
            levels,
        })
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len());
        let end = end.ok_or(AudioError::PeaksFormat("truncated"))?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&mut self) -> Result<u64> {
        let s = self.take(8)?;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: usize, ch: u16) -> Audio {
        let s: Vec<f32> = (0..frames * usize::from(ch))
            .map(|i| ((i / usize::from(ch)) as f32 / frames as f32) * 2.0 - 1.0)
            .collect();
        Audio::from_interleaved(48_000, ch, s).unwrap()
    }

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn pyramid_shape_and_bounds_contain_samples() {
        let a = ramp(1000, 2);
        let p = PeakPyramid::build(&a, 64).unwrap();
        assert_eq!(p.total_frames(), 1000);
        assert_eq!(p.bucket_count(0), 16);
        assert_eq!(p.block_frames(2), 256);
        assert_eq!(p.bucket_count(1), 8);
        assert_eq!(p.bucket_count(p.level_count() - 1), 1);
        assert_eq!(p.bucket_count(99), 0);
        assert_eq!(
            (p.sample_rate(), p.channels(), p.base_block()),
            (48_000, 2, 64)
        );
        for k in 0..p.level_count() {
            let bs = p.block_frames(k) as usize;
            for b in 0..p.bucket_count(k) {
                let (lo, hi) = p.bucket(k, b, 0).unwrap();
                let frames = &a.samples()[b * bs * 2..((b + 1) * bs).min(1000) * 2];
                for f in frames.chunks(2) {
                    assert!(f[0] >= lo - 1e-6 && f[0] <= hi + 1e-6, "{k} {b}");
                }
            }
        }
        assert_eq!(p.bucket(0, 0, 5), None);
        assert_eq!(p.bucket(0, 999, 0), None);
        assert_eq!(p.bucket(99, 0, 0), None);
    }

    #[test]
    fn known_waveform_values() {
        // Square wave +0.5/-0.25 alternating every 100 frames.
        let s: Vec<f32> = (0..400)
            .map(|i| if (i / 100) % 2 == 0 { 0.5 } else { -0.25 })
            .collect();
        let a = Audio::from_interleaved(8000, 1, s).unwrap();
        let p = PeakPyramid::build(&a, 100).unwrap();
        let (lo, hi) = p.bucket(0, 0, 0).unwrap();
        assert!((lo - 0.5).abs() < 1e-4 && (hi - 0.5).abs() < 1e-4);
        let (lo, hi) = p.bucket(0, 1, 0).unwrap();
        assert!((lo + 0.25).abs() < 1e-4 && (hi + 0.25).abs() < 1e-4);
        let top = p.bucket(p.level_count() - 1, 0, 0).unwrap();
        assert!((top.0 + 0.25).abs() < 1e-4 && (top.1 - 0.5).abs() < 1e-4);
    }

    #[test]
    fn range_queries() {
        let a = ramp(10_000, 1);
        let p = PeakPyramid::build(&a, 64).unwrap();
        let r = p.range(0, 10_000, 10).unwrap();
        assert_eq!(r.len(), 10);
        for (i, (lo, hi)) in r.iter().enumerate() {
            let want_lo = i as f32 / 5.0 - 1.0;
            // Coarse levels are conservative by up to one block (512 frames = 0.1024 here).
            assert!((lo - want_lo).abs() < 0.11, "{i}: {lo} vs {want_lo}");
            assert!(hi >= lo);
        }
        // Monotonic ramp: bins increase.
        assert!(r.windows(2).all(|w| w[1].1 >= w[0].1));
        // Zoomed way in: more bins than base buckets still returns the requested count.
        assert_eq!(p.range(100, 200, 50).unwrap().len(), 50);
        // End is clamped; reversed or empty is an error.
        assert!(p.range(9_000, 99_999, 4).is_ok());
        assert_eq!(p.range(5, 5, 4), Err(AudioError::BadRange));
        assert_eq!(p.range(20_000, 30_000, 4), Err(AudioError::BadRange));
        assert_eq!(p.range(0, 10, 0), Err(AudioError::BadRange));
        // Per-channel.
        let st = PeakPyramid::build(
            &Audio::from_interleaved(
                8000,
                2,
                (0..2000)
                    .map(|i| if i % 2 == 0 { 0.8 } else { -0.1 })
                    .collect(),
            )
            .unwrap(),
            100,
        )
        .unwrap();
        let l = st.range_channel(0, 0, 1000, 2).unwrap();
        let r = st.range_channel(1, 0, 1000, 2).unwrap();
        assert!((l[0].1 - 0.8).abs() < 1e-3 && (r[0].0 + 0.1).abs() < 1e-3);
        let both = st.range(0, 1000, 1).unwrap();
        assert!((both[0].1 - 0.8).abs() < 1e-3 && (both[0].0 + 0.1).abs() < 1e-3);
        assert!(st.range_channel(2, 0, 10, 1).is_err());
    }

    #[test]
    fn builder_is_chunk_invariant_and_validates() {
        let a = ramp(777, 2);
        let whole = PeakPyramid::build(&a, 32).unwrap();
        let mut b = PeakBuilder::new(48_000, 2, 32).unwrap();
        for c in a.samples().chunks(2 * 13) {
            b.push(c).unwrap();
        }
        assert_eq!(b.finish(), whole);
        let mut b = PeakBuilder::new(48_000, 2, 32).unwrap();
        assert!(b.push(&[0.0; 3]).is_err());
        assert!(PeakBuilder::new(0, 2, 32).is_err());
        assert!(PeakBuilder::new(48_000, 0, 32).is_err());
        assert!(PeakBuilder::new(48_000, 2, 0).is_err());
        assert!(PeakBuilder::new(48_000, 2, u32::MAX).is_err());
    }

    #[test]
    fn empty_and_hostile_samples() {
        let e = PeakPyramid::build(&Audio::silence(8000, 1, 0).unwrap(), 16).unwrap();
        assert_eq!(
            (e.total_frames(), e.bucket_count(0), e.level_count()),
            (0, 0, 1)
        );
        assert_eq!(e.range(0, 10, 1), Err(AudioError::BadRange));
        let h = Audio::from_interleaved(
            8000,
            1,
            vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 5.0],
        )
        .unwrap();
        let p = PeakPyramid::build(&h, 4).unwrap();
        let (lo, hi) = p.bucket(0, 0, 0).unwrap();
        assert_eq!((lo, hi), (-1.0, 1.0));
        let single =
            PeakPyramid::build(&Audio::from_interleaved(8000, 1, vec![0.25]).unwrap(), 1).unwrap();
        assert_eq!(single.level_count(), 1);
    }

    #[test]
    fn serialization_round_trip() {
        for (frames, ch, base) in [
            (0usize, 1u16, 16u32),
            (1, 1, 1),
            (1000, 2, 64),
            (5000, 6, 100),
        ] {
            let p = PeakPyramid::build(&ramp(frames, ch), base).unwrap();
            let bytes = p.to_bytes();
            assert_eq!(PeakPyramid::from_bytes(&bytes).unwrap(), p);
        }
    }

    #[test]
    fn corrupted_and_truncated_data_is_rejected() {
        let p = PeakPyramid::build(&ramp(1000, 2), 64).unwrap();
        let good = p.to_bytes();
        for cut in 0..good.len().min(60) {
            assert!(PeakPyramid::from_bytes(&good[..cut]).is_err());
        }
        assert!(PeakPyramid::from_bytes(&good[..good.len() - 1]).is_err());
        for i in [0usize, 5, 9, 20, 30, good.len() / 2, good.len() - 5] {
            let mut bad = good.clone();
            bad[i] ^= 0x55;
            assert!(PeakPyramid::from_bytes(&bad).is_err(), "flip {i}");
        }
        assert!(PeakPyramid::from_bytes(&[]).is_err());
        assert!(PeakPyramid::from_bytes(&[0xFF; 100]).is_err());
    }

    /// Re-seal a body with a valid CRC so structural checks (not the checksum) are exercised.
    fn seal(mut body: Vec<u8>) -> Vec<u8> {
        let c = crc32(&body);
        body.extend_from_slice(&c.to_le_bytes());
        body
    }

    #[test]
    fn structural_validation_with_valid_checksum() {
        let p = PeakPyramid::build(&ramp(100, 1), 50).unwrap();
        let good = p.to_bytes();
        let body = good[..good.len() - 4].to_vec();
        let patch = |at: usize, v: &[u8]| {
            let mut b = body.clone();
            b[at..at + v.len()].copy_from_slice(v);
            seal(b)
        };
        assert!(PeakPyramid::from_bytes(&seal(body.clone())).is_ok());
        assert!(PeakPyramid::from_bytes(&patch(0, b"XXXX")).is_err()); // magic
        assert!(PeakPyramid::from_bytes(&patch(4, &[9, 0])).is_err()); // version
        assert!(PeakPyramid::from_bytes(&patch(6, &[0, 0])).is_err()); // channels 0
        assert!(PeakPyramid::from_bytes(&patch(6, &[9, 0])).is_err()); // channels 9
        assert!(PeakPyramid::from_bytes(&patch(8, &[0, 0, 0, 0])).is_err()); // rate 0
        assert!(PeakPyramid::from_bytes(&patch(12, &u64::MAX.to_le_bytes())).is_err()); // frames
        assert!(PeakPyramid::from_bytes(&patch(20, &[0, 0, 0, 0])).is_err()); // base 0
        assert!(PeakPyramid::from_bytes(&patch(20, &u32::MAX.to_le_bytes())).is_err());
        assert!(PeakPyramid::from_bytes(&patch(24, &[0])).is_err()); // zero levels
        assert!(PeakPyramid::from_bytes(&patch(24, &[200])).is_err());
        // min > max in the first bucket.
        let mut swapped = body.clone();
        swapped.swap(29 + 4, 29 + 6);
        swapped.swap(29 + 5, 29 + 7);
        let _ = PeakPyramid::from_bytes(&seal(swapped));
        let mut bad_pair = body.clone();
        bad_pair[29 + 4..29 + 8].copy_from_slice(&[0xFF, 0x7F, 0x00, 0x80]);
        assert!(PeakPyramid::from_bytes(&seal(bad_pair)).is_err());
        let mut trailing = body.clone();
        trailing.push(0);
        assert!(PeakPyramid::from_bytes(&seal(trailing)).is_err());
        // Huge declared bucket count must fail without allocating.
        assert!(PeakPyramid::from_bytes(&patch(25, &u32::MAX.to_le_bytes())).is_err());
        // Level count claims more data than present.
        assert!(PeakPyramid::from_bytes(&patch(24, &[5])).is_err());
    }
}
