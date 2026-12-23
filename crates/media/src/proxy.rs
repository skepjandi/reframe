//! Low-resolution all-intra proxies for smooth scrubbing of heavy source video.

use std::path::Path;

use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};

use crate::cancel::{CancelToken, Progress};
use crate::encode::{Container, Encoder, ExportSettings, ExportSummary, RateControl, VideoCodec};
use crate::error::{MediaError, Result};
use crate::timing::frame_index_at;
use crate::types::{HdrToSdr, HwPolicy};
use crate::video::{Fit, VideoDecoder};

/// Proxy frame rate for sources that report no constant rate.
const FALLBACK_RATE: FrameRate = FrameRate::FPS_30;

/// Re-encodes the video of `path` into `out` at `scale` (0 to 1, each side rounded to an even
/// size) with every frame a key frame, so any frame decodes without its neighbours. The proxy is
/// upright (display rotation is applied to the pixels) and video only. Pictures keep their place
/// on the source's frame grid (30 fps when the source has no constant rate), so a variable-rate
/// source stays variable-rate.
/// `progress` receives the time converted out of the video's duration, in ticks. When `cancel` is
/// set the call returns [`MediaError::Cancelled`] and leaves no file behind.
pub fn generate_proxy(
    path: impl AsRef<Path>,
    out: impl AsRef<Path>,
    scale: f64,
    cancel: &CancelToken,
    mut progress: impl FnMut(Progress),
) -> Result<ExportSummary> {
    let (path, out) = (path.as_ref(), out.as_ref());
    if !scale.is_finite() || scale <= 0.0 || scale > 1.0 {
        return Err(MediaError::InvalidArgument(format!(
            "proxy scale {scale} is outside (0, 1]"
        )));
    }
    if same_file(path, out) {
        return Err(MediaError::InvalidArgument(
            "the proxy cannot overwrite its source".to_owned(),
        ));
    }
    cancel.check()?;
    let mut decoder = VideoDecoder::open_fit(
        path,
        HwPolicy::Auto,
        Fit::EvenFactor(scale),
        HdrToSdr::Automatic,
    )?;
    let rate = decoder.info().frame_rate.unwrap_or(FALLBACK_RATE);
    let duration = decoder.duration();
    let (width, height) = decoder.output_size();
    let mut settings = ExportSettings::new(width, height, rate, VideoCodec::H264, Container::Mp4);
    settings.rate_control = RateControl::Crf(14);
    settings.all_intra = true;
    let mut encoder = Encoder::create(out, &settings)?.with_cancel(cancel.clone());
    let end = Ticks(duration.0.saturating_add(TICKS_PER_SECOND));
    let mut last_index = -1;
    for item in decoder.frames(Ticks::ZERO..end)? {
        cancel.check()?;
        let item = item?;
        let index = frame_index_at(rate, item.time);
        if index > last_index {
            encoder.push_video(&item.frame, index)?;
            last_index = index;
        }
        progress(Progress {
            done: item.time.0.max(0) as u64,
            total: Some(duration.0.max(0) as u64),
        });
    }
    cancel.check()?;
    let summary = encoder.finish()?;
    progress(Progress {
        done: duration.0.max(0) as u64,
        total: Some(duration.0.max(0) as u64),
    });
    Ok(summary)
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
