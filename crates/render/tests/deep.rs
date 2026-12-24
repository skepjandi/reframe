//! Projects that are calculated in more than 8 bits, and in HDR.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeSet;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::project::{AssetKind, LutColors, TableColors};
use reframe_core::text::TextContent;
use reframe_core::{ColorBlending, ColorPrecision, ColorRange, ColorSettings, Operation, apply};
use reframe_frame::hdr::{HDR_WHITE_NITS, hlg_from_light};
use reframe_frame::{Bright, Frame, HalfSample, Picture, PictureKind, PictureSample, Sample};
use reframe_media::{
    CancelToken, ColourTransfer, DecodeOptions, RateControl, VideoColors, VideoDecoder,
};
use reframe_render::{ExportKind, ExportRequest, Preset, export, kind_of};

const HIGH: ColorSettings = ColorSettings {
    range: ColorRange::Normal,
    precision: ColorPrecision::High,
    blending: ColorBlending::Classic,
};
const LIGHT: ColorSettings = ColorSettings {
    blending: ColorBlending::Light,
    ..HIGH
};
const HDR: ColorSettings = ColorSettings {
    range: ColorRange::Hdr,
    ..HIGH
};

fn hdr_fixture(fx: &mut Fixture, name: &str) -> reframe_core::project::Id {
    let from = format!(
        "{}/../media/tests/fixtures/hdr/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::copy(from, fx.media(name)).unwrap();
    fx.asset(AssetKind::Video, name)
}

fn picture(fx: &Fixture) -> Picture {
    fx.renderer().render_picture(&fx.project, at(0)).unwrap()
}

fn shown(fx: &Fixture) -> Frame {
    fx.renderer().render_frame(&fx.project, at(0)).unwrap()
}

/// A video, a turned and half transparent picture over it, and a title.
fn composed() -> Fixture {
    let mut fx = Fixture::new();
    let video = fx.video("a.mkv", 6);
    fx.main_clip(video, 0, 6, 0);
    let track = fx.overlay_track();
    let photo = fx.image("b.png", &marked_frame(40, 30, 7));
    let clip = fx.clip(track, ClipKind::Media { asset: photo }, 0, 6, 0);
    let clip = fx.clip_mut(clip);
    clip.opacity = 0.6;
    clip.transform.rotation = 12.0;
    clip.transform.scale_x = 0.7;
    clip.transform.scale_y = 0.7;
    let track = fx.overlay_track();
    let title = Box::new(TextContent::new("Hi"));
    fx.clip(track, ClipKind::Text(title), 0, 6, 0);
    fx.check();
    fx
}

#[test]
fn the_colour_setting_chooses_the_kind_of_picture() {
    let mut fx = composed();
    for (color, kind) in [
        (ColorSettings::default(), PictureKind::Normal),
        (HIGH, PictureKind::Deep),
        (LIGHT, PictureKind::Deep),
        (HDR, PictureKind::Hdr),
    ] {
        fx.project.canvas.color = color;
        assert_eq!(kind_of(&color), kind);
        assert_eq!(picture(&fx).kind(), kind);
    }
}

#[test]
fn high_precision_looks_the_same() {
    let mut fx = composed();
    let normal = shown(&fx);
    fx.project.canvas.color = HIGH;
    let high = shown(&fx);
    for (at, (a, b)) in normal.data().iter().zip(high.data()).enumerate() {
        assert!(a.abs_diff(*b) <= 2, "sample {at}: {a} and {b}");
    }
}

#[test]
fn a_ten_bit_gradient_keeps_its_levels() {
    let mut fx = Fixture::sized(1024, 16);
    let video = hdr_fixture(&mut fx, "gradient-bt709-10bit.mkv");
    fx.main_clip(video, 0, 2, 0);
    let levels = |fx: &Fixture| -> BTreeSet<u32> {
        let row = |data: Vec<f32>| {
            data.into_iter()
                .step_by(4)
                .take(1024)
                .map(f32::to_bits)
                .collect()
        };
        match picture(fx) {
            Picture::Normal(p) => row(p.data().iter().map(|v| v.unit()).collect()),
            Picture::Deep(p) => row(p.data().iter().map(|v| v.half().to_f32()).collect()),
            Picture::Hdr(p) => row(p.data().iter().map(|v| v.half().to_f32()).collect()),
        }
    };
    assert!(levels(&fx).len() <= 256);
    for color in [HIGH, LIGHT, HDR] {
        fx.project.canvas.color = color;
        assert_eq!(levels(&fx).len(), 1024, "{color:?}");
    }
}

#[test]
fn hdr_projects_keep_highlights_and_show_them_on_normal_screens() {
    let mut fx = Fixture::sized(60, 60);
    let video = hdr_fixture(&mut fx, "hlg-bt2020-10bit.mkv");
    fx.main_clip(video, 0, 2, 0);
    fx.project.canvas.color = HDR;
    let picture = picture(&fx);
    let picture = Bright::of(&picture).unwrap();
    let nits = |x| picture.pixel(x, 30).unwrap()[1].to_linear() * HDR_WHITE_NITS;
    assert!((nits(45) - 203.0).abs() < 5.0, "HLG 75%: {}", nits(45));
    assert!((nits(55) - 1000.0).abs() < 25.0, "HLG 100%: {}", nits(55));
    let normal = shown(&fx);
    assert_eq!(normal, picture.to_normal().unwrap());
    let [grey, white] = [45, 55].map(|x| normal.pixel(x, 30).unwrap()[1]);
    assert!(grey > 200 && white > grey, "{grey} and {white}");
}

#[test]
fn text_and_photos_have_reference_white_in_hdr() {
    let mut fx = Fixture::new();
    let photo = fx.image("w.png", &Frame::filled(W, H, [255; 4]).unwrap());
    fx.main_clip(photo, 0, 2, 0);
    fx.project.canvas.color = HDR;
    let picture = picture(&fx);
    let white = Bright::of(&picture).unwrap().pixel(30, 20).unwrap();
    for sample in white {
        assert!((sample.unit() - 1.0).abs() < 0.002, "{white:?}");
    }
}

#[test]
fn light_changes_how_transparency_mixes() {
    let mut fx = Fixture::new();
    let photo = fx.image("w.png", &Frame::filled(W, H, [255; 4]).unwrap());
    let clip = fx.main_clip(photo, 0, 2, 0);
    fx.clip_mut(clip).opacity = 0.5;
    let grey = |fx: &Fixture| px(&shown(fx), 30, 20)[0];
    fx.project.canvas.color = HIGH;
    assert!(grey(&fx).abs_diff(128) <= 1, "{}", grey(&fx));
    fx.project.canvas.color = LIGHT;
    assert!(grey(&fx).abs_diff(188) <= 1, "{}", grey(&fx));
}

#[test]
fn switching_hdr_off_again_gives_the_first_picture() {
    let mut fx = composed();
    let renderer = fx.renderer();
    let before = renderer.render_frame(&fx.project, at(1)).unwrap();
    fx.project.canvas.color = HDR;
    renderer.render_frame(&fx.project, at(1)).unwrap();
    fx.project.canvas.color = ColorSettings::default();
    assert_eq!(renderer.render_frame(&fx.project, at(1)).unwrap(), before);
}

#[test]
fn a_lut_is_used_in_the_colours_it_states() {
    let mut fx = Fixture::new();
    let video = hdr_fixture(&mut fx, "hlg-bt2020-10bit.mkv");
    let clip = fx.main_clip(video, 0, 6, 0);
    let same = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    std::fs::write(fx.media("same.cube"), same).unwrap();
    let lut = fx.asset(AssetKind::Lut, "same.cube");
    fx.project.canvas.color.range = ColorRange::Hdr;
    let nits = |fx: &Fixture| match picture(fx) {
        Picture::Hdr(picture) => picture.pixel(55, 30).unwrap()[0].to_linear() * HDR_WHITE_NITS,
        other => panic!("{:?}", other.kind()),
    };
    let without = nits(&fx);
    fx.clip_mut(clip).lut = Some(lut);
    let mut state = |input, output| {
        let colors = LutColors { input, output };
        let op = Operation::SetLutColors { asset: lut, colors };
        apply(&mut fx.project, op).unwrap();
        nits(&fx)
    };
    let hlg = state(TableColors::Hlg, TableColors::Hlg);
    assert!((hlg - without).abs() < 0.02 * without, "{without} {hlg}");
    let normal = state(TableColors::Hlg, TableColors::Normal);
    assert!((normal - HDR_WHITE_NITS).abs() < 4.0, "{normal}");
}

#[test]
fn an_hlg_clip_goes_through_an_export_as_it_was() {
    let mut fx = Fixture::new();
    let video = hdr_fixture(&mut fx, "hlg-bt2020-10bit.mkv");
    fx.main_clip(video, 0, 2, 0);
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("out.webm");
    let mut request = ExportRequest::from_preset(Preset::WebmVp9, &file);
    let ExportKind::Video(settings) = &mut request.kind else {
        panic!("a video preset");
    };
    settings.colors = VideoColors::Hlg;
    settings.rate_control = RateControl::Crf(4);
    let run = |fx: &Fixture| {
        let cancel = CancelToken::new();
        export(fx.root(), &fx.project, &request, &mut |_| {}, &cancel)
    };
    assert!(run(&fx).is_err(), "a normal project has no HDR to write");
    assert!(!file.exists());
    fx.project.canvas.color.range = ColorRange::Hdr;
    run(&fx).unwrap();
    let info = reframe_media::probe(&file).unwrap().video.unwrap();
    assert_eq!(info.bit_depth, 10);
    assert_eq!(info.colour.transfer, ColourTransfer::Hlg);
    let read = |path: &std::path::Path| {
        let mut decoder = VideoDecoder::open(path, DecodeOptions::default()).unwrap();
        decoder.picture_at::<Bright>(at(0)).unwrap()
    };
    let (source, exported) = (read(&fx.media("hlg-bt2020-10bit.mkv")), read(&file));
    // The clip has 60 pixels a side; the canvas is larger and shows it in the middle.
    let scale = f64::from(exported.height()) / f64::from(source.height());
    let left = (f64::from(exported.width()) - 60.0 * scale) / 2.0;
    for x in [25u32, 35, 45, 55] {
        let to = (left + (f64::from(x) + 0.5) * scale) as u32;
        let a = source.pixel(x, 30).unwrap().map(Sample::to_linear);
        let b = exported
            .pixel(to, exported.height() / 2)
            .unwrap()
            .map(Sample::to_linear);
        let signal = |px: [f32; 4]| hlg_from_light([px[0], px[1], px[2]]);
        for (a, b) in signal(a).into_iter().zip(signal(b)) {
            assert!((a - b).abs() < 0.02, "at {x}: {a} {b}");
        }
    }
}
