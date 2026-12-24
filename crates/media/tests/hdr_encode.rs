//! Files with more than 8 bits: what is written comes back, with the right labels.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::sync::Arc;

use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::{Bright, Fine, HdrFrame, Picture, Raster, Sample, hdr};
use reframe_media::*;

const SIDE: u32 = 128;
/// Linear BT.2020, 1.0 is 203 nits: black, dark grey, white of text, 1,000 nits, and two colours.
const LIGHT: [[f32; 3]; 6] = [
    [0.0, 0.0, 0.0],
    [0.05, 0.05, 0.05],
    [1.0, 1.0, 1.0],
    [4.926, 4.926, 4.926],
    [1.2, 0.3, 0.1],
    [0.1, 0.5, 2.0],
];
const BAND: u32 = 20;

fn bands<S: Sample>(colour: impl Fn(usize) -> [S; 3]) -> Raster<S> {
    let mut data = Vec::new();
    for _ in 0..SIDE {
        for x in 0..SIDE {
            let [r, g, b] = colour(((x / BAND) as usize).min(LIGHT.len() - 1));
            data.extend([r, g, b, S::FULL]);
        }
    }
    Raster::from_rgba(SIDE, SIDE, data).unwrap()
}

fn hdr_picture() -> Picture {
    let picture: HdrFrame = bands(|band| LIGHT[band].map(Bright::from_linear));
    Picture::Hdr(Arc::new(picture))
}

fn settings(codec: VideoCodec, container: Container, colors: VideoColors) -> ExportSettings {
    let mut settings = ExportSettings::new(SIDE, SIDE, FrameRate::FPS_30, codec, container);
    settings.colors = colors;
    settings.rate_control = RateControl::Crf(4);
    settings.hardware = HwPolicy::Off;
    settings
}

fn write(path: &Path, settings: &ExportSettings, picture: &Picture) {
    let mut encoder = Encoder::create(path, settings).unwrap();
    for index in 0..3 {
        encoder.push_picture(picture, index).unwrap();
    }
    encoder.finish().unwrap();
}

fn decoded<S: DecodeSample>(path: &Path) -> Arc<Raster<S>> {
    let options = DecodeOptions::default();
    let mut decoder = VideoDecoder::open(path, options).unwrap();
    decoder.picture_at::<S>(Ticks::ZERO).unwrap().into()
}

/// Brightness as the eye counts it: a step of 0.01 in PQ is about what one can see.
fn assert_same_light(picture: &HdrFrame, tolerance: f32, what: &str) {
    for (band, light) in LIGHT.iter().enumerate() {
        let [r, g, b, _] = picture
            .pixel(band as u32 * BAND + BAND / 2, SIDE / 2)
            .unwrap();
        let got = hdr::pq_from_light([r.to_linear(), g.to_linear(), b.to_linear()]);
        for (got, expected) in got.into_iter().zip(hdr::pq_from_light(*light)) {
            assert!(
                (got - expected).abs() <= tolerance,
                "{what}, band {band}: {got} instead of {expected}"
            );
        }
    }
}

const SOFTWARE: [(VideoCodec, Container, &str); 4] = [
    (VideoCodec::Ffv1, Container::Mkv, "mkv"),
    (VideoCodec::Vp9, Container::Webm, "webm"),
    (VideoCodec::Av1, Container::Mp4, "mp4"),
    (VideoCodec::Vp9, Container::Mp4, "mp4"),
];

fn check_file(path: &Path, colors: VideoColors, codec: VideoCodec, what: &str) {
    let info = probe(path).unwrap().video.unwrap();
    let transfer = match colors {
        VideoColors::Hlg => ColourTransfer::Hlg,
        _ => ColourTransfer::Pq,
    };
    assert_eq!(info.colour.transfer, transfer, "{what}");
    assert_eq!(info.colour.primaries, ColourPrimaries::Bt2020, "{what}");
    let bits = if codec == VideoCodec::Ffv1 { 12 } else { 10 };
    assert_eq!(info.bit_depth, bits, "{what}");
    assert_same_light(&decoded::<Bright>(path), 0.012, what);
}

#[test]
fn hdr_comes_back_with_its_labels() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, container, ending) in SOFTWARE {
        for colors in [VideoColors::Hlg, VideoColors::Pq] {
            let what = format!("{codec:?} in {ending} as {}", colors.name());
            let path = dir
                .path()
                .join(format!("{codec:?}-{}.{ending}", colors.name()));
            write(&path, &settings(codec, container, colors), &hdr_picture());
            check_file(&path, colors, codec, &what);
        }
    }
}

#[test]
fn mp4_says_how_bright_it_gets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bright.mp4");
    let av1 = |colors| settings(VideoCodec::Av1, Container::Mp4, colors);
    write(&path, &av1(VideoColors::Pq), &hdr_picture());
    let colour = probe(&path).unwrap().video.unwrap().colour;
    assert!(
        colour.max_cll_nits.unwrap().abs_diff(1000) <= 3,
        "{colour:?}"
    );
    assert_eq!(colour.mastering_max_nits, Some(1000));
    // HLG has no absolute brightness.
    write(&path, &av1(VideoColors::Hlg), &hdr_picture());
    let colour = probe(&path).unwrap().video.unwrap().colour;
    assert_eq!(colour.max_cll_nits, None);
}

#[test]
fn ten_bits_keep_more_levels_than_eight() {
    let dir = tempfile::tempdir().unwrap();
    let ramp = |x: u32| Fine::from_unit(0.3 + 0.1 * x as f32 / SIDE as f32);
    let mut data = Vec::new();
    for _ in 0..SIDE {
        for x in 0..SIDE {
            data.extend([ramp(x), ramp(x), ramp(x), Fine::FULL]);
        }
    }
    let picture = Picture::Deep(Arc::new(Raster::from_rgba(SIDE, SIDE, data).unwrap()));
    let levels = |colors| {
        let path = dir.path().join("ramp.mkv");
        write(
            &path,
            &settings(VideoCodec::Ffv1, Container::Mkv, colors),
            &picture,
        );
        let decoded = decoded::<Fine>(&path);
        let row = decoded.data()[..decoded.row_len()].as_chunks::<4>().0;
        let mut levels: Vec<_> = row.iter().map(|px| px[1].unit().to_bits()).collect();
        levels.dedup();
        levels.len()
    };
    let (normal, deep) = (levels(VideoColors::Normal), levels(VideoColors::Deep));
    assert!(normal < 30 && deep > 100, "{normal} {deep}");
}

#[test]
fn eight_bit_formats_refuse_hdr_before_a_file_exists() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("no.mp4");
    let h264 = settings(VideoCodec::H264, Container::Mp4, VideoColors::Hlg);
    assert!(matches!(
        check_encoder(&h264),
        Err(MediaError::InvalidSettings(_))
    ));
    assert!(Encoder::create(&path, &h264).is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let av1 = settings(VideoCodec::Av1, Container::Mp4, VideoColors::Hlg);
    assert_eq!(check_encoder(&av1).unwrap(), "libaom-av1");
    // Without hardware there is no HEVC.
    let hevc = settings(VideoCodec::Hevc, Container::Mp4, VideoColors::Hlg);
    assert!(check_encoder(&hevc).is_err());
}

#[test]
#[ignore = "needs a hardware HEVC encoder"]
fn hardware_hevc_writes_ten_bits() {
    let dir = tempfile::tempdir().unwrap();
    for colors in [VideoColors::Hlg, VideoColors::Pq] {
        let path = dir.path().join(format!("{}.mp4", colors.name()));
        let mut settings = settings(VideoCodec::Hevc, Container::Mp4, colors);
        settings.hardware = HwPolicy::Required;
        write(&path, &settings, &hdr_picture());
        check_file(&path, colors, VideoCodec::Hevc, "hardware HEVC");
    }
}
