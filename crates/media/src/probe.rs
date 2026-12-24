//! Reading what a media file contains without decoding it.

use std::path::Path;

use reframe_core::time::Ticks;

use crate::error::{MediaError, Result};
use crate::ffi::{Input, StreamColour, StreamDesc};
use crate::timing::{TimeBase, frame_rate_from};
use crate::types::{
    AudioInfo, ColourInfo, ColourMatrix, ColourPrimaries, ColourRange, ColourTransfer, DolbyVision,
    Probe, Rotation, StreamInfo, StreamKind, VideoInfo,
};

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
        colour: colour_info(&desc.colour)?,
        duration: stream_duration(desc)?,
    })
}

/// `AVCOL_*` codes from libavutil/pixfmt.h, as carried by `StreamColour`.
const PRI_BT709: i32 = 1;
const PRI_BT2020: i32 = 9;
const PRI_DISPLAY_P3: i32 = 12;
const TRC_BT709: i32 = 1;
const TRC_SRGB: i32 = 13;
const TRC_PQ: i32 = 16;
const TRC_HLG: i32 = 18;
const SPC_RGB: i32 = 0;
const SPC_BT709: i32 = 1;
const SPC_BT470BG: i32 = 5;
const SPC_SMPTE170M: i32 = 6;
const SPC_BT2020_NCL: i32 = 9;
const RANGE_JPEG: i32 = 2;
const UNSPECIFIED: i32 = 2;

/// Resolves the stream's colour tags. An unspecified transfer comes from the Dolby Vision base
/// layer when there is one; an HDR transfer implies BT.2020 primaries and matrix; anything else
/// implies BT.709. An unspecified SDR matrix stays `Unspecified`, so the size rule still applies.
fn colour_info(stream: &StreamColour) -> Result<ColourInfo> {
    let dolby_vision = stream
        .dolby_vision
        .map(|(profile, compatibility_id)| DolbyVision {
            profile,
            compatibility_id,
        });
    if let Some(dv) = dolby_vision
        && !dolby_vision_supported(dv)
    {
        return Err(MediaError::UnsupportedColour(format!(
            "it uses Dolby Vision profile {}, which holds no ordinary picture; export it as HDR10, HLG or a normal video first",
            dv.profile
        )));
    }
    let transfer = match stream.transfer {
        TRC_BT709 => ColourTransfer::Bt709,
        TRC_SRGB => ColourTransfer::Srgb,
        TRC_PQ => ColourTransfer::Pq,
        TRC_HLG => ColourTransfer::Hlg,
        UNSPECIFIED => match dolby_vision.map(|dv| dv.compatibility_id) {
            Some(4) => ColourTransfer::Hlg,
            Some(1 | 6) => ColourTransfer::Pq,
            _ => ColourTransfer::Bt709,
        },
        _ => ColourTransfer::Other,
    };
    let hdr = matches!(transfer, ColourTransfer::Pq | ColourTransfer::Hlg);
    let primaries = match stream.primaries {
        PRI_BT709 => ColourPrimaries::Bt709,
        PRI_BT2020 => ColourPrimaries::Bt2020,
        PRI_DISPLAY_P3 => ColourPrimaries::DisplayP3,
        UNSPECIFIED if hdr => ColourPrimaries::Bt2020,
        UNSPECIFIED => ColourPrimaries::Bt709,
        _ => ColourPrimaries::Other,
    };
    let matrix = match stream.matrix {
        SPC_RGB => ColourMatrix::Rgb,
        SPC_BT709 => ColourMatrix::Bt709,
        SPC_BT470BG | SPC_SMPTE170M => ColourMatrix::Bt601,
        SPC_BT2020_NCL => ColourMatrix::Bt2020Ncl,
        UNSPECIFIED if hdr || primaries == ColourPrimaries::Bt2020 => ColourMatrix::Bt2020Ncl,
        UNSPECIFIED if primaries == ColourPrimaries::DisplayP3 => ColourMatrix::Bt709,
        UNSPECIFIED => ColourMatrix::Unspecified,
        _ => ColourMatrix::Other,
    };
    let range = if stream.range == RANGE_JPEG || matrix == ColourMatrix::Rgb {
        ColourRange::Full
    } else {
        ColourRange::Limited
    };
    Ok(ColourInfo {
        primaries,
        transfer,
        matrix,
        range,
        dolby_vision,
        max_cll_nits: stream.max_cll_nits,
        mastering_max_nits: stream.mastering_max_nits,
    })
}

/// Without a compatible base picture (profile 5, and compatibility id 0 of the single-layer profiles 8,
/// 9 and 10) the colours only make sense to a Dolby Vision decoder.
fn dolby_vision_supported(dv: DolbyVision) -> bool {
    match dv.profile {
        5 => false,
        8..=10 => dv.compatibility_id != 0,
        _ => true,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    const RANGE_UNSPECIFIED: i32 = 0;

    fn stream(primaries: i32, transfer: i32, matrix: i32, range: i32) -> StreamColour {
        StreamColour {
            primaries,
            transfer,
            matrix,
            range,
            dolby_vision: None,
            max_cll_nits: None,
            mastering_max_nits: None,
        }
    }

    fn resolved(stream: &StreamColour) -> ColourInfo {
        colour_info(stream).expect("colour resolves")
    }

    #[test]
    fn tagged_bt2020_hlg_keeps_its_tags() {
        let info = resolved(&stream(PRI_BT2020, TRC_HLG, SPC_BT2020_NCL, 1));
        assert_eq!(info.primaries, ColourPrimaries::Bt2020);
        assert_eq!(info.transfer, ColourTransfer::Hlg);
        assert_eq!(info.matrix, ColourMatrix::Bt2020Ncl);
        assert_eq!(info.range, ColourRange::Limited);
    }

    #[test]
    fn untagged_hdr_transfer_implies_bt2020_primaries_and_matrix() {
        let info = resolved(&stream(UNSPECIFIED, TRC_PQ, UNSPECIFIED, RANGE_UNSPECIFIED));
        assert_eq!(info.primaries, ColourPrimaries::Bt2020);
        assert_eq!(info.transfer, ColourTransfer::Pq);
        assert_eq!(info.matrix, ColourMatrix::Bt2020Ncl);
        assert_eq!(info.range, ColourRange::Limited);
    }

    #[test]
    fn untagged_sdr_keeps_the_matrix_unspecified_for_the_size_rule() {
        let info = resolved(&stream(
            UNSPECIFIED,
            UNSPECIFIED,
            UNSPECIFIED,
            RANGE_UNSPECIFIED,
        ));
        assert_eq!(info.primaries, ColourPrimaries::Bt709);
        assert_eq!(info.transfer, ColourTransfer::Bt709);
        assert_eq!(info.matrix, ColourMatrix::Unspecified);
    }

    #[test]
    fn tagged_display_p3_srgb_is_wide_colour_sdr() {
        let info = resolved(&stream(PRI_DISPLAY_P3, TRC_SRGB, SPC_BT709, RANGE_JPEG));
        assert_eq!(info.primaries, ColourPrimaries::DisplayP3);
        assert_eq!(info.transfer, ColourTransfer::Srgb);
        assert_eq!(info.matrix, ColourMatrix::Bt709);
        assert_eq!(info.range, ColourRange::Full);
    }

    #[test]
    fn dolby_vision_compatibility_selects_an_untagged_transfer() {
        for (compatibility_id, expected) in [
            (4, ColourTransfer::Hlg),
            (1, ColourTransfer::Pq),
            (6, ColourTransfer::Pq),
            (2, ColourTransfer::Bt709),
        ] {
            let mut hdr = stream(UNSPECIFIED, UNSPECIFIED, UNSPECIFIED, UNSPECIFIED);
            hdr.dolby_vision = Some((8, compatibility_id));
            assert_eq!(
                resolved(&hdr).transfer,
                expected,
                "compatibility id {compatibility_id}"
            );
        }
    }

    #[test]
    fn dolby_vision_profile_five_is_refused() {
        let mut dv = stream(UNSPECIFIED, UNSPECIFIED, UNSPECIFIED, UNSPECIFIED);
        dv.dolby_vision = Some((5, 0));
        assert!(matches!(
            colour_info(&dv),
            Err(MediaError::UnsupportedColour(message)) if message.contains("profile 5")
        ));
    }

    #[test]
    fn dolby_vision_without_a_base_picture_is_refused() {
        let mut dv = stream(UNSPECIFIED, UNSPECIFIED, UNSPECIFIED, RANGE_UNSPECIFIED);
        dv.dolby_vision = Some((8, 0));
        assert!(matches!(
            colour_info(&dv),
            Err(MediaError::UnsupportedColour(message)) if message.contains("profile 8")
        ));
    }

    #[test]
    fn unspecified_range_is_limited() {
        let info = resolved(&stream(PRI_BT709, TRC_BT709, SPC_BT709, RANGE_UNSPECIFIED));
        assert_eq!(info.range, ColourRange::Limited);
    }

    #[test]
    fn peak_skips_zero_metadata_and_falls_back_to_1000_nits() {
        let mut meta = stream(PRI_BT2020, TRC_PQ, SPC_BT2020_NCL, 1);
        meta.max_cll_nits = Some(0);
        meta.mastering_max_nits = Some(600);
        assert_eq!(resolved(&meta).peak_nits(), 600);
        meta.mastering_max_nits = None;
        assert_eq!(resolved(&meta).peak_nits(), 1000);
        meta.max_cll_nits = Some(900);
        assert_eq!(resolved(&meta).peak_nits(), 900);
    }
}
