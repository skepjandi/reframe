//! Reading what a media file contains without decoding it.

use std::path::Path;

use reframe_core::time::Ticks;

use crate::error::{MediaError, Result};
use crate::ffi::{Input, StreamDesc};
use crate::timing::{TimeBase, frame_rate_from};
use crate::types::{AudioInfo, Probe, Rotation, StreamInfo, StreamKind, VideoInfo};

/// `AV_TIME_BASE`: the container duration is in microseconds.
const MICROS: TimeBase = TimeBase {
    num: 1,
    den: 1_000_000,
};

/// Opens `path` and describes its container and streams.
pub fn probe(path: impl AsRef<Path>) -> Result<Probe> {
    let path = path.as_ref();
    let input = Input::open(path)?;
    describe_file(path, &input)
}

/// [`describe`] plus a packet scan that settles the frame rate when the container's own
/// numbers disagree or are missing.
pub(crate) fn describe_file(path: &Path, input: &Input) -> Result<Probe> {
    let mut probe = describe(input)?;
    let target = (0..input.stream_count())
        .filter_map(|i| input.describe(i))
        .find(|d| d.kind == StreamKind::Video && !d.attached_picture);
    if let (Some(desc), Some(video)) = (target, probe.video.as_mut())
        && rate_is_ambiguous(&desc)
    {
        video.frame_rate = measure_frame_rate(path, &desc)?;
    }
    Ok(probe)
}

pub(crate) fn describe(input: &Input) -> Result<Probe> {
    let descs: Vec<StreamDesc> = (0..input.stream_count())
        .filter_map(|i| input.describe(i))
        .collect();
    let streams = descs
        .iter()
        .map(|d| {
            Ok(StreamInfo {
                index: d.index,
                kind: d.kind,
                codec: d.codec_name.clone(),
                attached_picture: d.attached_picture,
                duration: stream_duration(d)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let video = descs
        .iter()
        .find(|d| d.kind == StreamKind::Video && !d.attached_picture)
        .map(video_info)
        .transpose()?;
    let audio = descs
        .iter()
        .find(|d| d.kind == StreamKind::Audio)
        .map(audio_info)
        .transpose()?;
    let duration = container_duration(input, &streams)?;
    Ok(Probe {
        container: input.format_name(),
        duration,
        video,
        audio,
        streams,
    })
}

fn container_duration(input: &Input, streams: &[StreamInfo]) -> Result<Ticks> {
    if let Some(micros) = input.duration_micros() {
        return MICROS.to_ticks(micros);
    }
    Ok(streams
        .iter()
        .filter_map(|s| s.duration)
        .max()
        .unwrap_or(Ticks::ZERO))
}

fn stream_duration(desc: &StreamDesc) -> Result<Option<Ticks>> {
    let Some(duration) = desc.duration else {
        return Ok(None);
    };
    match TimeBase::new(desc.time_base.0, desc.time_base.1) {
        Ok(base) if duration >= 0 => Ok(Some(base.to_ticks(duration)?)),
        _ => Ok(None),
    }
}

fn dimension(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

fn same_rate(a: (i32, i32), b: (i32, i32)) -> bool {
    i64::from(a.0) * i64::from(b.1) == i64::from(b.0) * i64::from(a.1)
}

fn valid_rate(rate: (i32, i32)) -> bool {
    rate.0 > 0 && rate.1 > 0
}

/// Whether the container's average and "real base" rates leave the frame rate unsettled: they
/// disagree (variable frame rate) or only the guess is present.
fn rate_is_ambiguous(desc: &StreamDesc) -> bool {
    let (avg, real) = (desc.avg_frame_rate, desc.r_frame_rate);
    match (valid_rate(avg), valid_rate(real)) {
        (true, true) => !same_rate(avg, real),
        (false, true) => true,
        _ => false,
    }
}

/// The constant frame rate the container reports, when it is unambiguous.
fn frame_rate_of(desc: &StreamDesc) -> Option<reframe_core::time::FrameRate> {
    let (avg, real) = (desc.avg_frame_rate, desc.r_frame_rate);
    match (valid_rate(avg), valid_rate(real)) {
        (true, true) if same_rate(avg, real) => frame_rate_from(avg.0, avg.1),
        (true, false) => frame_rate_from(avg.0, avg.1),
        _ => None,
    }
}

/// Packets examined when settling the frame rate.
const SCAN_PACKETS: usize = 1024;

/// Reads packet timestamps of the stream: the rate when they sit on a constant grid (within one
/// time-base unit, so millisecond Matroska stamps of 30 fps count), `None` when frames are
/// spaced irregularly.
fn measure_frame_rate(
    path: &Path,
    desc: &StreamDesc,
) -> Result<Option<reframe_core::time::FrameRate>> {
    let mut input = Input::open(path)?;
    let mut packet = crate::ffi::Packet::new()?;
    let mut stamps: Vec<i64> = Vec::new();
    while stamps.len() < SCAN_PACKETS {
        match input.read(&mut packet) {
            Ok(true) => {}
            Ok(false) | Err(_) => break,
        }
        if packet.stream_index() == desc.index
            && let Some(pts) = packet.pts()
        {
            stamps.push(pts);
        }
        packet.unref();
    }
    stamps.sort_unstable();
    stamps.dedup();
    if stamps.len() < 2 {
        return Ok(frame_rate_from(desc.r_frame_rate.0, desc.r_frame_rate.1));
    }
    let (num, den) = (i128::from(desc.time_base.0), i128::from(desc.time_base.1));
    let first = stamps[0];
    let span = i128::from(stamps[stamps.len() - 1] - first);
    let intervals = (stamps.len() - 1) as i128;
    // Frame length in time-base units, as a ratio: span / intervals.
    let grid = |i: usize| i128::from(first) + span * i as i128 / intervals;
    let regular = stamps
        .iter()
        .enumerate()
        .all(|(i, &pts)| (i128::from(pts) - grid(i)).abs() <= 1);
    if !regular {
        return Ok(None);
    }
    // frames per second = intervals * den / (span * num), reduced and range-checked.
    let (n, d) = (intervals * den, span * num);
    let g = gcd(n, d);
    let (n, d) = (n / g, d / g);
    Ok(i32::try_from(n)
        .ok()
        .zip(i32::try_from(d).ok())
        .and_then(|(n, d)| frame_rate_from(n, d))
        .or_else(|| frame_rate_from(desc.r_frame_rate.0, desc.r_frame_rate.1)))
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

fn video_info(desc: &StreamDesc) -> Result<VideoInfo> {
    let rotation = Rotation::from_degrees(desc.rotation_degrees);
    let (coded_width, coded_height) = (dimension(desc.width), dimension(desc.height));
    let (width, height) = if rotation.swaps_axes() {
        (coded_height, coded_width)
    } else {
        (coded_width, coded_height)
    };
    Ok(VideoInfo {
        width,
        height,
        coded_width,
        coded_height,
        frame_rate: frame_rate_of(desc),
        codec: desc.codec_name.clone(),
        rotation,
        pixel_format: desc.pixel_format_name.clone(),
        has_alpha: desc.has_alpha,
        bit_depth: desc.bit_depth,
        duration: stream_duration(desc)?,
    })
}

fn audio_info(desc: &StreamDesc) -> Result<AudioInfo> {
    let sample_rate = u32::try_from(desc.sample_rate).map_err(|_| {
        MediaError::InvalidArgument(format!("audio sample rate {} is invalid", desc.sample_rate))
    })?;
    let channels = u16::try_from(desc.channels).unwrap_or(0);
    Ok(AudioInfo {
        sample_rate,
        channels,
        codec: desc.codec_name.clone(),
        duration: stream_duration(desc)?,
    })
}
