//! Text in clips and graphics, as it is drawn: boxes, paths, spans, weights, counting and fonts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::{Graphic, Node, NodeKind, Place, TextFit};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::project::{AssetKind, Id};
use reframe_core::property::PropertyPath;
use reframe_core::text::{Align, Span, TextArea, TextContent, TextPath};
use reframe_core::{Operation, Rgba, apply};
use reframe_engine::testing::max_abs_diff;
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer};

const RED: Rgba = Rgba::new(255, 0, 0, 255);
/// Frames in every clip here.
const LENGTH: i64 = 10;

fn words(text: &str, size: f64) -> TextContent {
    TextContent {
        size,
        ..TextContent::new(text)
    }
}

/// A clip in the middle of a black canvas of 200 by 100.
fn clip(content: TextContent) -> (Fixture, Id) {
    let mut fx = Fixture::sized(200, 100);
    let track = fx.overlay_track();
    let id = fx.clip(track, ClipKind::Text(Box::new(content)), 0, LENGTH, 0);
    fx.check();
    (fx, id)
}

fn node(content: TextContent, fit: TextFit, area: [f64; 4]) -> Fixture {
    let mut fx = Fixture::sized(200, 100);
    let track = fx.overlay_track();
    let [x, y, w, h] = area;
    let kind = NodeKind::Text {
        content: Box::new(content),
        fit,
        vertical: Place::Start,
    };
    let mut text = Node::new(kind).at(x, y, w, h);
    text.id = fx.project.alloc_id();
    let graphic = Graphic {
        nodes: vec![text],
        ..Graphic::new(200.0, 100.0)
    };
    fx.clip(track, ClipKind::Graphic(Box::new(graphic)), 0, LENGTH, 0);
    fx.check();
    fx
}

fn frame(fx: &Fixture, n: i64) -> Frame {
    fx.renderer().render_frame(&fx.project, at(n)).unwrap()
}

/// The box of what is lit: left, top, right and bottom, the last two exclusive.
fn ink(frame: &Frame) -> [i64; 4] {
    let mut found = [i64::MAX, i64::MAX, 0, 0];
    for y in 0..frame.height() {
        for x in 0..frame.width() {
            if px(frame, x, y)[..3].iter().any(|v| *v > 40) {
                let (x, y) = (i64::from(x), i64::from(y));
                found = [
                    found[0].min(x),
                    found[1].min(y),
                    found[2].max(x + 1),
                    found[3].max(y + 1),
                ];
            }
        }
    }
    assert!(found[2] > 0, "nothing is drawn");
    found
}

fn light(frame: &Frame) -> f64 {
    let pixels = (0..frame.height()).flat_map(|y| (0..frame.width()).map(move |x| (x, y)));
    pixels.map(|(x, y)| f64::from(px(frame, x, y)[1])).sum()
}

#[test]
fn a_text_clip_stands_in_its_box() {
    let boxed = |align: Align, vertical: Place| {
        let mut content = words("Hello", 16.0);
        content.align = align;
        content.area = Some(TextArea {
            width: 160.0,
            height: Some(80.0),
            vertical,
            fit: TextFit::Grow,
        });
        ink(&frame(&clip(content).0, 0))
    };
    // The box is from 20 to 180 and from 10 to 90.
    let [left, top, ..] = boxed(Align::Left, Place::Start);
    assert!((20..=23).contains(&left) && (10..=18).contains(&top));
    let [_, _, right, bottom] = boxed(Align::Right, Place::End);
    assert!((177..=180).contains(&right) && (80..=90).contains(&bottom));
    let [left, top, right, bottom] = boxed(Align::Center, Place::Center);
    assert!((left + right - 200).abs() <= 3, "{left} {right}");
    assert!((top + bottom - 100).abs() <= 6, "{top} {bottom}");
}

#[test]
fn a_box_breaks_lines_and_makes_letters_smaller() {
    let text = "Seven words that need some more room";
    let area = |fit| TextArea {
        width: 90.0,
        height: Some(40.0),
        vertical: Place::Center,
        fit,
    };
    let drawn = |fit| {
        let mut content = words(text, 24.0);
        content.area = Some(area(fit));
        clip(content).0
    };
    let [left, top, right, bottom] = ink(&frame(&drawn(TextFit::Shrink), 0));
    assert!(left >= 54 && right <= 146, "{left} {right}");
    assert!(top >= 29 && bottom <= 71, "{top} {bottom}");
    let [_, top, _, bottom] = ink(&frame(&drawn(TextFit::Grow), 0));
    assert!(bottom - top > 60);
}

/// The preview breaks lines at the words where the export does.
#[test]
fn lines_break_alike_at_every_scale() {
    let text = "Seven words that need some more room";
    for width in [70.0, 90.0, 110.0, 130.0] {
        let mut content = words(text, 24.0);
        let shrink = TextFit::Shrink;
        let graphic = node(content.clone(), shrink, [20.0, 20.0, width, 40.0]);
        content.area = Some(TextArea {
            width,
            height: Some(40.0),
            vertical: Place::Center,
            fit: shrink,
        });
        for (what, fx) in [("clip", clip(content).0), ("graphic", graphic)] {
            let full = ink(&frame(&fx, 0));
            for scale in [0.5, 0.75] {
                let options = RenderOptions {
                    preview_scale: scale,
                    ..RenderOptions::exact()
                };
                let small = Renderer::new(fx.root(), options).unwrap();
                let small = ink(&small.render_frame(&fx.project, at(0)).unwrap());
                for (small, full) in small.iter().zip(full) {
                    let off = *small as f64 / scale - full as f64;
                    assert!(off.abs() <= 3.0, "{what} {width} {scale}: {off}");
                }
            }
        }
    }
}

#[test]
fn parts_of_a_text_look_different_in_clips_and_graphics() {
    let mut content = words("one two", 30.0);
    content.spans = vec![Span {
        color: Some(RED),
        ..Span::new(4, 7)
    }];
    let graphic = node(content.clone(), TextFit::Grow, [30.0, 20.0, 160.0, 50.0]);
    for drawn in [frame(&clip(content).0, 0), frame(&graphic, 0)] {
        let [left, top, right, bottom] = ink(&drawn);
        let any = |from: i64, to: i64, what: fn([u8; 4]) -> bool| {
            (from..to).any(|x| (top..bottom).any(|y| what(px(&drawn, x as u32, y as u32))))
        };
        let white = |p: [u8; 4]| p[1] > 200;
        let red = |p: [u8; 4]| p[0] > 200 && p[1] < 10;
        let middle = (left + right) / 2;
        assert!(any(left, middle, white) && !any(left, middle - 6, red));
        assert!(any(middle, right, red) && !any(middle + 6, right, white));
    }
}

#[test]
fn text_follows_a_path() {
    let mut content = words("around and around it goes", 12.0);
    content.path = Some(TextPath {
        data: "M 0 40 A 40 40 0 0 1 80 40 A 40 40 0 0 1 0 40 Z".into(),
        offset: 0.0,
    });
    let graphic = node(content.clone(), TextFit::Grow, [60.0, 10.0, 80.0, 80.0]);
    for drawn in [frame(&clip(content).0, 0), frame(&graphic, 0)] {
        // The circle is in the middle, and letters stand on its outside.
        let mut seen = 0;
        for y in 0..100 {
            for x in 0..200 {
                if px(&drawn, x, y)[0] > 128 {
                    let far = (f64::from(x) - 100.0).hypot(f64::from(y) - 50.0);
                    assert!((35.0..56.0).contains(&far), "{x} {y}: {far}");
                    seen += 1;
                }
            }
        }
        assert!(seen > 100);
    }
}

#[test]
fn a_weight_changes_over_time() {
    let content = TextContent {
        font_family: "Inter".into(),
        ..words("Weight", 40.0)
    };
    let (mut fx, id) = clip(content);
    let mut track = KeyframeTrack::default();
    for (n, weight) in [(0, 100.0), (8, 900.0)] {
        let key = Keyframe {
            time: at(n),
            value: KeyValue::Number(weight),
            interpolation: Interpolation::Linear,
        };
        track.insert(key).unwrap();
    }
    fx.clip_mut(id)
        .keyframes
        .insert(PropertyPath::TextWeight, track);
    fx.check();
    let lights: Vec<f64> = [0, 4, 8].map(|n| light(&frame(&fx, n))).to_vec();
    assert!(lights[1] > lights[0] * 1.2 && lights[2] > lights[1] * 1.2);
}

#[test]
fn numbers_count_up_in_place() {
    let counting = |align: Align| {
        let mut content = words("1,204", 40.0);
        content.align = align;
        let (mut fx, id) = clip(content);
        let animation = Animation {
            ease: Some(Interpolation::Linear),
            ..Animation::new("count", AnimationSlot::In, at(8))
        };
        let add = Operation::AddAnimations {
            clip: id,
            animations: vec![animation],
        };
        apply(&mut fx.project, add).unwrap();
        fx
    };
    let still = |text: &str| frame(&clip(words(text, 40.0)).0, 0);
    let fx = counting(Align::Center);
    for (n, text) in [(0, "0"), (4, "602"), (8, "1,204"), (9, "1,204")] {
        let [left, top, right, bottom] = ink(&frame(&fx, n));
        let [l, t, r, b] = ink(&still(text));
        for (got, want) in [(left, l), (top, t), (right, r), (bottom, b)] {
            assert!((got - want).abs() <= 1, "{text}: {got} {want}");
        }
    }
    assert_eq!(max_abs_diff(&frame(&fx, 9), &still("1,204")).unwrap(), 0);
    // Digits that end at the right stay there while there are fewer of them.
    let fx = counting(Align::Right);
    let end = ink(&frame(&fx, 8))[2];
    for n in [1, 4, 6] {
        assert!((ink(&frame(&fx, n))[2] - end).abs() <= 3);
    }
}

#[test]
fn fonts_of_the_project_are_used_and_missing_ones_are_named() {
    let text = "தமிழ்";
    let content = TextContent {
        font_family: "Noto Sans Tamil".into(),
        ..words(text, 40.0)
    };
    let (mut fx, _) = clip(content);
    let mut other = words("x", 10.0);
    other.spans = vec![Span {
        font_family: Some("No Such Font".into()),
        ..Span::new(0, 1)
    }];
    let track = fx.overlay_track();
    let lost = fx.clip(track, ClipKind::Text(Box::new(other)), 0, 2, 0);

    let font = concat!(env!("CARGO_MANIFEST_DIR"), "/../fx/tests/fonts/tamil.ttf");
    std::fs::copy(font, fx.media("tamil.ttf")).unwrap();
    fx.asset(AssetKind::Font, "tamil.ttf");
    fx.check();
    reframe_render::text::load_fonts(fx.root(), &fx.project);
    assert!(reframe_render::text::has_font("Noto Sans Tamil"));
    assert!(reframe_fx::text::font_families().contains(&"Noto Sans Tamil".to_owned()));
    let missing = reframe_render::unavailable(&fx.project);
    assert_eq!(missing.len(), 1);
    assert_eq!((missing[0].what, missing[0].clip), ("font", lost));
    assert_eq!(missing[0].id, "No Such Font");
    // Without its font the text is still drawn.
    ink(&frame(&fx, 5));
}

#[test]
fn a_font_that_is_imported_later_replaces_the_stand_in() {
    let content = TextContent {
        font_family: "Reframe Test Emoji".into(),
        ..words("\u{1F600}", 40.0)
    };
    let graphic = node(content.clone(), TextFit::Grow, [60.0, 20.0, 80.0, 60.0]);
    let scenes = [("clip.ttf", clip(content).0), ("graphic.ttf", graphic)];
    // A font is there for the whole process, so both are drawn before the first import.
    let scenes = scenes.map(|(name, fx)| {
        let renderer = fx.renderer();
        let before = renderer.render_frame(&fx.project, at(0)).unwrap();
        (name, fx, renderer, before)
    });
    for (name, mut fx, renderer, before) in scenes {
        let font = concat!(env!("CARGO_MANIFEST_DIR"), "/../fx/tests/fonts/emoji.ttf");
        std::fs::copy(font, fx.media(name)).unwrap();
        fx.asset(AssetKind::Font, name);
        let drawn = renderer.render_frame(&fx.project, at(0)).unwrap();
        assert!(max_abs_diff(&drawn, &before).unwrap() > 0, "{name}");
        assert_eq!(max_abs_diff(&drawn, &frame(&fx, 0)).unwrap(), 0, "{name}");
        // The face of the test font is orange, with nothing blue in it.
        let [left, top, right, bottom] = ink(&drawn);
        let middle = px(
            &drawn,
            ((left + right) / 2) as u32,
            ((top + bottom) / 2) as u32,
        );
        assert!(middle[0] > 200 && middle[2] < 40, "{name}: {middle:?}");
    }
}

#[test]
fn lines_stay_where_they_are_while_numbers_count() {
    let mut content = words("Up 1,204 today", 30.0);
    content.spans = vec![Span {
        scale: Some(1.4),
        ..Span::new(3, 8)
    }];
    let shape = |fx: &Fixture, n: i64| {
        let [_, top, _, bottom] = ink(&frame(fx, n));
        [top, bottom]
    };
    let graphic = node(content.clone(), TextFit::Grow, [30.0, 0.0, 140.0, 100.0]);
    content.area = Some(TextArea {
        width: 140.0,
        height: None,
        vertical: Place::Center,
        fit: TextFit::Grow,
    });
    for (what, mut fx) in [("clip", clip(content).0), ("graphic", graphic)] {
        let still = shape(&fx, 0);
        assert!(still[1] - still[0] > 50, "{what}: two lines");
        let on = &fx.project.timeline.overlay[0].clips[0];
        let mut animation = Animation::new("count", AnimationSlot::In, at(8));
        if let ClipKind::Graphic(graphic) = &on.kind {
            animation.node = Some(graphic.nodes[0].id);
        }
        let add = Operation::AddAnimations {
            clip: on.id,
            animations: vec![animation],
        };
        apply(&mut fx.project, add).unwrap();
        for n in 0..LENGTH {
            let now = shape(&fx, n);
            let near = |i: usize| (now[i] - still[i]).abs() <= 2;
            assert!(near(0) && near(1), "{what} {n}: {now:?} {still:?}");
        }
    }
}
