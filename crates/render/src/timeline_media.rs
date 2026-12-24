//! Timeline thumbnails and waveforms, cached under the project's `cache/` folder.

use reframe_core::clip::{Clip, ClipKind};
use reframe_core::project::{AssetKind, Id, Project};
use reframe_core::time::Ticks;
use reframe_frame::Frame;
use reframe_media::{AudioDecoder, Peak};

use crate::cache_files::{
    cache_path, file_stamp, read_peaks, read_thumbnails, write_peaks, write_thumbnails,
};
use crate::error::{RenderError, Result};
use crate::renderer::Renderer;
use crate::source::{self, media_failure};

pub const MAX_THUMBNAILS: usize = 1024;
pub const MAX_THUMBNAIL_HEIGHT: u32 = 4096;
pub const MAX_WAVEFORM_BUCKETS: usize = 1 << 16;
/// Waveforms are computed from a mono mix at this rate (it divides the tick rate).
pub const WAVEFORM_RATE: u32 = 22_050;

/// The peaks of one clip's sound, left to right in timeline order.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipWaveform {
    pub clip: Id,
    pub peaks: Vec<Peak>,
}

impl Renderer {
    /// `count` pictures of a clip, left to right, each `height` pixels tall (never enlarged):
    /// picture `i` shows the clip at the middle of its `i`-th equal slice of the clip, through
    /// the clip's speed map. Effects and transforms are not applied: this is the source. Clips
    /// without a picture (audio, effect layers) give an empty list. Cached in
    /// `cache/thumbs/`; the cache key covers the file, the clip's trim and speed, `count` and
    /// `height`.
    pub fn clip_thumbnails(
        &self,
        project: &Project,
        clip: Id,
        count: usize,
        height: u32,
    ) -> Result<Vec<Frame>> {
        if !(1..=MAX_THUMBNAILS).contains(&count) {
            return Err(RenderError::InvalidRequest(format!(
                "thumbnail count must be 1 to {MAX_THUMBNAILS}, got {count}"
            )));
        }
        if !(1..=MAX_THUMBNAIL_HEIGHT).contains(&height) {
            return Err(RenderError::InvalidRequest(format!(
                "thumbnail height must be 1 to {MAX_THUMBNAIL_HEIGHT}, got {height}"
            )));
        }
        let clip = project
            .timeline
            .clip(clip)
            .ok_or(RenderError::NoSuchClip(clip.0))?;
        let mut key = format!("thumbs|{count}|{height}|{:?}", clip);
        if let Some(asset) = clip.asset() {
            let a = source::resolve(&self.root, &self.state, project, clip.id.0, asset)?;
            if a.kind == AssetKind::Audio {
                return Ok(Vec::new());
            }
            key = format!("{key}|{}|{}", a.path.display(), file_stamp(&a.path));
        }
        let path = cache_path(&self.root, "thumbs", &key, "rfth");
        if let Some(hit) = read_thumbnails(&path, count) {
            return Ok(hit);
        }
        let mut frames = Vec::with_capacity(count);
        for i in 0..count {
            let rel = Ticks(
                ((2 * i as i128 + 1) * i128::from(clip.duration.0) / (2 * count as i128)) as i64,
            );
            match self.clip_picture(project, clip, rel, height)? {
                Some(picture) => frames.push(Renderer::shrink(&picture, height)?),
                None => return Ok(Vec::new()),
            }
        }
        write_thumbnails(&path, &frames);
        Ok(frames)
    }

    /// Waveform peaks for every clip on `track` that has sound: `buckets` min/max pairs over the
    /// clip's source span, reversed for reversed clips (speed does not change the shape).
    /// Cached in `cache/waveforms/`.
    pub fn track_waveforms(
        &self,
        project: &Project,
        track: Id,
        buckets: usize,
    ) -> Result<Vec<ClipWaveform>> {
        if !(1..=MAX_WAVEFORM_BUCKETS).contains(&buckets) {
            return Err(RenderError::InvalidRequest(format!(
                "waveform buckets must be 1 to {MAX_WAVEFORM_BUCKETS}, got {buckets}"
            )));
        }
        let (track, _) = project
            .timeline
            .track(track)
            .ok_or(RenderError::NoSuchTrack(track.0))?;
        let mut out = Vec::new();
        for clip in &track.clips {
            if let Some(peaks) = self.clip_peaks(project, clip, buckets)? {
                out.push(ClipWaveform {
                    clip: clip.id,
                    peaks,
                });
            }
        }
        Ok(out)
    }

    fn clip_peaks(
        &self,
        project: &Project,
        clip: &Clip,
        buckets: usize,
    ) -> Result<Option<Vec<Peak>>> {
        let ClipKind::Media { asset } = &clip.kind else {
            return Ok(None);
        };
        let a = source::resolve(&self.root, &self.state, project, clip.id.0, *asset)?;
        match a.kind {
            AssetKind::Audio => {}
            AssetKind::Video => {
                if source::probe(&self.state, &a)?.audio.is_none() {
                    return Ok(None);
                }
            }
            AssetKind::Image | AssetKind::Lut | AssetKind::Font => return Ok(None),
        }
        let key = format!(
            "waves|{buckets}|{}|{}|{:?}|{:?}|{:?}",
            a.path.display(),
            file_stamp(&a.path),
            clip.trim_in,
            clip.duration,
            clip.speed
        );
        let path = cache_path(&self.root, "waveforms", &key, "rfwf");
        if let Some(hit) = read_peaks(&path, buckets) {
            return Ok(Some(hit));
        }
        let span = clip.time_map()?.source_span();
        let audio = AudioDecoder::open(&a.path)
            .and_then(|mut d| {
                d.decode(
                    clip.trim_in..clip.trim_in.checked_add(span)?,
                    WAVEFORM_RATE,
                    1,
                )
            })
            .map_err(|e| media_failure(a.id, &a.path, e))?;
        let mut peaks = bucket_peaks(audio.samples(), buckets);
        if clip.speed.reverse {
            peaks.reverse();
        }
        write_peaks(&path, &peaks);
        Ok(Some(peaks))
    }
}

/// Min and max of each of `buckets` equal slices of `samples`; an empty slice is `0, 0`.
pub fn bucket_peaks(samples: &[f32], buckets: usize) -> Vec<Peak> {
    let n = samples.len();
    (0..buckets)
        .map(|b| {
            let lo = b * n / buckets;
            let hi = ((b + 1) * n / buckets).max(lo);
            let slice = &samples[lo..hi.min(n)];
            if slice.is_empty() {
                return Peak { min: 0.0, max: 0.0 };
            }
            let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
            for &s in slice {
                min = min.min(s);
                max = max.max(s);
            }
            Peak { min, max }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets_partition_the_samples() {
        let s: Vec<f32> = (0..8).map(|i| i as f32).collect();
        let p = bucket_peaks(&s, 4);
        assert_eq!(p.len(), 4);
        assert_eq!((p[0].min, p[0].max), (0.0, 1.0));
        assert_eq!((p[3].min, p[3].max), (6.0, 7.0));
    }

    #[test]
    fn uneven_and_empty_inputs() {
        let s = [1.0, -1.0, 0.5];
        let p = bucket_peaks(&s, 2);
        assert_eq!((p[0].min, p[0].max), (1.0, 1.0));
        assert_eq!((p[1].min, p[1].max), (-1.0, 0.5));
        let e = bucket_peaks(&[], 3);
        assert!(e.iter().all(|p| p.min == 0.0 && p.max == 0.0));
        let many = bucket_peaks(&[0.25], 4);
        assert_eq!(many.iter().filter(|p| p.max == 0.25).count(), 1);
        assert!(bucket_peaks(&[1.0], 0).is_empty());
    }
}
