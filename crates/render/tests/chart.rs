//! Charts, as they are drawn.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::chart::{Chart, ChartKind, Series, State};
use reframe_core::graphic::{Graphic, Node, NodeKind, NodeProperty};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::{Operation, Rgba, apply};
use reframe_engine::testing::max_abs_diff;
use reframe_frame::Frame;

const RED: Rgba = Rgba::new(230, 40, 20, 255);
const LENGTH: i64 = 20;

/// Two red bars of 25 and 100 on a black canvas of 400 by 300.
fn chart() -> Chart {
    let own = Series {
        color: Some(RED),
        values: vec![Some(25.0), Some(100.0)],
        ..Series::new("A")
    };
    let mut chart = Chart::new(ChartKind::Bar, vec!["a".into(), "b".into()], vec![own]);
    chart.style.size = 16.0;
    chart
}

fn scene(chart: Chart) -> (Fixture, Id, Id) {
    let mut fx = Fixture::sized(400, 300);
    let track = fx.overlay_track();
    let node = Node::new(NodeKind::Chart {
        chart: Box::new(chart),
    });
    let graphic = Graphic {
        nodes: vec![node.at(20.0, 20.0, 360.0, 260.0)],
        ..Graphic::new(400.0, 300.0)
    };
    let add = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(graphic)),
        start: at(0),
        duration: at(LENGTH),
        trim_in: at(0),
    };
    let made = apply(&mut fx.project, add).unwrap().created;
    (fx, made[0], made[1])
}

fn frame(fx: &Fixture, n: i64) -> Frame {
    fx.renderer().render_frame(&fx.project, at(n)).unwrap()
}

/// How many red pixels are left and right of the middle of the bars.
fn red(frame: &Frame) -> [usize; 2] {
    let mut found = [0, 0];
    for y in 0..300 {
        for x in 0..400 {
            let p = px(frame, x, y);
            if p[0] > 180 && p[1] < 90 && p[2] < 90 {
                found[usize::from(x > 217)] += 1;
            }
        }
    }
    found
}

#[test]
fn bars_are_as_large_as_their_numbers() {
    let (fx, ..) = scene(chart());
    let [a, b] = red(&frame(&fx, 0));
    assert!(a > 1_000);
    let ratio = b as f64 / a as f64;
    assert!((ratio - 4.0).abs() < 0.15, "{ratio}");
}

#[test]
fn it_grows_with_the_animation_that_draws_things() {
    let (mut fx, clip, node) = scene(chart());
    let full = frame(&fx, 0);
    let grow = Animation {
        node: Some(node),
        ease: Some(Interpolation::Linear),
        ..Animation::new("draw", AnimationSlot::In, at(10))
    };
    let add = Operation::AddAnimations {
        clip,
        animations: vec![grow],
    };
    apply(&mut fx.project, add).unwrap();
    assert_eq!(red(&frame(&fx, 0)), [0, 0]);
    // One bar after another: half way the first is at three quarters and the last at one.
    let (some, all) = (red(&frame(&fx, 5)), red(&full));
    for (i, part) in [0.75, 0.25].into_iter().enumerate() {
        let there = some[i] as f64 / all[i] as f64;
        assert!((there - part).abs() < 0.03, "{i}: {there}");
    }
    assert_eq!(max_abs_diff(&frame(&fx, 12), &full).unwrap(), 0);
}

#[test]
fn keyframes_move_it_to_other_numbers() {
    let mut own = chart();
    own.states = vec![State {
        name: String::new(),
        values: vec![vec![Some(100.0), Some(25.0)]],
    }];
    let (mut fx, clip, node) = scene(own);
    let mut track = KeyframeTrack::default();
    for (n, state) in [(0, 0.0), (10, 1.0)] {
        let key = Keyframe {
            time: at(n),
            value: KeyValue::Number(state),
            interpolation: Interpolation::Linear,
        };
        track.insert(key).unwrap();
    }
    let path = PropertyPath::Node {
        node,
        property: NodeProperty::ChartState,
    };
    fx.clip_mut(clip).keyframes.insert(path, track);
    fx.check();
    let [first, half, last] = [0, 5, 10].map(|n| red(&frame(&fx, n)));
    assert!(first[1] > first[0] * 3 && last[0] > last[1] * 3);
    let even = half[0] as f64 / half[1] as f64;
    assert!((even - 1.0).abs() < 0.05, "{even}");
}

#[test]
fn every_kind_is_drawn_with_its_words() {
    for kind in [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Area,
        ChartKind::Donut,
        ChartKind::Progress,
        ChartKind::Number,
        ChartKind::Table,
        ChartKind::Scatter,
        ChartKind::Race,
    ] {
        let mut own = chart();
        own.kind = kind;
        own.title = "Title".into();
        own.values = true;
        let (fx, ..) = scene(own);
        let drawn = frame(&fx, 0);
        let white = (0..300).flat_map(|y| (0..400).map(move |x| (x, y)));
        let white = white.filter(|(x, y)| px(&drawn, *x, *y)[2] > 200).count();
        assert!(white > 150, "{kind:?}: {white}");
    }
}
