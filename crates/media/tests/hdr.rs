#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use reframe_core::time::Ticks;
use reframe_frame::{Bright, Fine, Sample, hdr};
use reframe_media::*;
use std::path::PathBuf;

const SDR: &str = "bt709-sdr-8bit.mkv";
const HLG: &str = "hlg-bt2020-10bit.mkv";
const PQ: &str = "pq-bt2020-10bit.mkv";
const P3: &str = "p3-srgb-10bit.mkv";
const LABELLED: &str = "hlg-labelled-bt709-10bit.mkv";

const BAND_CENTRES: [u32; 6] = [5, 15, 25, 35, 45, 55];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/hdr")
        .join(name)
}

fn decoder(name: &str, mode: HdrToSdr) -> VideoDecoder {
    let options = DecodeOptions {
        hdr_to_sdr: mode,
        ..DecodeOptions::default()
    };
    VideoDecoder::open(fixture(name), options).unwrap()
}

fn first_frame(name: &str, mode: HdrToSdr) -> reframe_frame::Frame {
    decoder(name, mode).frame_at(Ticks::ZERO).unwrap()
}

fn bands(name: &str, mode: HdrToSdr) -> Vec<[u8; 3]> {
    let frame = first_frame(name, mode);
    BAND_CENTRES
        .iter()
        .map(|&x| {
            let [r, g, b, _] = frame.pixel(x, 30).unwrap();
            [r, g, b]
        })
        .collect()
}

fn assert_near(actual: u8, expected: u8, tolerance: u8, what: &str) {
    assert!(
        actual.abs_diff(expected) <= tolerance,
        "{what}: got {actual}, expected {expected} +/- {tolerance}"
    );
}

fn assert_neutral(rgb: [u8; 3], what: &str) {
    let [r, g, b] = rgb;
    assert!(
        r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1,
        "{what} is not neutral: {rgb:?}"
    );
}

fn assert_dominant(rgb: [u8; 3], channel: usize, what: &str) {
    for (index, value) in rgb.iter().enumerate() {
        if index == channel {
            assert!(
                *value >= 250,
                "{what}: dominant channel {value} < 250 in {rgb:?}"
            );
        } else {
            assert!(*value <= 8, "{what}: stray channel {value} > 8 in {rgb:?}");
        }
    }
}

#[test]
fn probe_reports_each_clips_colour_labels() {
    let colour = |name: &str| decoder(name, HdrToSdr::Automatic).info().colour;

    let sdr = colour(SDR);
    assert_eq!(sdr.primaries, ColourPrimaries::Bt709);
    assert_eq!(sdr.transfer, ColourTransfer::Bt709);
    assert_eq!(sdr.matrix, ColourMatrix::Bt709);
    assert_eq!(sdr.range, ColourRange::Limited);
    assert!(!sdr.is_hdr());

    let hlg = colour(HLG);
    assert_eq!(hlg.primaries, ColourPrimaries::Bt2020);
    assert_eq!(hlg.transfer, ColourTransfer::Hlg);
    assert_eq!(hlg.matrix, ColourMatrix::Bt2020Ncl);
    assert!(hlg.is_hdr());

    let pq = colour(PQ);
    assert_eq!(pq.transfer, ColourTransfer::Pq);
    assert_eq!(pq.primaries, ColourPrimaries::Bt2020);
    assert!(pq.is_hdr());

    let p3 = colour(P3);
    assert_eq!(p3.primaries, ColourPrimaries::DisplayP3);
    assert_eq!(p3.transfer, ColourTransfer::Srgb);
    assert!(!p3.is_hdr());

    let labelled = colour(LABELLED);
    assert_eq!(labelled.transfer, ColourTransfer::Bt709);
    assert_eq!(labelled.primaries, ColourPrimaries::Bt2020);
}

#[test]
fn bt709_sdr_is_byte_identical_under_both_modes() {
    let automatic = first_frame(SDR, HdrToSdr::Automatic);
    let off = first_frame(SDR, HdrToSdr::Off);
    assert_eq!(automatic.data(), off.data());
    assert_eq!(bands(SDR, HdrToSdr::Automatic)[0], [255, 1, 0]);
}

#[test]
fn hlg_greys_follow_the_bt2100_curve() {
    let rows = bands(HLG, HdrToSdr::Automatic);
    assert_dominant(rows[0], 0, "HLG red");
    assert_dominant(rows[1], 1, "HLG green");
    assert_dominant(rows[2], 2, "HLG blue");
    assert_neutral(rows[3], "HLG grey 0.5");
    assert_neutral(rows[4], "HLG grey 0.75");
    assert_near(rows[3][0], 98, 2, "HLG grey 0.5");
    assert_near(rows[4][0], 154, 2, "HLG grey 0.75");
    assert_near(rows[5][0], 254, 6, "HLG white");
    assert!(rows[3][0] < rows[4][0] && rows[4][0] < rows[5][0]);
}

#[test]
fn pq_greys_roll_off_and_stay_neutral() {
    let rows = bands(PQ, HdrToSdr::Automatic);
    assert_dominant(rows[0], 0, "PQ red");
    assert_dominant(rows[2], 2, "PQ blue");
    assert_neutral(rows[3], "PQ grey 0.5");
    assert_near(rows[3][0], 213, 2, "PQ grey 0.5");
    assert!(rows[3][0] < rows[4][0] && rows[4][0] <= rows[5][0]);
    assert_near(rows[5][0], 255, 6, "PQ white");
}

#[test]
fn wide_gamut_sdr_keeps_its_transfer_and_neutral_greys() {
    let rows = bands(P3, HdrToSdr::Automatic);
    assert_dominant(rows[0], 0, "P3 red");
    assert_neutral(rows[3], "P3 grey 0.5");
    assert_near(rows[3][0], 127, 2, "P3 grey 0.5");
    assert_near(rows[5][0], 254, 6, "P3 white");
}

#[test]
fn off_leaves_hdr_clips_on_the_legacy_path() {
    for name in [HLG, PQ] {
        let automatic = bands(name, HdrToSdr::Automatic);
        let off = bands(name, HdrToSdr::Off);
        assert_ne!(
            automatic[3], off[3],
            "{name} grey 0.5 must differ under Off"
        );
    }
}

#[test]
fn wrong_label_follows_the_declared_transfer() {
    let rows = bands(LABELLED, HdrToSdr::Automatic);
    assert_dominant(rows[0], 0, "labelled red");
    assert_neutral(rows[3], "labelled grey 0.5");

    let bt709_eotf = |v: f64| {
        if v < 0.081 {
            v / 4.5
        } else {
            ((v + 0.099) / 1.099).powf(1.0 / 0.45)
        }
    };
    let srgb_oetf = |l: f64| {
        if l <= 0.003_130_8 {
            12.92 * l
        } else {
            1.055 * l.powf(1.0 / 2.4) - 0.055
        }
    };
    let expected = (srgb_oetf(bt709_eotf(0.5)) * 255.0).round() as u8;
    assert_near(rows[3][0], expected, 2, "labelled grey 0.5");
}

#[test]
fn colour_mode_is_part_of_the_decode_result() {
    let automatic = bands(HLG, HdrToSdr::Automatic);
    let off = bands(HLG, HdrToSdr::Off);
    assert_ne!(automatic, off);
}

/// Eight patches stored the way an iPhone stores HDR video (HEVC Main 10, HLG, BT.2020), and what
/// Apple's own converter (`avconvert --preset Preset1920x1080`, macOS 27.2) makes of them.
const IPHONE: &str = "iphone-hlg-patches.mov";
const APPLE: [(&str, [u8; 3]); 8] = [
    ("grey 25%", [55, 55, 55]),
    ("grey 50%", [98, 98, 98]),
    ("grey 75%", [154, 154, 154]),
    ("grey 100%", [254, 254, 254]),
    ("skin", [152, 98, 86]),
    ("foliage", [64, 102, 50]),
    ("denim", [50, 63, 94]),
    ("bark", [161, 152, 141]),
];

fn iphone_patches(hardware: HwPolicy) -> Result<Vec<[u8; 3]>> {
    let options = DecodeOptions {
        hardware,
        ..DecodeOptions::default()
    };
    let frame = VideoDecoder::open(fixture(IPHONE), options)?.frame_at(Ticks::ZERO)?;
    Ok((0..8)
        .map(|patch| {
            let [r, g, b, _] = frame.pixel(patch * 240 + 120, 540).unwrap();
            [r, g, b]
        })
        .collect())
}

fn assert_matches_apple(patches: &[[u8; 3]], decoder: &str) {
    for (got, (name, apple)) in patches.iter().zip(APPLE) {
        let tolerance = if name.starts_with("grey") { 2 } else { 6 };
        for (channel, expected) in got.iter().zip(apple) {
            let what = format!("{decoder}, {name}: {got:?} against {apple:?}");
            assert_near(*channel, expected, tolerance, &what);
        }
    }
}

#[test]
fn iphone_video_looks_the_way_apple_shows_it() {
    assert_matches_apple(&iphone_patches(HwPolicy::Off).unwrap(), "software");
}

#[test]
fn hardware_decoding_gives_the_same_colours() {
    match iphone_patches(HwPolicy::Required) {
        Ok(patches) => assert_matches_apple(&patches, "hardware"),
        Err(MediaError::HardwareUnavailable { .. }) => eprintln!("no hardware decoder here"),
        Err(error) => panic!("{error}"),
    }
}

fn picture<S: DecodeSample>(name: &str) -> reframe_frame::Raster<S> {
    let mut decoder = decoder(name, HdrToSdr::Automatic);
    decoder.picture_at(Ticks::ZERO).unwrap()
}

/// The nits of the middle of each band in an HDR project.
fn nits(name: &str) -> Vec<[f32; 3]> {
    let picture = picture::<Bright>(name);
    let band = |&x: &u32| {
        let [r, g, b, _] = picture.pixel(x, 30).unwrap();
        [r, g, b].map(|sample| sample.to_linear() * reframe_frame::hdr::HDR_WHITE_NITS)
    };
    BAND_CENTRES.iter().map(band).collect()
}

fn assert_nits(actual: [f32; 3], expected: f32, what: &str) {
    for value in actual {
        assert!(
            (value - expected).abs() <= expected * 0.02,
            "{what}: {actual:?} nits, expected {expected}"
        );
    }
}

#[test]
fn deep_pictures_show_the_same_as_bytes() {
    for name in [SDR, HLG, PQ, P3, LABELLED] {
        let normal = first_frame(name, HdrToSdr::Automatic);
        let deep = picture::<Fine>(name);
        for &x in &BAND_CENTRES {
            let (normal, deep) = (normal.pixel(x, 30).unwrap(), deep.pixel(x, 30).unwrap());
            for (byte, fine) in normal.iter().zip(deep) {
                let difference = (byte.level() - fine.level()).abs();
                // HDR shown as normal reaches both through the same coarse table.
                let limit = if name == SDR { 0.6 } else { 1.0 };
                assert!(difference <= limit, "{name} at {x}: {normal:?}, {deep:?}");
            }
        }
    }
}

#[test]
fn hdr_projects_get_the_brightness_the_standards_give() {
    // BT.2408: on a 1,000-nit screen 75% HLG is the 203 nits of a white sheet, 100% the peak.
    let hlg = nits(HLG);
    assert_nits(hlg[4], 203.0, "HLG 75%");
    assert_nits(hlg[5], 1000.0, "HLG 100%");
    // ST 2084: half the signal is 92 nits, three quarters 983.
    let pq = nits(PQ);
    assert_nits(pq[3], 92.2, "PQ 50%");
    assert_nits(pq[4], 983.0, "PQ 75%");
}

#[test]
fn normal_video_has_the_white_of_text_in_hdr_projects() {
    for name in [SDR, P3] {
        assert_nits(nits(name)[5], 203.0, name);
    }
}

#[test]
fn a_held_picture_is_not_given_out_as_another_kind() {
    let mut decoder = decoder(HLG, HdrToSdr::Automatic);
    let normal = decoder.frame_at(Ticks::ZERO).unwrap();
    let hdr = decoder.picture_at::<Bright>(Ticks::ZERO).unwrap();
    assert!(hdr.pixel(55, 30).unwrap()[0].unit() > 1.5);
    assert_eq!(decoder.frame_at(Ticks::ZERO).unwrap(), normal);
}

/// What the fixtures were made from, by band; see `generate.py`.
const PATCHES: [[f32; 3]; 6] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.5, 0.5, 0.5],
    [0.75, 0.75, 0.75],
    [1.0, 1.0, 1.0],
];

#[test]
fn every_kind_of_video_comes_back_from_an_hdr_project() {
    type Back = fn([f32; 3]) -> [f32; 3];
    let p3: Back =
        |light| solve(&hdr::DISPLAY_P3_TO_BT2020, light).map(|v| Bright::from_linear(v).unit());
    let normal: Back =
        |light| hdr::convert(&hdr::BT2020_TO_BT709, light).map(|v| Bright::from_linear(v).unit());
    // The purest red of P3 is just outside BT.2020: it needs -0.0012 of blue light, which becomes 0.
    let cases: [(&str, Back, f32); 4] = [
        (HLG, hdr::hlg_from_light, 0.012),
        (PQ, hdr::pq_from_light, 0.012),
        (P3, p3, 0.02),
        (SDR, normal, 0.012),
    ];
    for (name, back, tolerance) in cases {
        let picture = picture::<Bright>(name);
        for (x, patch) in BAND_CENTRES.into_iter().zip(PATCHES) {
            let [r, g, b, _] = picture.pixel(x, 30).unwrap();
            let signal = back([r.to_linear(), g.to_linear(), b.to_linear()]);
            for (got, expected) in signal.into_iter().zip(patch) {
                assert!(
                    (got - expected).abs() < tolerance,
                    "{name} at {x}: {signal:?}, expected {patch:?}"
                );
            }
        }
    }
}

/// Cramer's rule: `x` in `matrix * x = result`.
fn solve(matrix: &hdr::Matrix, result: [f32; 3]) -> [f32; 3] {
    let determinant = |m: &hdr::Matrix| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let whole = determinant(matrix);
    std::array::from_fn(|column| {
        let mut replaced = *matrix;
        for (row, value) in replaced.iter_mut().zip(result) {
            row[column] = value;
        }
        determinant(&replaced) / whole
    })
}
