#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! The frame graph, one analytically known picture at a time.

mod common;

use std::collections::BTreeMap;

use common::*;
use reframe_core::Rgba;
use reframe_core::camera;
use reframe_core::canvas::Background as CanvasBackground;
use reframe_core::clip::ClipKind;
use reframe_core::effects::EffectInstance;
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::project::{AssetKind, Timeline};
use reframe_core::property::PropertyPath;
use reframe_core::rational::Rational;
use reframe_core::speed::Speed;
use reframe_core::text::TextContent;
use reframe_core::time::Ticks;
use reframe_core::visual::{BlendMode, ChromaKey, Filter, Mask, MaskShape, Transition};
use reframe_media::{DecodeOptions, HdrToSdr, HwPolicy, VideoDecoder};
use reframe_render::{RenderError, RenderOptions, Renderer};

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn decoder(fx: &Fixture, name: &str) -> VideoDecoder {
    VideoDecoder::open(
        fx.media(name),
        DecodeOptions {
            max_dimension: None,
            hardware: HwPolicy::Off,
            ..DecodeOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn caption_keywords_render_in_highlight_color_only_while_cue_is_active() {
    let mut fx = Fixture::sized(320, 180);
    let mut cue = reframe_core::caption::Cue::new(Ticks::ZERO, at(10), "hello world");
    cue.id = fx.project.alloc_id();
    cue.style = Some(reframe_core::caption::CaptionStyle {
        highlight_color: Some(Rgba {
            r: 255,
            g: 220,
            b: 0,
            a: 255,
        }),
        highlight_words: vec!["world".to_owned()],
        ..Default::default()
    });
    fx.project.captions.cues.push(cue);
    fx.check();
    let frame = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert!(
        frame
            .data()
            .chunks_exact(4)
            .any(|p| p[0] > p[1] && p[1] > p[2])
    );
    assert!(
        frame
            .data()
            .chunks_exact(4)
            .any(|p| p == [255, 255, 255, 255])
    );
    let after = fx.renderer().render_frame(&fx.project, at(11)).unwrap();
    assert!(after.data().chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
}

#[test]
fn bilingual_caption_lanes_render_both_texts_in_stacked_bands() {
    let mut fx = Fixture::sized(320, 180);
    let mut primary = reframe_core::caption::Cue::new(Ticks::ZERO, at(10), "Primary");
    primary.id = fx.project.alloc_id();
    primary.style = Some(reframe_core::caption::CaptionStyle {
        size: 24.0,
        color: Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
        ..Default::default()
    });
    let mut secondary = reframe_core::caption::Cue::new(Ticks::ZERO, at(10), "Second language");
    secondary.id = fx.project.alloc_id();
    secondary.lane = 1;
    secondary.style = Some(reframe_core::caption::CaptionStyle {
        size: 24.0,
        color: Rgba {
            r: 160,
            g: 210,
            b: 255,
            a: 255,
        },
        ..Default::default()
    });
    fx.project.captions.cues.extend([primary, secondary]);
    fx.project.captions.sort();
    fx.check();

    let frame = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    let (mut primary_y, mut secondary_y) = (Vec::new(), Vec::new());
    for (i, px) in frame.data().chunks_exact(4).enumerate() {
        let y = i as u32 / frame.width();
        if px[0] > 245 && px[1] > 245 && px[2] > 245 {
            primary_y.push(y);
        }
        if px[2] > px[1].saturating_add(15) && px[1] > px[0].saturating_add(15) {
            secondary_y.push(y);
        }
    }
    assert!(!primary_y.is_empty(), "the primary text was not rendered");
    assert!(
        !secondary_y.is_empty(),
        "the second-language text was not rendered"
    );
    assert!(
        *secondary_y.iter().max().unwrap() < *primary_y.iter().min().unwrap(),
        "the second-language lane must appear above the primary lane"
    );
}
/// A flicker removal whose measurement holds `gains`, one per frame from the start of the video.
fn measured_light(fx: &Fixture, gains: &[f64]) -> reframe_core::Deflicker {
    use reframe_core::analysis::{self, AnalysisKey, Brightness, Method};
    let key = AnalysisKey {
        method: Method::Deflicker,
        version: 1,
        content: 7,
        from: Ticks::ZERO,
        to: at(gains.len() as i64),
        step: at(1),
    };
    let gains = gains.to_vec();
    analysis::store(fx.root(), &key, &Brightness { gains }).unwrap();
    reframe_core::Deflicker {
        analysis: Some(key),
    }
}

#[test]
fn deflicker_gains_are_applied_per_project_frame() {
    let mut fx = Fixture::new();
    let asset = fx.video_with("gain.mkv", W, H, 2, |_| {
        Frame::filled(W, H, [100, 80, 60, 255]).unwrap()
    });
    let clip = fx.main_clip(asset, 0, 2, 0);
    fx.project.timeline.main.clips[0].deflicker = Some(measured_light(&fx, &[0.5, 1.0]));
    fx.check();
    let renderer = fx.renderer();
    let first = renderer.render_frame(&fx.project, at(0)).unwrap();
    let second = renderer.render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(px(&first, 32, 24), [50, 40, 30, 255]);
    assert_eq!(px(&second, 32, 24), [100, 80, 60, 255]);
    assert_eq!(fx.project.timeline.main.clips[0].id, clip);
}

#[test]
fn deflicker_follows_the_source_frame_a_trimmed_or_reversed_clip_shows() {
    let mut fx = Fixture::new();
    let asset = fx.video_with("keyed.mkv", W, H, 6, |_| {
        Frame::filled(W, H, [100, 80, 60, 255]).unwrap()
    });
    let gains = [0.5, 1.0, 0.25, 0.75, 0.5, 1.0];
    let clip = fx.main_clip(asset, 0, 4, 2);
    fx.clip_mut(clip).deflicker = Some(measured_light(&fx, &gains));
    fx.check();
    let renderer = fx.renderer();
    for (n, want) in [(0, 25), (1, 75), (2, 50), (3, 100)] {
        let f = renderer.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(px(&f, 32, 24)[0], want, "trimmed clip at {n}");
    }
    fx.clip_mut(clip).speed.reverse = true;
    for (n, want) in [(0, 100), (1, 50), (2, 75), (3, 25)] {
        let f = renderer.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(px(&f, 32, 24)[0], want, "reversed trimmed clip at {n}");
    }
}

#[test]
fn slowmo_interpolates_between_source_frames() {
    let mut fx = Fixture::new();
    let asset = fx.video_with("slowmo.mkv", W, H, 3, |index| {
        let value = 20 + index as u8 * 80;
        Frame::filled(W, H, [value, value, value, 255]).unwrap()
    });
    let clip = fx.main_clip(asset, 0, 4, 0);
    fx.project.timeline.main.clips[0].speed = Speed::constant(Rational::new(1, 2).unwrap());
    fx.project.timeline.main.clips[0].slowmo = true;
    fx.check();
    let frame = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(px(&frame, 32, 24), [60, 60, 60, 255]);
    assert_eq!(fx.project.timeline.main.clips[0].id, clip);
}

#[cfg(feature = "neural")]
#[test]
fn injected_cutout_resolver_controls_model_alpha() {
    use reframe_neural::matte::Alpha;
    use reframe_render::{CutoutResolver, RenderOptions};
    use std::sync::Arc;

    struct TransparentMatte;
    impl CutoutResolver for TransparentMatte {
        fn matte(&self, _clip: u64, frame: &Frame) -> reframe_render::Result<Alpha> {
            Ok(Alpha::new(
                frame.width(),
                frame.height(),
                vec![0; (frame.width() * frame.height()) as usize],
            )
            .unwrap())
        }
    }

    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(200, 10, 20, 255));
    let asset = fx.video_with("cutout.mkv", W, H, 1, |_| {
        Frame::filled(W, H, [10, 200, 30, 255]).unwrap()
    });
    let clip = fx.main_clip(asset, 0, 1, 0);
    fx.project.timeline.main.clips[0].cutout = true;
    fx.check();
    let renderer = Renderer::with_cutout_resolver(
        fx.root(),
        RenderOptions::exact(),
        Arc::new(TransparentMatte),
    )
    .unwrap();
    let frame = renderer.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(px(&frame, 32, 24), [200, 10, 20, 255]);
    assert_eq!(fx.project.timeline.main.clips[0].id, clip);
}

/// A project with one full-frame still colour `palette(n)` on the main track.
fn still(n: u32, frames: i64) -> (Fixture, reframe_core::Id) {
    let mut fx = Fixture::new();
    let img = fx.image("c.png", &index_frame(W, H, n));
    let clip = fx.main_clip(img, 0, frames, 0);
    (fx, clip)
}

fn keys(points: &[(i64, f64)]) -> KeyframeTrack<KeyValue> {
    KeyframeTrack::new(
        points
            .iter()
            .map(|(t, v)| Keyframe {
                time: at(*t),
                value: (*v).into(),
                interpolation: Interpolation::Linear,
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn single_clip_identity_equals_the_decoded_source() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 8);
    fx.main_clip(a, 0, 8, 0);
    fx.check();
    let r = fx.renderer();
    let mut dec = decoder(&fx, "a.mkv");
    for n in 0..8 {
        let got = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!((got.width(), got.height()), (W, H));
        assert_eq!(got, dec.frame_at(at(n)).unwrap(), "frame {n}");
        assert_eq!(index_of(px(&got, 10, 10), 8), n as u32);
        let mid = r
            .render_frame(&fx.project, Ticks(at(n).0 + tpf() / 2))
            .unwrap();
        assert_eq!(mid, got, "mid-frame shows the same picture");
    }
}

#[test]
fn empty_timeline_is_the_background() {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(10, 20, 30, 255));
    let r = fx.renderer();
    let f = r.render_frame(&fx.project, Ticks(0)).unwrap();
    assert!(f.data().chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    let later = r.render_frame(&fx.project, at(1000)).unwrap();
    assert_eq!(f, later);
}

#[test]
fn time_beyond_the_end_and_gaps_show_the_background() {
    let (fx, _) = still(3, 4);
    let r = fx.renderer();
    assert_eq!(
        px(&r.render_frame(&fx.project, at(3)).unwrap(), 5, 5),
        palette(3)
    );
    for t in [at(4), Ticks(at(4).0 + 1), at(50)] {
        assert_eq!(
            px(&r.render_frame(&fx.project, t).unwrap(), 5, 5),
            BLACK,
            "{t:?}"
        );
    }
    let last = r.render_frame(&fx.project, Ticks(at(4).0 - 1)).unwrap();
    assert_eq!(
        px(&last, 5, 5),
        palette(3),
        "the last tick still belongs to the clip"
    );
}

#[test]
fn negative_time_is_a_typed_error() {
    let (fx, _) = still(3, 4);
    let e = fx
        .renderer()
        .render_frame(&fx.project, Ticks(-1))
        .unwrap_err();
    assert!(matches!(e, RenderError::NegativeTime(-1)));
}

#[test]
fn letterboxing_shows_the_background_in_the_bars() {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(200, 0, 0, 255));
    let a = fx.video_with("wide.mkv", 64, 32, 3, |n| index_frame(64, 32, n));
    fx.main_clip(a, 0, 3, 0);
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_px(&f, 10, 2, [200, 0, 0, 255], 0, "top bar");
    assert_px(&f, 10, 45, [200, 0, 0, 255], 0, "bottom bar");
    assert_px(&f, 10, 24, palette(1), 0, "picture");
}

#[test]
fn position_flip_and_half_turn_move_the_marker_exactly() {
    let mut fx = Fixture::new();
    let img = fx.image("m.png", &marked_frame(W, H, 2));
    let c = fx.main_clip(img, 0, 4, 0);
    let r = fx.renderer();
    let base = palette(2);
    let mark = palette(3);

    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(
        (px(&f, 0, 0), px(&f, 3, 3), px(&f, 4, 4)),
        (mark, mark, base)
    );

    fx.clip_mut(c).transform.position_x = 8.0;
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(px(&f, 7, 0), BLACK, "uncovered strip");
    assert_eq!(
        (px(&f, 8, 0), px(&f, 11, 3), px(&f, 12, 3)),
        (mark, mark, base)
    );

    fx.clip_mut(c).transform.position_x = 0.0;
    fx.clip_mut(c).transform.flip_h = true;
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(
        (px(&f, 63, 0), px(&f, 60, 3), px(&f, 0, 0)),
        (mark, mark, base)
    );

    fx.clip_mut(c).transform.flip_h = false;
    fx.clip_mut(c).transform.flip_v = true;
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(
        (px(&f, 0, 47), px(&f, 3, 44), px(&f, 0, 0)),
        (mark, mark, base)
    );

    fx.clip_mut(c).transform.flip_v = false;
    fx.clip_mut(c).transform.rotation = 180.0;
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(
        (px(&f, 63, 47), px(&f, 60, 44), px(&f, 0, 0)),
        (mark, mark, base)
    );
}

#[test]
fn half_scale_centres_the_picture() {
    let mut fx = Fixture::new();
    let img = fx.image("m.png", &marked_frame(W, H, 2));
    let c = fx.main_clip(img, 0, 4, 0);
    fx.clip_mut(c).transform.scale_x = 0.5;
    fx.clip_mut(c).transform.scale_y = 0.5;
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 5, 5, BLACK, 0, "outside");
    assert_px(&f, 32, 24, palette(2), 2, "inside");
    assert_px(
        &f,
        16,
        12,
        palette(3),
        2,
        "marker is 2x2 at the picture's corner",
    );
    assert_px(&f, 17, 13, palette(3), 2, "marker");
    assert_px(&f, 20, 16, palette(2), 2, "past the marker");
    assert_px(&f, 14, 12, BLACK, 2, "left of the picture");
}

#[test]
fn crop_trims_and_refits() {
    let (mut fx, c) = still(4, 4);
    fx.clip_mut(c).transform.crop.left = 0.5;
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 10, 24, BLACK, 0, "outside the cropped picture");
    assert_px(&f, 20, 24, palette(4), 1, "inside");
    assert_px(&f, 50, 24, BLACK, 0, "right of it");
}

#[test]
fn opacity_and_blend_modes_composite_over_the_backdrop() {
    let (mut fx, c) = still(1, 4);
    let r = fx.renderer();
    fx.clip_mut(c).opacity = 0.5;
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    let p = palette(1);
    assert_px(
        &f,
        20,
        20,
        [p[0] / 2, p[1] / 2, p[2] / 2, 255],
        1,
        "50% over black",
    );

    fx.clip_mut(c).opacity = 1.0;
    fx.clip_mut(c).blend = BlendMode::Multiply;
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(128, 128, 128, 255));
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    let want = |v: u8| (f64::from(v) * 128.0 / 255.0).round() as u8;
    assert_px(
        &f,
        20,
        20,
        [want(p[0]), want(p[1]), want(p[2]), 255],
        2,
        "multiply",
    );

    fx.clip_mut(c).blend = BlendMode::Difference;
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(100, 100, 100, 255));
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    let d = |v: u8| v.abs_diff(100);
    assert_px(
        &f,
        20,
        20,
        [d(p[0]), d(p[1]), d(p[2]), 255],
        2,
        "difference",
    );
}

#[test]
fn keyframed_opacity_at_start_middle_and_end() {
    let (mut fx, c) = still(4, 10);
    fx.clip_mut(c)
        .keyframes
        .insert(PropertyPath::Opacity, keys(&[(0, 0.0), (8, 1.0)]));
    fx.check();
    let r = fx.renderer();
    let p = palette(4);
    let f0 = r.render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f0, 20, 20, BLACK, 0, "t=0 is transparent");
    let mid = r.render_frame(&fx.project, at(4)).unwrap();
    assert_px(
        &mid,
        20,
        20,
        [p[0] / 2, p[1] / 2, p[2] / 2, 255],
        1,
        "halfway",
    );
    let end = r.render_frame(&fx.project, at(8)).unwrap();
    assert_px(&end, 20, 20, p, 0, "at the last key");
    let after = r.render_frame(&fx.project, at(9)).unwrap();
    assert_px(&after, 20, 20, p, 0, "held after the last key");
}

#[test]
fn keyframed_position_moves_the_picture() {
    let mut fx = Fixture::new();
    let img = fx.image("m.png", &marked_frame(W, H, 2));
    let c = fx.main_clip(img, 0, 10, 0);
    fx.clip_mut(c)
        .keyframes
        .insert(PropertyPath::PositionX, keys(&[(0, 0.0), (8, 16.0)]));
    let r = fx.renderer();
    let f = r.render_frame(&fx.project, at(4)).unwrap();
    assert_eq!(px(&f, 8, 0), palette(3), "halfway: shifted by 8");
    assert_eq!(px(&f, 7, 0), BLACK);
    let f = r.render_frame(&fx.project, at(8)).unwrap();
    assert_eq!(px(&f, 16, 0), palette(3));
}

#[test]
fn camera_presets_move_and_zoom_the_picture() {
    let mut fx = Fixture::new();
    let img = fx.image("camera.png", &marked_frame(W, H, 2));
    let c = fx.main_clip(img, 0, 10, 0);
    let ops = camera::expand(
        fx.project.timeline.clip(c).unwrap(),
        &fx.project.canvas,
        "pan_right",
    )
    .unwrap();
    reframe_core::apply(&mut fx.project, reframe_core::Operation::Batch { ops }).unwrap();

    let renderer = fx.renderer();
    let start = renderer.render_frame(&fx.project, at(0)).unwrap();
    let middle = renderer.render_frame(&fx.project, at(5)).unwrap();
    let end = renderer.render_frame(&fx.project, at(9)).unwrap();
    assert_eq!(px(&start, 0, 0), palette(3), "the pan starts at rest");
    assert_eq!(
        px(&middle, 8, 0),
        palette(3),
        "halfway: pan_right shifts 8 px"
    );
    assert_eq!(
        px(&middle, 0, 0),
        BLACK,
        "the picture moved off the left edge"
    );
    assert_eq!(
        px(&end, 0, 0),
        BLACK,
        "the picture continues moving toward the end"
    );

    let mut zoom = Fixture::new();
    let img = zoom.image("zoom.png", &marked_frame(W, H, 2));
    let c = zoom.main_clip(img, 0, 10, 0);
    let ops = camera::expand(
        zoom.project.timeline.clip(c).unwrap(),
        &zoom.project.canvas,
        "push_in",
    )
    .unwrap();
    reframe_core::apply(&mut zoom.project, reframe_core::Operation::Batch { ops }).unwrap();
    let renderer = zoom.renderer();
    let start = renderer.render_frame(&zoom.project, at(0)).unwrap();
    let middle = renderer.render_frame(&zoom.project, at(5)).unwrap();
    assert_eq!(px(&start, 0, 0), palette(3), "the push-in starts at rest");
    assert_ne!(
        px(&middle, 0, 0),
        px(&start, 0, 0),
        "zooming changes the source sample at the canvas corner"
    );
    assert_eq!(
        index_of(px(&middle, 32, 24), 4),
        2,
        "the center still shows the source"
    );
}

#[test]
fn speed_reverse_and_freeze_pick_the_right_source_frames() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 12);
    let c = fx.main_clip(a, 0, 5, 0);
    fx.clip_mut(c).speed = Speed::constant(Rational::from_int(2));
    fx.check();
    let r = fx.renderer();
    for n in 0..5 {
        let f = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(index_of(px(&f, 5, 5), 12), 2 * n as u32, "2x at {n}");
    }

    fx.clip_mut(c).speed = Speed::constant(Rational::new(1, 2).unwrap());
    for (n, want) in [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2)] {
        let f = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(index_of(px(&f, 5, 5), 12), want, "0.5x at {n}");
    }

    fx.clip_mut(c).speed = Speed::default();
    fx.clip_mut(c).duration = at(8);
    fx.clip_mut(c).speed.reverse = true;
    for n in 0..8 {
        let f = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(index_of(px(&f, 5, 5), 12), 7 - n as u32, "reverse at {n}");
    }

    fx.clip_mut(c).speed = Speed::default();
    fx.clip_mut(c).kind = ClipKind::Freeze {
        asset: a,
        source_time: at(3),
    };
    for n in 0..8 {
        let f = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(index_of(px(&f, 5, 5), 12), 3, "freeze at {n}");
    }
}

#[test]
fn trim_in_offsets_the_source_and_holds_past_the_file_end() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 6);
    fx.main_clip(a, 0, 6, 2);
    let r = fx.renderer();
    for (n, want) in [(0, 2), (1, 3), (3, 5), (4, 5), (5, 5)] {
        let f = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(index_of(px(&f, 5, 5), 6), want, "trim 2 at {n}");
    }
}

#[test]
fn masks_hide_and_reveal() {
    let (mut fx, c) = still(5, 4);
    let mut mask = Mask::new(MaskShape::Circle);
    mask.width = 0.5;
    mask.height = 0.5;
    fx.clip_mut(c).mask = Some(mask.clone());
    fx.check();
    let r = fx.renderer();
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 32, 24, palette(5), 0, "centre kept");
    assert_px(&f, 2, 2, BLACK, 0, "corner hidden");
    assert_px(&f, 61, 45, BLACK, 0, "far corner hidden");

    mask.invert = true;
    fx.clip_mut(c).mask = Some(mask.clone());
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 32, 24, BLACK, 0, "inverted: centre hidden");
    assert_px(&f, 2, 2, palette(5), 0, "inverted: corner kept");

    mask.invert = false;
    mask.feather = 30.0;
    fx.clip_mut(c).mask = Some(mask);
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    let edge = px(&f, 32 + 12, 24);
    assert!(
        edge[0] > 0 && edge[0] < palette(5)[0],
        "feathered edge is partial: {edge:?}"
    );
}

#[test]
fn masked_rectangle_covers_exactly_its_box() {
    let (mut fx, c) = still(5, 4);
    let mut mask = Mask::new(MaskShape::Rectangle { corner_radius: 0.0 });
    mask.width = 0.5;
    mask.height = 0.5;
    fx.clip_mut(c).mask = Some(mask);
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 20, 14, palette(5), 0, "inside, near the corner");
    assert_px(&f, 43, 33, palette(5), 0, "inside, far corner");
    assert_px(&f, 14, 14, BLACK, 0, "left of the box");
    assert_px(&f, 20, 8, BLACK, 0, "above the box");
}

#[test]
fn keyframed_mask_feather_changes_over_time() {
    let (mut fx, c) = still(5, 10);
    let mut mask = Mask::new(MaskShape::Circle);
    mask.width = 0.5;
    mask.height = 0.5;
    fx.clip_mut(c).mask = Some(mask);
    fx.clip_mut(c).keyframes.insert(
        PropertyPath::Mask(reframe_core::property::MaskParam::Width),
        keys(&[(0, 0.2), (8, 0.9)]),
    );
    fx.check();
    let r = fx.renderer();
    let small = r.render_frame(&fx.project, at(0)).unwrap();
    let large = r.render_frame(&fx.project, at(8)).unwrap();
    assert_px(&small, 32 + 12, 24, BLACK, 0, "small mask excludes (44,24)");
    assert_px(&large, 32 + 12, 24, palette(5), 0, "large mask includes it");
}

#[test]
fn chroma_key_removes_the_key_colour_only() {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::new(10, 20, 30, 255));
    let a = fx.video_with("screen.mkv", W, H, 3, |_| {
        let mut f = Frame::filled(W, H, [0, 255, 0, 255]).unwrap();
        for y in 0..H {
            for x in W / 2..W {
                f.set_pixel(x, y, [200, 0, 0, 255]);
            }
        }
        f
    });
    let c = fx.main_clip(a, 0, 3, 0);
    fx.clip_mut(c).chroma_key = Some(ChromaKey {
        color: Rgba::GREEN,
        intensity: 40.0,
        shadow: 0.0,
    });
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_px(
        &f,
        10,
        24,
        [10, 20, 30, 255],
        0,
        "green keyed out to the backdrop",
    );
    assert_px(&f, 54, 24, [200, 0, 0, 255], 4, "red stays");
}

use reframe_frame::Frame;

#[test]
fn adjustments_follow_the_slider_scale() {
    let (mut fx, c) = still(1, 4);
    fx.clip_mut(c).adjustments.brightness = 20.0;
    fx.check();
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    let p = palette(1);
    let up = |v: u8| (i32::from(v) + 51).min(255) as u8;
    assert_px(
        &f,
        20,
        20,
        [up(p[0]), up(p[1]), up(p[2]), 255],
        2,
        "+20 brightness is +0.2",
    );

    fx.clip_mut(c).adjustments.brightness = 0.0;
    fx.clip_mut(c).adjustments.saturation = -100.0;
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    let g = px(&f, 20, 20);
    assert!(
        g[0].abs_diff(g[1]) <= 1 && g[1].abs_diff(g[2]) <= 1,
        "-100 saturation is grey: {g:?}"
    );
}

#[test]
fn keyframed_adjustment_interpolates() {
    let (mut fx, c) = still(1, 10);
    fx.clip_mut(c).keyframes.insert(
        PropertyPath::Adjustment(reframe_core::visual::AdjustmentParam::Brightness),
        keys(&[(0, 0.0), (8, 40.0)]),
    );
    fx.check();
    let r = fx.renderer();
    let p = palette(1);
    let f0 = r.render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f0, 20, 20, p, 0, "no change at t=0");
    let f4 = r.render_frame(&fx.project, at(4)).unwrap();
    let up = |v: u8| (i32::from(v) + 51).min(255) as u8;
    assert_px(
        &f4,
        20,
        20,
        [up(p[0]), up(p[1]), up(p[2]), 255],
        2,
        "halfway is +20",
    );
}

#[test]
fn filters_apply_at_their_intensity() {
    let (mut fx, c) = still(1, 4);
    fx.clip_mut(c).filter = Some(Filter {
        id: "mono".to_owned(),
        intensity: 1.0,
    });
    let r = fx.renderer();
    let g = px(&r.render_frame(&fx.project, at(0)).unwrap(), 20, 20);
    assert!(
        g[0].abs_diff(g[1]) <= 1 && g[1].abs_diff(g[2]) <= 1,
        "{g:?}"
    );
    fx.clip_mut(c).filter = Some(Filter {
        id: "mono".to_owned(),
        intensity: 0.0,
    });
    assert_eq!(
        px(&r.render_frame(&fx.project, at(0)).unwrap(), 20, 20),
        palette(1)
    );
}

#[test]
fn lut_assets_are_applied() {
    let (mut fx, c) = still(1, 4);
    let mut cube = String::from("LUT_3D_SIZE 2\n");
    for b in 0..2 {
        for g in 0..2 {
            for r in 0..2 {
                cube.push_str(&format!("{} {} {}\n", 1 - r, 1 - g, 1 - b));
            }
        }
    }
    std::fs::write(fx.media("invert.cube"), cube).unwrap();
    let lut = fx.asset(AssetKind::Lut, "invert.cube");
    fx.clip_mut(c).lut = Some(lut);
    fx.check();
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    let p = palette(1);
    assert_px(
        &f,
        20,
        20,
        [255 - p[0], 255 - p[1], 255 - p[2], 255],
        2,
        "inverting LUT",
    );
}

#[test]
fn effects_run_in_order_with_their_parameters() {
    let (mut fx, c) = still(1, 4);
    let uid = fx.project.alloc_id();
    fx.clip_mut(c).effects.push(EffectInstance {
        uid,
        version: 1,
        id: "invert".to_owned(),
        params: BTreeMap::new(),
        enabled: true,
    });
    fx.check();
    let r = fx.renderer();
    let p = palette(1);
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_px(
        &f,
        20,
        20,
        [255 - p[0], 255 - p[1], 255 - p[2], 255],
        1,
        "invert",
    );
    fx.clip_mut(c).effects[0].enabled = false;
    assert_eq!(
        px(&r.render_frame(&fx.project, at(0)).unwrap(), 20, 20),
        p,
        "disabled"
    );
}

#[test]
fn keyframed_effect_parameters_are_sampled() {
    let (mut fx, c) = still(1, 10);
    let uid = fx.project.alloc_id();
    let mut params = BTreeMap::new();
    params.insert(
        "amount".to_owned(),
        reframe_core::effects::ParamValue::Float(0.0),
    );
    fx.clip_mut(c).effects.push(EffectInstance {
        uid,
        version: 1,
        id: "invert".to_owned(),
        params,
        enabled: true,
    });
    fx.clip_mut(c).keyframes.insert(
        PropertyPath::Effect {
            uid,
            param: "amount".to_owned(),
        },
        keys(&[(0, 0.0), (8, 1.0)]),
    );
    fx.check();
    let r = fx.renderer();
    let p = palette(1);
    assert_px(
        &r.render_frame(&fx.project, at(0)).unwrap(),
        20,
        20,
        p,
        1,
        "amount 0",
    );
    let f = r.render_frame(&fx.project, at(8)).unwrap();
    assert_px(
        &f,
        20,
        20,
        [255 - p[0], 255 - p[1], 255 - p[2], 255],
        1,
        "amount 1",
    );
    let mid = px(&r.render_frame(&fx.project, at(4)).unwrap(), 20, 20);
    let want = (f64::from(p[0]) + f64::from(255 - p[0])) / 2.0;
    assert!((f64::from(mid[0]) - want).abs() <= 2.0, "{mid:?}");
}

fn typed_keys(points: &[(i64, KeyValue)]) -> KeyframeTrack<KeyValue> {
    let keys = points.iter().map(|&(t, value)| Keyframe {
        time: at(t),
        value,
        interpolation: Interpolation::Linear,
    });
    KeyframeTrack::new(keys.collect()).unwrap()
}

#[test]
fn a_mirror_key_flips_the_picture_from_its_frame_on() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &marked_frame(W, H, 1));
    let c = fx.main_clip(img, 0, 8, 0);
    let r = fx.renderer();
    let plain = r.render_frame(&fx.project, at(0)).unwrap();
    fx.clip_mut(c).transform.flip_h = true;
    let flipped = r.render_frame(&fx.project, at(0)).unwrap();
    assert_ne!(plain, flipped);
    fx.clip_mut(c).transform.flip_h = false;

    let track = typed_keys(&[(0, false.into()), (4, true.into())]);
    fx.clip_mut(c).keyframes.insert(PropertyPath::FlipH, track);
    fx.check();
    for (time, expected) in [(0, &plain), (3, &plain), (4, &flipped), (7, &flipped)] {
        let got = r.render_frame(&fx.project, at(time)).unwrap();
        assert_eq!(&got, expected, "frame {time}");
    }
}

#[test]
fn text_colour_moves_between_its_keys() {
    let mut fx = Fixture::new();
    let mut content = TextContent::new("HI");
    content.size = 40.0;
    let track = fx.overlay_track();
    let t = fx.clip(track, ClipKind::Text(Box::new(content)), 0, 8, 0);
    let keys = typed_keys(&[
        (0, Rgba::new(255, 0, 0, 255).into()),
        (8, Rgba::new(0, 0, 255, 255).into()),
    ]);
    fx.clip_mut(t)
        .keyframes
        .insert(PropertyPath::TextColor, keys);
    fx.check();
    let r = fx.renderer();
    // The strongest letter colour of a frame: red first, blue last, a purple of both between.
    let ink = |time: i64| {
        let frame = r.render_frame(&fx.project, at(time)).unwrap();
        let pixels = frame.data().as_chunks::<4>().0.iter();
        pixels.fold([0u8; 3], |m, p| [0, 1, 2].map(|i| m[i].max(p[i])))
    };
    let (first, middle, last) = (ink(0), ink(4), ink(7));
    assert!(first[0] > 240 && first[2] < 16, "{first:?}");
    assert!(middle[0] > 60 && middle[2] > 60, "{middle:?}");
    assert!(last[2] > 200 && last[0] < middle[0], "{last:?}");
}

#[test]
fn text_clips_draw_centred_text() {
    let mut fx = Fixture::new();
    let t = fx.overlay_track();
    let mut content = TextContent::new("HI");
    content.size = 24.0;
    fx.clip(t, ClipKind::Text(Box::new(content)), 0, 4, 0);
    fx.check();
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    let lit = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| px(&f, x, y) != BLACK)
            .count()
    };
    assert!(lit(16, 48, 12, 36) > 20, "white glyphs near the centre");
    assert_eq!(lit(0, 64, 0, 6), 0, "nothing at the top");
    assert_eq!(lit(0, 6, 0, 48), 0, "nothing at the left");
}

/// The text block sits in the middle of the canvas whatever its alignment, and its background is
/// drawn behind it.
#[test]
fn aligned_text_and_its_background_are_centred() {
    use reframe_core::text::{Align, TextBox};
    for align in [Align::Left, Align::Center, Align::Right] {
        for text in ["HI", "HELLO\nHI"] {
            let mut fx = Fixture::new();
            let t = fx.overlay_track();
            let mut content = TextContent::new(text);
            content.size = 10.0;
            content.align = align;
            content.background = Some(TextBox {
                color: Rgba::new(255, 0, 0, 255),
                padding: 2.0,
                corner_radius: 0.0,
            });
            fx.clip(t, ClipKind::Text(Box::new(content)), 0, 4, 0);
            fx.check();
            let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
            let columns = |hit: &dyn Fn([u8; 4]) -> bool| {
                let lit: Vec<u32> = (0..f.width())
                    .filter(|&x| (0..f.height()).any(|y| hit(px(&f, x, y))))
                    .collect();
                (lit[0], *lit.last().unwrap())
            };
            let (left, right) = columns(&|p| p != BLACK);
            let off = (left + right + 1) as f32 / 2.0 - f.width() as f32 / 2.0;
            assert!(off.abs() <= 1.5, "{align:?} {text:?}: {off} px off centre");
            let glyphs = columns(&|p| p[1] > 128);
            assert!(
                left < glyphs.0 && glyphs.1 < right,
                "{align:?} {text:?}: glyphs {glyphs:?} outside the box {left}..{right}"
            );
        }
    }
}

#[test]
fn empty_text_draws_nothing() {
    let mut fx = Fixture::new();
    let t = fx.overlay_track();
    fx.clip(t, ClipKind::Text(Box::new(TextContent::new("  "))), 0, 4, 0);
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert!(f.data().chunks_exact(4).all(|p| p == BLACK));
}

#[test]
fn text_animation_progresses() {
    let mut fx = Fixture::new();
    let t = fx.overlay_track();
    let mut content = TextContent::new("HELLO");
    content.size = 20.0;
    content.char_animation = Some(reframe_core::text::CharAnimation {
        id: "typewriter".to_owned(),
        stagger: Ticks(reframe_core::time::TICKS_PER_SECOND / 2),
    });
    fx.clip(t, ClipKind::Text(Box::new(content)), 0, 20, 0);
    let r = fx.renderer();
    let lit = |t: Ticks| {
        r.render_frame(&fx.project, t)
            .unwrap()
            .data()
            .chunks_exact(4)
            .filter(|p| *p != BLACK)
            .count()
    };
    let (start, end) = (lit(at(0)), lit(at(15)));
    assert!(
        start < end,
        "typewriter reveals text over time: {start} < {end}"
    );
}

#[test]
fn stickers_are_placed_at_their_pixel_size() {
    let mut fx = Fixture::new();
    let img = fx.image("s.png", &Frame::filled(8, 8, [255, 0, 0, 255]).unwrap());
    let t = fx.overlay_track();
    fx.clip(t, ClipKind::Sticker { asset: img }, 0, 4, 0);
    fx.check();
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_px(&f, 32, 24, [255, 0, 0, 255], 2, "centre");
    assert_px(&f, 29, 21, [255, 0, 0, 255], 2, "inside 8x8");
    assert_px(&f, 20, 24, BLACK, 0, "left of the sticker");
    assert_px(&f, 44, 24, BLACK, 0, "right of the sticker");
}

#[test]
fn overlay_tracks_stack_top_down_in_vector_order() {
    let mut fx = Fixture::new();
    let main = fx.image("m.png", &index_frame(W, H, 1));
    fx.main_clip(main, 0, 4, 0);
    let top_img = fx.image("a.png", &index_frame(W, H, 5));
    let low_img = fx.image("b.png", &index_frame(W, H, 9));
    let top = fx.overlay_track();
    let low = fx.overlay_track();
    fx.clip(low, ClipKind::Media { asset: low_img }, 1, 2, 0);
    fx.clip(top, ClipKind::Media { asset: top_img }, 2, 1, 0);
    fx.check();
    assert_eq!(
        fx.project.timeline.overlay[0].id, top,
        "the first overlay is the topmost"
    );
    let r = fx.renderer();
    let at_t = |n: i64| px(&r.render_frame(&fx.project, at(n)).unwrap(), 5, 5);
    assert_eq!(at_t(0), palette(1), "main only");
    assert_eq!(at_t(1), palette(9), "the lower overlay covers main");
    assert_eq!(at_t(2), palette(5), "the top overlay covers both");
    assert_eq!(at_t(3), palette(1), "back to main");
}

#[test]
fn transparent_overlay_pixels_show_what_is_below() {
    let mut fx = Fixture::new();
    let main = fx.image("m.png", &index_frame(W, H, 1));
    fx.main_clip(main, 0, 2, 0);
    let mut half = Frame::new(W, H).unwrap();
    for y in 0..H {
        for x in 0..W / 2 {
            half.set_pixel(x, y, [255, 255, 255, 255]);
        }
    }
    let img = fx.image("half.png", &half);
    let t = fx.overlay_track();
    fx.clip(t, ClipKind::Media { asset: img }, 0, 2, 0);
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 10, 10, [255, 255, 255, 255], 0, "opaque half");
    assert_px(&f, 50, 10, palette(1), 0, "transparent half shows main");
}

fn fade(frames: i64) -> Transition {
    Transition {
        kind: "fade".to_owned(),
        duration: at(frames),
        ease: Interpolation::Linear,
    }
}

#[test]
fn transition_in_blends_from_the_backdrop() {
    let (mut fx, c) = still(4, 8);
    fx.clip_mut(c).transition_in = Some(fade(4));
    fx.check();
    let r = fx.renderer();
    let p = palette(4);
    assert_px(
        &r.render_frame(&fx.project, at(0)).unwrap(),
        20,
        20,
        BLACK,
        0,
        "start",
    );
    let mid = r.render_frame(&fx.project, at(2)).unwrap();
    assert_px(
        &mid,
        20,
        20,
        [p[0] / 2, p[1] / 2, p[2] / 2, 255],
        2,
        "midpoint",
    );
    assert_px(
        &r.render_frame(&fx.project, at(4)).unwrap(),
        20,
        20,
        p,
        0,
        "after",
    );
}

#[test]
fn transition_out_blends_to_the_backdrop() {
    let (mut fx, c) = still(4, 8);
    fx.clip_mut(c).transition_out = Some(fade(4));
    let r = fx.renderer();
    let p = palette(4);
    assert_px(
        &r.render_frame(&fx.project, at(3)).unwrap(),
        20,
        20,
        p,
        0,
        "before",
    );
    assert_px(
        &r.render_frame(&fx.project, at(4)).unwrap(),
        20,
        20,
        p,
        0,
        "window start",
    );
    let mid = r.render_frame(&fx.project, at(6)).unwrap();
    assert_px(
        &mid,
        20,
        20,
        [p[0] / 2, p[1] / 2, p[2] / 2, 255],
        2,
        "midpoint",
    );
    let late = px(&r.render_frame(&fx.project, at(7)).unwrap(), 20, 20);
    assert!(late[0] < p[0] / 2, "nearly gone: {late:?}");
}

#[test]
fn transition_at_a_cut_blends_the_neighbours() {
    let mut fx = Fixture::new();
    let a = fx.image("a.png", &index_frame(W, H, 1));
    let b = fx.image("b.png", &index_frame(W, H, 7));
    fx.main_clip(a, 0, 4, 0);
    let second = fx.main_clip(b, 4, 4, 0);
    fx.clip_mut(second).transition_in = Some(fade(2));
    fx.check();
    let r = fx.renderer();
    let (pa, pb) = (palette(1), palette(7));
    assert_eq!(px(&r.render_frame(&fx.project, at(3)).unwrap(), 5, 5), pa);
    assert_px(
        &r.render_frame(&fx.project, at(4)).unwrap(),
        5,
        5,
        pa,
        0,
        "starts on the previous clip",
    );
    let mid = r.render_frame(&fx.project, at(5)).unwrap();
    let want: Vec<u8> = (0..3)
        .map(|c| ((u16::from(pa[c]) + u16::from(pb[c])) / 2) as u8)
        .collect();
    assert_px(
        &mid,
        5,
        5,
        [want[0], want[1], want[2], 255],
        2,
        "midpoint mixes both",
    );
    assert_px(
        &r.render_frame(&fx.project, at(6)).unwrap(),
        5,
        5,
        pb,
        0,
        "done",
    );
}

#[test]
fn transition_out_at_a_cut_leads_into_the_next_clip() {
    let mut fx = Fixture::new();
    let a = fx.image("a.png", &index_frame(W, H, 1));
    let b = fx.image("b.png", &index_frame(W, H, 7));
    let first = fx.main_clip(a, 0, 4, 0);
    fx.main_clip(b, 4, 4, 0);
    fx.clip_mut(first).transition_out = Some(fade(2));
    let r = fx.renderer();
    let (pa, pb) = (palette(1), palette(7));
    assert_px(
        &r.render_frame(&fx.project, at(2)).unwrap(),
        5,
        5,
        pa,
        0,
        "window start",
    );
    let mid = r.render_frame(&fx.project, at(3)).unwrap();
    let want: Vec<u8> = (0..3)
        .map(|c| ((u16::from(pa[c]) + u16::from(pb[c])) / 2) as u8)
        .collect();
    assert_px(
        &mid,
        5,
        5,
        [want[0], want[1], want[2], 255],
        2,
        "midpoint mixes both",
    );
    assert_px(
        &r.render_frame(&fx.project, at(4)).unwrap(),
        5,
        5,
        pb,
        0,
        "next clip",
    );
}

#[test]
fn every_engine_transition_resolves_by_name() {
    for kind in reframe_engine::TransitionKind::catalog() {
        let (mut fx, c) = still(4, 8);
        fx.clip_mut(c).transition_in = Some(Transition {
            kind: kind.name().to_owned(),
            duration: at(4),
            ease: Interpolation::EaseInOut,
        });
        let r = fx.renderer();
        let f = r.render_frame(&fx.project, at(2)).unwrap();
        assert_eq!((f.width(), f.height()), (W, H), "{}", kind.name());
        let done = r.render_frame(&fx.project, at(4)).unwrap();
        assert_eq!(
            px(&done, 5, 5),
            palette(4),
            "{} ends on the clip",
            kind.name()
        );
    }
}

#[test]
fn in_and_out_animations_move_and_fade() {
    let (mut fx, c) = still(4, 10);
    let slot = AnimationSlot::In;
    let animation = Animation::new("fade", slot, at(4));
    let id = fx.project.alloc_id();
    let animation = Animation { id, ..animation };
    fx.clip_mut(c).animations.push(animation);
    let slot = AnimationSlot::Out;
    let animation = Animation::new("slide_left", slot, at(2));
    let id = fx.project.alloc_id();
    let animation = Animation { id, ..animation };
    fx.clip_mut(c).animations.push(animation);
    fx.check();
    let r = fx.renderer();
    let p = palette(4);
    assert_px(
        &r.render_frame(&fx.project, at(0)).unwrap(),
        20,
        20,
        BLACK,
        0,
        "fade starts invisible",
    );
    assert_px(
        &r.render_frame(&fx.project, at(4)).unwrap(),
        20,
        20,
        p,
        0,
        "fade done",
    );
    assert_px(
        &r.render_frame(&fx.project, at(7)).unwrap(),
        20,
        20,
        p,
        0,
        "before the out slide",
    );
    let out = r.render_frame(&fx.project, at(9)).unwrap();
    assert_ne!(px(&out, 20, 20), p, "sliding out");
}

#[test]
fn loop_animation_repeats() {
    let mut fx = Fixture::new();
    let img = fx.image("m.png", &marked_frame(W, H, 2));
    let c = fx.main_clip(img, 0, 10, 0);
    let slot = AnimationSlot::Loop;
    let animation = Animation::new("float", slot, at(4));
    let id = fx.project.alloc_id();
    let animation = Animation { id, ..animation };
    fx.clip_mut(c).animations.push(animation);
    let r = fx.renderer();
    let f0 = r.render_frame(&fx.project, at(0)).unwrap();
    let f4 = r.render_frame(&fx.project, at(4)).unwrap();
    let f1 = r.render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(f0, f4, "one period later is the same picture");
    assert_ne!(f0, f1, "the picture floats within the period");
}

#[test]
fn effect_clips_adjust_everything_below_only() {
    let mut fx = Fixture::new();
    let main = fx.image("m.png", &index_frame(W, H, 1));
    fx.main_clip(main, 0, 4, 0);
    let top_img = fx.image("t.png", &{
        let mut f = Frame::new(W, H).unwrap();
        for y in 0..H {
            for x in 0..W / 2 {
                f.set_pixel(x, y, [100, 100, 100, 255]);
            }
        }
        f
    });
    let top = fx.overlay_track();
    let adj = fx.overlay_track();
    // The first overlay is the topmost: `top` sits above the adjustment layer.
    fx.clip(top, ClipKind::Media { asset: top_img }, 0, 4, 0);
    let layer = fx.clip(adj, ClipKind::Effect, 0, 4, 0);
    fx.clip_mut(layer).adjustments.brightness = 20.0;
    fx.check();
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    let p = palette(1);
    let up = |v: u8| (i32::from(v) + 51).min(255) as u8;
    assert_px(
        &f,
        50,
        10,
        [up(p[0]), up(p[1]), up(p[2]), 255],
        2,
        "main below is brightened",
    );
    assert_px(&f, 10, 10, [100, 100, 100, 255], 0, "the clip above is not");
}

#[test]
fn effect_clip_opacity_and_mask_limit_the_effect() {
    let mut fx = Fixture::new();
    let main = fx.image("m.png", &index_frame(W, H, 1));
    fx.main_clip(main, 0, 4, 0);
    let adj = fx.overlay_track();
    let layer = fx.clip(adj, ClipKind::Effect, 0, 4, 0);
    fx.clip_mut(layer).adjustments.brightness = 40.0;
    fx.clip_mut(layer).opacity = 0.5;
    let r = fx.renderer();
    let p = palette(1);
    let full = |v: u8| (i32::from(v) + 102).min(255) as f64;
    let half = px(&r.render_frame(&fx.project, at(0)).unwrap(), 5, 5);
    for c in 0..3 {
        let want = (f64::from(p[c]) + full(p[c])) / 2.0;
        assert!(
            (f64::from(half[c]) - want).abs() <= 3.0,
            "channel {c}: {half:?}"
        );
    }
    fx.clip_mut(layer).opacity = 1.0;
    let mut mask = Mask::new(MaskShape::Rectangle { corner_radius: 0.0 });
    mask.width = 0.5;
    mask.height = 1.0;
    mask.center_x = 0.25;
    fx.clip_mut(layer).mask = Some(mask);
    let f = r.render_frame(&fx.project, at(0)).unwrap();
    assert_ne!(px(&f, 5, 5), p, "inside the mask the effect applies");
    assert_eq!(px(&f, 60, 5), p, "outside it does not");
}

#[test]
fn compound_clip_renders_its_nested_timeline() {
    let mut fx = Fixture::new();
    let img = fx.image("c.png", &marked_frame(W, H, 4));
    let inner_track = fx.project.alloc_id();
    let inner_clip = fx.project.alloc_id();
    let mut inner = Timeline::new(inner_track);
    inner.main.clips.push(reframe_core::Clip::media(
        inner_clip,
        img,
        at(0),
        at(4),
        at(0),
    ));
    let id = fx.project.alloc_id();
    fx.project.timeline.main.clips.push(reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(inner),
        },
        at(0),
        at(4),
        at(0),
    ));
    fx.check();
    let r = fx.renderer();
    let f = r.render_frame(&fx.project, at(1)).unwrap();

    let mut direct = Fixture::new();
    let d_img = direct.image("c.png", &marked_frame(W, H, 4));
    direct.main_clip(d_img, 0, 4, 0);
    let want = direct
        .renderer()
        .render_frame(&direct.project, at(1))
        .unwrap();
    assert_eq!(f, want);
    fx.clip_mut(id).transform.position_x = 8.0;
    let moved = r.render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(
        px(&moved, 8, 0),
        palette(5),
        "the compound moves as one picture"
    );
    assert_eq!(px(&moved, 2, 20), BLACK);
}

#[test]
fn compound_clips_respect_speed_and_overlays() {
    let mut fx = Fixture::new();
    let vid = fx.video("v.mkv", 12);
    let inner_track = fx.project.alloc_id();
    let inner_clip = fx.project.alloc_id();
    let mut inner = Timeline::new(inner_track);
    inner.main.clips.push(reframe_core::Clip::media(
        inner_clip,
        vid,
        at(0),
        at(12),
        at(0),
    ));
    let id = fx.project.alloc_id();
    let mut clip = reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(inner),
        },
        at(0),
        at(5),
        at(0),
    );
    clip.speed = Speed::constant(Rational::from_int(2));
    fx.project.timeline.main.clips.push(clip);
    fx.check();
    let r = fx.renderer();
    for n in 0..5 {
        let f = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(index_of(px(&f, 5, 5), 12), 2 * n as u32);
    }
}

#[test]
fn blur_main_background_fills_the_bars_with_the_picture() {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::BlurMain { radius: 10.0 };
    let a = fx.video_with("wide.mkv", 64, 32, 3, |n| index_frame(64, 32, n));
    fx.main_clip(a, 0, 3, 0);
    let r = fx.renderer();
    let f = r.render_frame(&fx.project, at(1)).unwrap();
    assert_px(
        &f,
        10,
        2,
        palette(1),
        3,
        "the blurred copy fills the top bar",
    );
    assert_px(&f, 10, 24, palette(1), 0, "the picture itself");
    let gap = r.render_frame(&fx.project, at(5)).unwrap();
    assert_px(&gap, 10, 10, BLACK, 0, "no main clip: black");
}

#[test]
fn image_background_covers_the_canvas() {
    let mut fx = Fixture::new();
    let bg = fx.image("bg.png", &Frame::filled(8, 6, [9, 99, 199, 255]).unwrap());
    fx.project.canvas.background = CanvasBackground::Image { asset: bg };
    fx.check();
    let f = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    assert_px(&f, 0, 0, [9, 99, 199, 255], 1, "corner");
    assert_px(&f, 40, 30, [9, 99, 199, 255], 1, "inside");
}

#[test]
fn preview_scale_renders_the_same_composition_smaller() {
    let mut fx = Fixture::new();
    let img = fx.image("m.png", &marked_frame(W, H, 2));
    let c = fx.main_clip(img, 0, 4, 0);
    fx.clip_mut(c).transform.position_x = 8.0;
    let half = Renderer::new(
        fx.root(),
        RenderOptions {
            preview_scale: 0.5,
            ..RenderOptions::exact()
        },
    )
    .unwrap();
    assert_eq!(half.canvas_size(&fx.project), (32, 24));
    let f = half.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!((f.width(), f.height()), (32, 24));
    assert_px(
        &f,
        4,
        0,
        palette(3),
        3,
        "marker shifted by 4 px at half size",
    );
    assert_px(&f, 2, 10, BLACK, 0, "uncovered strip");
    assert_px(&f, 20, 12, palette(2), 3, "body");
    let full = fx.renderer().render_frame(&fx.project, at(0)).unwrap();
    let small = reframe_engine::resize(&full, 32, 24, reframe_engine::ResizeFilter::Area).unwrap();
    assert!(
        psnr(&f, &small) > 25.0,
        "half-scale matches the downscaled full render"
    );
}

#[test]
fn text_scales_with_the_preview() {
    let mut fx = Fixture::new();
    let t = fx.overlay_track();
    let mut content = TextContent::new("HI");
    content.size = 24.0;
    fx.clip(t, ClipKind::Text(Box::new(content)), 0, 4, 0);
    let count = |scale: f64| {
        let r = Renderer::new(
            fx.root(),
            RenderOptions {
                preview_scale: scale,
                ..RenderOptions::exact()
            },
        )
        .unwrap();
        r.render_frame(&fx.project, at(1))
            .unwrap()
            .data()
            .chunks_exact(4)
            .filter(|p| p[0] > 128)
            .count() as f64
    };
    let (full, half) = (count(1.0), count(0.5));
    let ratio = half / full;
    assert!(
        (0.15..0.4).contains(&ratio),
        "ink area scales with the square: {ratio}"
    );
}

/// Six frames of one grey, where a proxy belongs.
fn flat_proxy(path: &std::path::Path, grey: u8) {
    use reframe_media::{Container, Encoder, ExportSettings, VideoCodec};
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut settings = ExportSettings::new(32, 24, fps(), VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(path, &settings).unwrap();
    let frame = Frame::filled(32, 24, [grey, grey, grey, 255]).unwrap();
    for n in 0..6 {
        encoder.push_video(&frame, n).unwrap();
    }
    encoder.finish().unwrap();
}

#[test]
fn proxies_are_used_only_when_asked_and_present() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 6);
    fx.main_clip(a, 0, 6, 0);
    let proxy = fx.root().join(format!("cache/proxies/{}.mp4", a.0));
    flat_proxy(&proxy, 250);
    let plain = fx.renderer().render_frame(&fx.project, at(2)).unwrap();
    assert_eq!(px(&plain, 5, 5), palette(2), "proxies off: the original");
    let with = Renderer::new(
        fx.root(),
        RenderOptions {
            use_proxies: true,
            hardware: HwPolicy::Off,
            ..RenderOptions::default()
        },
    )
    .unwrap();
    let f = with.render_frame(&fx.project, at(2)).unwrap();
    assert_eq!(
        (f.width(), f.height()),
        (W, H),
        "the proxy is fitted to the canvas"
    );
    assert_px(
        &f,
        32,
        24,
        [250, 250, 250, 255],
        8,
        "proxies on: the proxy's picture",
    );
    // First the caches: Windows does not delete a file that a decoder has open.
    with.clear_caches();
    std::fs::remove_file(&proxy).unwrap();
    let missing = with.render_frame(&fx.project, at(2)).unwrap();
    assert_eq!(
        px(&missing, 5, 5),
        palette(2),
        "no proxy file: falls back to the original"
    );
}

#[test]
fn an_hdr_clip_never_uses_a_proxy_from_before_the_conversion() {
    let hdr = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../media/tests/fixtures/hdr/hlg-bt2020-10bit.mkv"
    );
    let mut fx = Fixture::new();
    std::fs::copy(hdr, fx.media("hdr.mkv")).unwrap();
    let a = fx.asset(AssetKind::Video, "hdr.mkv");
    fx.main_clip(a, 0, 6, 0);
    let render = |hdr_to_sdr| {
        let options = RenderOptions {
            use_proxies: true,
            hardware: HwPolicy::Off,
            hdr_to_sdr,
            ..RenderOptions::default()
        };
        let renderer = Renderer::new(fx.root(), options).unwrap();
        px(&renderer.render_frame(&fx.project, at(0)).unwrap(), 32, 24)
    };
    let grey = [200, 200, 200, 255];
    let original = render(HdrToSdr::Automatic);
    flat_proxy(&reframe_render::proxy_path(fx.root(), a, false), 200);
    assert_eq!(render(HdrToSdr::Automatic), original, "an old proxy");

    flat_proxy(&reframe_render::proxy_path(fx.root(), a, true), 200);
    let used = render(HdrToSdr::Automatic);
    assert!(
        used.iter().zip(grey).all(|(a, b)| a.abs_diff(b) <= 8),
        "{used:?}"
    );
    let off = render(HdrToSdr::Off);
    assert!(
        off.iter().zip(grey).any(|(a, b)| a.abs_diff(b) > 8),
        "{off:?}"
    );
}

#[test]
fn frame_for_clock_snaps_to_the_frame_slot() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 6);
    fx.main_clip(a, 0, 6, 0);
    let r = fx.renderer();
    let got = r
        .frame_for_clock(&fx.project, Ticks(at(3).0 + 12345))
        .unwrap();
    assert_eq!((got.index, got.time), (3, at(3)));
    assert_eq!(got.frame, r.render_frame(&fx.project, at(3)).unwrap());
    let neg = r.frame_for_clock(&fx.project, Ticks(-500)).unwrap();
    assert_eq!((neg.index, neg.time), (0, Ticks(0)));
    let end = r.frame_for_clock(&fx.project, at(40)).unwrap();
    assert_eq!(end.index, 40);
    assert_eq!(px(&end.frame, 5, 5), BLACK);
}

#[test]
fn decoder_and_picture_caches_are_reused() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 6);
    fx.main_clip(a, 0, 6, 0);
    let r = fx.renderer();
    r.render_frame(&fx.project, at(2)).unwrap();
    let first = r.cache_stats();
    assert_eq!((first.decoders, first.pictures), (1, 1));
    assert!(first.bytes >= (W * H * 4) as usize);
    for _ in 0..3 {
        r.render_frame(&fx.project, at(2)).unwrap();
    }
    let later = r.cache_stats();
    assert_eq!(later.decoders, 1);
    assert_eq!(later.misses, first.misses, "no new decode");
    assert!(later.hits >= 3);
    r.clear_caches();
    let cleared = r.cache_stats();
    assert_eq!(
        (cleared.decoders, cleared.pictures, cleared.hits),
        (0, 0, 0)
    );
}

#[test]
fn rendering_is_identical_on_any_thread_count() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 6);
    let c = fx.main_clip(a, 0, 6, 0);
    {
        let clip = fx.clip_mut(c);
        clip.transform.rotation = 17.0;
        clip.transform.scale_x = 0.8;
        clip.opacity = 0.9;
        clip.adjustments.contrast = 25.0;
        clip.adjustments.vignette = 40.0;
    }
    let render = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let r = Renderer::new(fx.root(), RenderOptions::exact()).unwrap();
                r.render_frame(&fx.project, at(2)).unwrap()
            })
    };
    let one = render(1);
    assert_eq!(one, render(2));
    assert_eq!(one, render(7));
}

#[test]
fn rendering_does_not_mutate_the_project() {
    let (mut fx, c) = still(4, 8);
    fx.clip_mut(c).transition_in = Some(fade(2));
    let before = fx.project.clone();
    fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(before, fx.project);
}

#[test]
fn accessors_report_construction() {
    let fx = Fixture::new();
    let r = Renderer::new(
        fx.root(),
        RenderOptions {
            preview_scale: 0.5,
            ..RenderOptions::exact()
        },
    )
    .unwrap();
    assert_eq!(r.root(), fx.root());
    assert_eq!(r.options().preview_scale, 0.5);
    assert_eq!(r.options().hardware, HwPolicy::Off);
}

#[test]
fn a_trim_past_the_end_of_the_file_holds_the_last_picture() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 6);
    fx.main_clip(a, 0, 4, 20);
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(index_of(px(&f, 5, 5), 6), 5);
}

#[test]
fn audio_assets_on_the_picture_tracks_draw_nothing() {
    let mut fx = Fixture::new();
    let a = fx.audio_file("a.wav", &sine(48_000, 2, 4_800, 440.0, 0.5));
    fx.main_clip(a, 0, 4, 0);
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert!(f.data().chunks_exact(4).all(|p| p == BLACK));
}

#[test]
fn blur_main_needs_a_picture_clip_to_blur() {
    let mut fx = Fixture::new();
    fx.project.canvas.background = CanvasBackground::BlurMain { radius: 10.0 };
    let img = fx.image("c.png", &index_frame(W, H, 4));
    let inner_track = fx.project.alloc_id();
    let inner_clip = fx.project.alloc_id();
    let mut inner = Timeline::new(inner_track);
    inner.main.clips.push(reframe_core::Clip::media(
        inner_clip,
        img,
        at(0),
        at(4),
        at(0),
    ));
    let id = fx.project.alloc_id();
    fx.project.timeline.main.clips.push(reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(inner),
        },
        at(0),
        at(4),
        at(0),
    ));
    let f = fx.renderer().render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(
        px(&f, 5, 5),
        palette(4),
        "the compound still draws over a black backdrop"
    );
}

#[test]
fn many_different_texts_do_not_exhaust_the_text_cache() {
    let mut fx = Fixture::new();
    let t = fx.overlay_track();
    let mut ids = Vec::new();
    for i in 0..70 {
        let mut c = TextContent::new(&format!("n{i}"));
        c.size = 12.0;
        ids.push(fx.clip(t, ClipKind::Text(Box::new(c)), i, 1, 0));
    }
    let r = fx.renderer();
    for i in 0..70 {
        let f = r.render_frame(&fx.project, at(i)).unwrap();
        assert!(f.data().chunks_exact(4).any(|p| p != BLACK), "text {i}");
    }
    let again = r.render_frame(&fx.project, at(69)).unwrap();
    assert!(again.data().chunks_exact(4).any(|p| p != BLACK));
}

#[test]
fn luts_are_parsed_once_and_oversized_ones_are_refused() {
    let (mut fx, c) = still(1, 4);
    std::fs::write(
        fx.media("id.cube"),
        "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
    )
    .unwrap();
    let lut = fx.asset(AssetKind::Lut, "id.cube");
    fx.clip_mut(c).lut = Some(lut);
    let r = fx.renderer();
    let a = r.render_frame(&fx.project, at(0)).unwrap();
    let b = r.render_frame(&fx.project, at(1)).unwrap();
    assert_eq!(a, b, "second frame uses the cached table");
    assert_px(&a, 5, 5, palette(1), 2, "identity LUT");

    let big = std::fs::File::create(fx.media("big.cube")).unwrap();
    big.set_len(40 * 1024 * 1024).unwrap();
    let huge = fx.asset(AssetKind::Lut, "big.cube");
    fx.clip_mut(c).lut = Some(huge);
    let e = r.render_frame(&fx.project, at(0)).unwrap_err();
    assert!(matches!(e, RenderError::Fx(_)), "{e:?}");
}

#[test]
fn paths_that_cannot_be_resolved_are_io_errors() {
    let mut fx = Fixture::new();
    let img = fx.image("file.png", &index_frame(W, H, 1));
    let id = fx.project.alloc_id();
    fx.project.assets.push(reframe_core::project::Asset::new(
        id,
        AssetKind::Image,
        "media/file.png/inside".to_owned(),
    ));
    fx.main_clip(id, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(e, RenderError::Io { .. } | RenderError::MissingMedia { .. }),
        "{e:?}"
    );
    let _ = img;
}
#[test]
fn hidden_picture_tracks_are_not_drawn() {
    let mut fx = Fixture::new();
    let main = fx.image("main.png", &index_frame(W, H, 1));
    fx.main_clip(main, 0, 2, 0);
    let mut overlay_frame = Frame::new(W, H).unwrap();
    for y in 0..H {
        for x in 0..W {
            overlay_frame.set_pixel(x, y, [255, 255, 255, 255]);
        }
    }
    let overlay = fx.image("overlay.png", &overlay_frame);
    let track = fx.overlay_track();
    fx.clip(track, ClipKind::Media { asset: overlay }, 0, 2, 0);
    let renderer = fx.renderer();
    let visible = renderer.render_frame(&fx.project, at(0)).unwrap();
    let mut hidden_project = fx.project.clone();
    hidden_project.timeline.overlay[0].hidden = true;
    let hidden = renderer.render_frame(&hidden_project, at(0)).unwrap();
    let mut no_overlay = hidden_project.clone();
    no_overlay.timeline.overlay.clear();
    let baseline = renderer.render_frame(&no_overlay, at(0)).unwrap();
    assert!(max_diff(&visible, &hidden) > 0);
    assert_eq!(max_diff(&hidden, &baseline), 0);
}
