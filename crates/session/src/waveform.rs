//! Waveform pictures for timeline clips.
//!
//! An asset's peaks are kept with coarser levels on top (each level merges twice as many
//! buckets as the one below), so a picture of any width reads a few entries per column
//! whatever the zoom. Trim, speed and reverse are applied through the clip's time map, so
//! the picture shows the part of the source the clip plays.

use std::sync::Arc;

use reframe_core::{Clip, Ticks};
use reframe_frame::Frame;
use reframe_media::Peak;

use crate::error::{AppError, Result};

/// Most columns one waveform picture has. A wider clip is drawn as several pictures side by side.
pub const MAX_BARS: usize = 4096;
/// Tallest waveform picture, in pixels.
pub const MAX_HEIGHT: u32 = 512;

const SILENCE: Peak = Peak { min: 0.0, max: 0.0 };

fn merge(a: Peak, b: Peak) -> Peak {
    Peak {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}

/// An asset's peaks with coarser levels above them.
pub struct Pyramid {
    base: Arc<Vec<Peak>>,
    /// `coarser[k - 1]` holds one entry per `2^k` base buckets.
    coarser: Vec<Vec<Peak>>,
}

impl Pyramid {
    pub fn new(base: Arc<Vec<Peak>>) -> Pyramid {
        let mut coarser: Vec<Vec<Peak>> = Vec::new();
        let mut len = base.len();
        while len > 1 {
            let level = match coarser.last() {
                Some(finer) => finer.as_slice(),
                None => base.as_slice(),
            };
            let next: Vec<Peak> = level
                .chunks(2)
                .map(|pair| pair.iter().copied().reduce(merge).unwrap_or(SILENCE))
                .collect();
            len = next.len();
            coarser.push(next);
        }
        Pyramid { base, coarser }
    }

    pub fn made_from(&self, peaks: &Arc<Vec<Peak>>) -> bool {
        Arc::ptr_eq(&self.base, peaks)
    }

    /// Whether anyone else still has the peaks.
    pub fn is_in_use(&self) -> bool {
        Arc::strong_count(&self.base) > 1
    }

    /// Number of base buckets (the asset's peak count).
    pub fn buckets(&self) -> usize {
        self.base.len()
    }

    /// Loudest absolute peak among base buckets `from..to`, from the coarsest level that fits
    /// the span. A coarse entry that straddles `from` or `to` also counts its neighbours, so the
    /// edges can read up to one coarse entry louder than the exact range.
    fn loudest(&self, from: usize, to: usize) -> f32 {
        let len = self.base.len();
        if len == 0 {
            return 0.0;
        }
        let from = from.min(len - 1);
        let to = to.clamp(from + 1, len);
        let shift = (to - from)
            .ilog2()
            .min(u32::try_from(self.coarser.len()).unwrap_or(u32::MAX));
        let level = if shift == 0 {
            self.base.as_slice()
        } else {
            self.coarser
                .get(shift as usize - 1)
                .map_or(self.base.as_slice(), Vec::as_slice)
        };
        let lo = from >> shift;
        let hi = (((to - 1) >> shift) + 1).min(level.len());
        level
            .get(lo..hi)
            .unwrap_or(&[])
            .iter()
            .fold(0.0_f32, |top, p| top.max(p.min.abs()).max(p.max.abs()))
    }
}

/// The part of a clip that a picture shows, when the whole clip is `clip` columns wide: `bars`
/// columns from the column `from` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    pub from: usize,
    pub bars: usize,
    pub clip: usize,
}

/// Draws a part of `clip`, at most `height` pixels high: each column is a centred bar in `color`,
/// the rest of the picture is transparent. `asset_len` is the whole source's length.
pub fn render(
    pyramid: &Pyramid,
    clip: &Clip,
    asset_len: Ticks,
    slice: Slice,
    height: u32,
    color: [u8; 3],
) -> Result<Frame> {
    let bars = slice.bars;
    let fits = slice
        .from
        .checked_add(bars)
        .is_some_and(|to| to <= slice.clip);
    if bars == 0 || bars > MAX_BARS || height == 0 || height > MAX_HEIGHT || !fits {
        return Err(AppError::invalid("waveform size out of range"));
    }
    let map = clip
        .time_map()
        .map_err(|source| AppError::invalid(format!("clip {} speed: {source}", clip.id.0)))?;
    let buckets = pyramid.buckets();
    let asset = asset_len.0.max(1);
    let bucket = |t: Ticks| -> usize {
        let t = i128::from(t.0.clamp(0, asset));
        let index = t * buckets as i128 / i128::from(asset);
        (index as usize).min(buckets.saturating_sub(1))
    };
    let edge = |bar: usize| -> Result<usize> {
        let column = (slice.from + bar) as i128;
        let rel = i128::from(clip.duration.0) * column / slice.clip as i128;
        let rel = Ticks(i64::try_from(rel).map_err(|_| AppError::invalid("clip too long"))?);
        Ok(bucket(map.source_time(rel)?))
    };
    let mut amps = Vec::with_capacity(bars);
    for bar in 0..bars {
        let (a, b) = (edge(bar)?, edge(bar + 1)?);
        let loud = pyramid.loudest(a.min(b), a.max(b) + 1);
        amps.push(loud.clamp(0.0, 1.0));
    }

    let width = u32::try_from(bars).map_err(|_| AppError::invalid("too many bars"))?;
    let mut out = Frame::new(width, height).map_err(|e| AppError::invalid(e.to_string()))?;
    let stride = bars * 4;
    let rgba = [color[0], color[1], color[2], 255];
    let mid = height / 2;
    let data = out.data_mut();
    for (x, amp) in amps.iter().enumerate() {
        let half = (amp * height as f32 / 2.0).round() as u32;
        let top = mid.saturating_sub(half);
        let bottom = (mid + half).min(height);
        for y in top..bottom {
            let at = y as usize * stride + x * 4;
            if let Some(px) = data.get_mut(at..at + 4) {
                px.copy_from_slice(&rgba);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peaks(values: &[f32]) -> Arc<Vec<Peak>> {
        Arc::new(values.iter().map(|&v| Peak { min: -v, max: v }).collect())
    }

    #[test]
    fn aligned_span_reads_exact_loudest() {
        let mut values = vec![0.1_f32; 1024];
        values[700] = 0.9;
        let pyramid = Pyramid::new(peaks(&values));
        assert_eq!(pyramid.loudest(0, 1024), 0.9);
        assert_eq!(pyramid.loudest(700, 701), 0.9);
        assert_eq!(pyramid.loudest(0, 256), 0.1);
    }

    #[test]
    fn empty_and_out_of_range_spans_are_safe() {
        let pyramid = Pyramid::new(peaks(&[0.5, 0.25]));
        assert_eq!(Pyramid::new(Arc::new(Vec::new())).loudest(0, 10), 0.0);
        assert_eq!(pyramid.loudest(1, 99), 0.25);
        assert_eq!(pyramid.loudest(5, 2), 0.25);
    }

    #[test]
    fn coarser_levels_keep_the_loudest_value() {
        let values: Vec<f32> = (0..37).map(|i| if i == 20 { 0.75 } else { 0.2 }).collect();
        let pyramid = Pyramid::new(peaks(&values));
        assert_eq!(pyramid.loudest(0, 37), 0.75);
        assert_eq!(pyramid.loudest(20, 21), 0.75);
    }

    /// The height of each column's bar.
    fn heights(clip: &Clip, slice: Slice) -> Vec<u32> {
        // Ten seconds, louder and louder.
        let values: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let pyramid = Pyramid::new(peaks(&values));
        let length = Ticks(10 * reframe_core::TICKS_PER_SECOND);
        let picture = render(&pyramid, clip, length, slice, 100, [255; 3]).unwrap();
        let lit = |x, y| picture.pixel(x, y).is_some_and(|px| px[3] > 0);
        let height = |x| (0..picture.height()).filter(|y| lit(x, *y)).count() as u32;
        (0..picture.width()).map(height).collect()
    }

    #[test]
    fn pictures_side_by_side_are_the_whole_and_follow_trim_and_direction() {
        let second = reframe_core::TICKS_PER_SECOND;
        let kind = reframe_core::ClipKind::Media {
            asset: reframe_core::Id(1),
        };
        // The second half of the sound.
        let (start, length) = (Ticks(0), Ticks(5 * second));
        let mut clip = Clip::new(reframe_core::Id(2), kind, start, length, length);
        let slice = |from, bars| Slice {
            from,
            bars,
            clip: 200,
        };
        let whole = heights(&clip, slice(0, 200));
        assert!(whole.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(
            (50..=54).contains(&whole[0]) && whole[199] >= 98,
            "{whole:?}"
        );
        let parts = [heights(&clip, slice(0, 70)), heights(&clip, slice(70, 130))];
        assert_eq!(parts.concat(), whole);
        clip.speed.reverse = true;
        let back = heights(&clip, slice(0, 200));
        assert!(back[0] >= 98 && back.windows(2).all(|pair| pair[0] >= pair[1]));

        let length = Ticks(10 * second);
        let pyramid = Pyramid::new(peaks(&[0.5; 10]));
        for bad in [slice(0, 0), slice(150, 60), slice(usize::MAX, 2)] {
            assert!(render(&pyramid, &clip, length, bad, 10, [0; 3]).is_err());
        }
        let wide = Slice {
            from: 0,
            bars: MAX_BARS + 1,
            clip: MAX_BARS + 1,
        };
        assert!(render(&pyramid, &clip, length, wide, 10, [0; 3]).is_err());
    }
}
