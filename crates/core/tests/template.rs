//! Templates and their controls.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use reframe_core::camera::{Aim, CameraParam, TRAVEL};
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::control::{Control, ControlKind};
use reframe_core::graphic::device::Device;
use reframe_core::graphic::layout::{Moment, Placed};
use reframe_core::graphic::{Graphic, Node, NodeKind};
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{Animation, AnimationSlot, Motions};
use reframe_core::project::{AssetKind, Id};
use reframe_core::property::PropertyPath;
use reframe_core::template::{Template, template, template_ids};
use reframe_core::text::{Span, TextContent};
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_core::{Canvas, OpError, Operation, Project, Rgba, apply};
use serde_json::{Value, json};

/// Letters that are half as wide as high, on lines of 1.2 times their size.
fn measure(text: &TextContent, scale: f64, wrap: f64) -> [f64; 2] {
    let size = text.size * scale;
    let fits = ((wrap / (size * 0.5)).floor() as usize).max(1);
    let (mut lines, mut widest) = (0, 0);
    for paragraph in text.text.split('\n') {
        let mut now = 0;
        lines += 1;
        for word in paragraph.split(' ') {
            // A word that is longer than a line is broken.
            let long = word.chars().count();
            if now > 0 && now + 1 + long > fits {
                lines += 1;
                now = 0;
            }
            lines += long.saturating_sub(1) / fits;
            now += long.min(fits) + usize::from(now > 0);
            widest = widest.max(now.min(fits));
        }
    }
    let line = size * 1.2 * text.line_spacing;
    [widest as f64 * size * 0.5, lines as f64 * line]
}

fn project(size: [u32; 2]) -> Project {
    let canvas = Canvas::new(size[0], size[1], FrameRate::new(30, 1).unwrap());
    Project::new("Templates", canvas).unwrap()
}

fn put(p: &mut Project, template: Template, values: &[(&str, Value)]) -> Result<Id, OpError> {
    let values = values.iter().cloned();
    let values = values.map(|(name, value)| (name.to_owned(), value));
    let add = Operation::AddTemplate {
        track: p.timeline.main.id,
        start: Ticks::ZERO,
        duration: None,
        template: Box::new(template),
        values: values.collect(),
    };
    Ok(apply(p, add)?.created[0])
}

fn clip(p: &Project, id: Id) -> &Clip {
    p.timeline.clip(id).unwrap()
}

fn graphic(p: &Project, id: Id) -> &Graphic {
    match &clip(p, id).kind {
        ClipKind::Graphic(graphic) => graphic,
        _ => panic!("a graphic"),
    }
}

fn value(p: &Project, id: Id, name: &str) -> Value {
    let graphic = graphic(p, id);
    graphic.control_value(graphic.control(name).unwrap())
}

fn set(p: &mut Project, clip: Id, name: &str, value: Value) -> Result<(), OpError> {
    let name = name.to_owned();
    apply(p, Operation::SetControl { clip, name, value }).map(drop)
}

const SHAPES: [[u32; 2]; 3] = [[1920, 1080], [1080, 1920], [1080, 1080]];

#[test]
fn a_card_without_its_picture_has_no_hole() {
    let mut p = project([1920, 1080]);
    let made = put(&mut p, template("end-card").unwrap(), &[]).unwrap();
    let none = BTreeMap::new();
    let rest = Motions::rest();
    let moment = Moment {
        keyframes: &none,
        time: Ticks::ZERO,
        motions: &rest,
    };
    let placed = graphic(&p, made).layout([1920.0, 1080.0], moment, &measure);
    let card = placed.last().unwrap();
    assert_eq!(card.children.len(), 2, "name and address");
    let [_, top, _, bottom] = bounds(card);
    assert!((top + bottom - 1080.0).abs() < 0.01, "in the middle");
}

/// Everything the user can type into, filled with `words`.
fn filled(template: &Template, words: &str) -> Vec<(String, Value)> {
    let controls = template.graphic.controls.iter();
    let filled = controls.filter_map(|control| {
        let value = match control.kind {
            ControlKind::Text {} => json!(words),
            ControlKind::List {} => json!([words, words, words]),
            _ => return None,
        };
        Some((control.name.clone(), value))
    });
    filled.collect()
}

#[test]
fn every_template_stays_inside_of_every_frame() {
    let long = "A much longer piece of text than anybody had in mind when this was made, \
                because people write what they have to say";
    let ids: Vec<&str> = template_ids().collect();
    assert_eq!(ids.len(), 15);
    for id in ids {
        let template = template(id).unwrap();
        assert!(!template.graphic.controls.is_empty(), "{id}");
        for size in SHAPES {
            for words in ["", "A", "Some words", long, &"x".repeat(150)] {
                let mut p = project(size);
                let values = filled(&template, words);
                let values: Vec<_> = values
                    .iter()
                    .map(|(n, v)| (n.as_str(), v.clone()))
                    .collect();
                let made = put(&mut p, template.clone(), &values).unwrap();
                let graphic = graphic(&p, made);
                let canvas = size.map(f64::from);
                let ([w, h], _) = graphic.frame(canvas);
                let none = BTreeMap::new();
                let rest = Motions::rest();
                let moment = Moment {
                    keyframes: &none,
                    time: Ticks::ZERO,
                    motions: &rest,
                };
                for placed in graphic.layout(canvas, moment, &measure) {
                    let [left, top, right, bottom] = bounds(&placed);
                    let inside =
                        left >= -1.0 && top >= -1.0 && right <= w + 1.0 && bottom <= h + 1.0;
                    assert!(
                        inside,
                        "{id} {size:?} {:?}: {left:.0} {top:.0} {right:.0} {bottom:.0}",
                        words.get(..12).unwrap_or(words)
                    );
                }
            }
        }
    }
}

fn bounds(placed: &Placed<'_>) -> [f64; 4] {
    let [w, h] = placed.size;
    let corners = [[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]];
    let corners = corners.map(|corner| placed.local.apply(corner));
    let of = |i: usize, f: fn(f64, f64) -> f64, from: f64| {
        corners.iter().map(|corner| corner[i]).fold(from, f)
    };
    let (low, high) = (f64::INFINITY, f64::NEG_INFINITY);
    [
        of(0, f64::min, low),
        of(1, f64::min, low),
        of(0, f64::max, high),
        of(1, f64::max, high),
    ]
}

#[test]
fn every_control_can_be_used_and_reads_back_what_was_set() {
    for id in template_ids() {
        let mut p = project([1920, 1080]);
        let made = put(&mut p, template(id).unwrap(), &[]).unwrap();
        let controls = graphic(&p, made).controls.clone();
        for control in controls {
            let new = match &control.kind {
                ControlKind::Text {} => json!("New words"),
                ControlKind::List {} => json!(["One", "Two"]),
                ControlKind::Number { min, max } => json!((min + max) / 2.0),
                ControlKind::Color {} => json!("#123456FF accent"),
                ControlKind::Image {} => Value::Null,
                ControlKind::Toggle {} => json!(true),
                ControlKind::Choice { options } => json!(options[1].name),
                ControlKind::Table {} => json!("Label,A\nx,1"),
            };
            set(&mut p, made, &control.name, new.clone()).unwrap();
            assert_eq!(value(&p, made, &control.name), new, "{id} {}", control.name);
            assert!(set(&mut p, made, &control.name, json!({ "a": 1 })).is_err());
        }
    }
}

#[test]
fn a_control_changes_what_it_points_at_and_nothing_else() {
    let mut p = project([1920, 1080]);
    let made = put(&mut p, template("title").unwrap(), &[]).unwrap();
    let headline = graphic(&p, made).control("Headline").unwrap().targets[0].node;
    // Changed by hand: moved, coloured, and one word made heavy.
    let Value::Object(changes) = json!({
        "x": 33.0,
        "kind": { "content": {
            "color": "#010203FF",
            "spans": [{ "from": 5, "to": 13, "weight": 900 }],
        } },
    }) else {
        panic!("an object");
    };
    let update = Operation::UpdateNode {
        clip: made,
        node: headline,
        changes,
    };
    apply(&mut p, update).unwrap();
    let before = graphic(&p, made).node(headline).unwrap().clone();
    set(&mut p, made, "Headline", json!("Your new headline")).unwrap();
    let after = graphic(&p, made).node(headline).unwrap();
    let NodeKind::Text { content, .. } = &after.kind else {
        panic!("a text");
    };
    assert_eq!(content.text, "Your new headline");
    assert_eq!(content.color, Rgba::new(1, 2, 3, 255));
    assert_eq!(
        content.spans,
        [Span {
            weight: Some(900),
            ..Span::new(9, 17)
        }]
    );
    assert_eq!((after.x, after.width), (before.x, before.width));
    // Changing the words by hand shows in the control.
    let Value::Object(changes) = json!({ "kind": { "content": { "text": "By hand" } } }) else {
        panic!("an object");
    };
    let node = headline;
    apply(
        &mut p,
        Operation::UpdateNode {
            clip: made,
            node,
            changes,
        },
    )
    .unwrap();
    assert_eq!(value(&p, made, "Headline"), "By hand");
}

#[test]
fn controls_go_with_copies_and_leave_with_their_nodes() {
    let mut p = project([1920, 1080]);
    let made = put(&mut p, template("title").unwrap(), &[]).unwrap();
    let copies = apply(
        &mut p,
        Operation::DuplicateClip {
            clip: made,
            track: None,
            start: None,
        },
    )
    .unwrap();
    let copy = copies.created[0];
    set(&mut p, copy, "Headline", json!("The copy")).unwrap();
    assert_eq!(value(&p, copy, "Headline"), "The copy");
    assert_eq!(value(&p, made, "Headline"), "Your headline");
    let node = graphic(&p, made).control("Headline").unwrap().targets[0].node;
    apply(&mut p, Operation::DeleteNode { clip: made, node }).unwrap();
    assert!(graphic(&p, made).control("Headline").is_none());
    assert!(graphic(&p, made).control("Line below").is_some());
    let controls = Vec::new();
    apply(
        &mut p,
        Operation::SetControls {
            clip: made,
            controls,
        },
    )
    .unwrap();
    assert!(graphic(&p, made).controls.is_empty(), "a plain graphic");
}

#[test]
fn a_template_of_a_clip_makes_the_same_clip() {
    for id in template_ids() {
        let mut p = project([1920, 1080]);
        let first = put(&mut p, template(id).unwrap(), &[]).unwrap();
        let saved = Template::of(clip(&p, first), "Mine").unwrap();
        let text = serde_json::to_vec(&saved).unwrap();
        let mut other = project([1920, 1080]);
        let second = put(&mut other, Template::parse(&text).unwrap(), &[]).unwrap();
        let (a, b) = (clip(&p, first), clip(&other, second));
        assert_eq!(a.duration, b.duration);
        assert_eq!(a.animations.len(), b.animations.len());
        let looks = |p: &Project, id: Id| {
            let mut graphic = graphic(p, id).clone();
            graphic.controls.clear();
            let mut names = Vec::new();
            graphic.visit(&mut |node| names.push((node.name.clone(), node.x, node.y, node.width)));
            names
        };
        assert_eq!(looks(&p, first), looks(&other, second), "{id}");
    }
}

/// The recording on a screen is chosen anew in every project; the camera goes along and still aims at
/// the same node.
#[test]
fn a_device_and_a_camera_become_a_template() {
    let mut p = project([1920, 1080]);
    let video = Operation::ImportAsset {
        kind: AssetKind::Video,
        path: "media/a.mp4".into(),
        made: None,
    };
    let video = apply(&mut p, video).unwrap().created[0];
    let add = Operation::AddClip {
        track: p.timeline.main.id,
        kind: ClipKind::Media { asset: video },
        start: Ticks::ZERO,
        duration: Ticks(TICKS_PER_SECOND),
        trim_in: Ticks(500),
    };
    let made = apply(&mut p, add).unwrap().created[0];
    let device = Device::default();
    apply(&mut p, Operation::PutOnDevice { clip: made, device }).unwrap();
    let phone = graphic(&p, made).nodes[0].id;
    let travel = Animation {
        aim: Some(Aim {
            from: None,
            to: Some(phone),
        }),
        ..Animation::new(TRAVEL, AnimationSlot::Whole, Ticks(1))
    };
    let zoom = PropertyPath::Camera(CameraParam::Zoom);
    let ops = vec![
        Operation::AddAnimations {
            clip: made,
            animations: vec![travel],
        },
        Operation::SetKeyframe {
            clip: made,
            path: zoom.clone(),
            time: Ticks::ZERO,
            value: 1.5.into(),
            interpolation: Interpolation::Linear,
        },
    ];
    apply(&mut p, Operation::Batch { ops }).unwrap();

    let saved = Template::of(clip(&p, made), "On a phone").unwrap();
    assert!(saved.graphic.assets().is_empty(), "it names no recording");
    let text = serde_json::to_vec(&saved).unwrap();
    let saved = Template::parse(&text).unwrap();
    let mut other = project([1080, 1920]);
    // So that the ids are others.
    other.alloc_id();
    let empty = put(&mut other, saved.clone(), &[]).unwrap();
    let placed = clip(&other, empty);
    let phone = graphic(&other, empty).nodes[0].id;
    assert_eq!(placed.animations[0].aim.unwrap().to, Some(phone));
    assert!(placed.keyframes.contains_key(&zoom));

    let mut again = p.clone();
    let filled = put(&mut again, saved, &[("Screen", json!(video.0))]).unwrap();
    assert_eq!(graphic(&again, filled).assets(), [video]);
}

#[test]
fn a_plain_graphic_gets_controls_for_its_words() {
    let mut p = project([1920, 1080]);
    let text = |words: &str| Node::text(TextContent::new(words)).at(0.0, 0.0, 100.0, 50.0);
    let kind = ClipKind::Graphic(Box::new(Graphic {
        nodes: vec![text("One"), text("Two")],
        ..Graphic::new(1920.0, 1080.0)
    }));
    let add = Operation::AddClip {
        track: p.timeline.main.id,
        kind,
        start: Ticks::ZERO,
        duration: Ticks(TICKS_PER_SECOND),
        trim_in: Ticks::ZERO,
    };
    let made = apply(&mut p, add).unwrap().created[0];
    let saved = Template::of(clip(&p, made), "Mine").unwrap();
    let names: Vec<&str> = saved
        .graphic
        .controls
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["Text", "Text 2"]);
    saved.validate().unwrap();
}

#[test]
fn templates_from_others_are_refused_when_something_is_wrong() {
    let good = serde_json::to_value(template("title").unwrap()).unwrap();
    let with = |change: &dyn Fn(&mut Value)| {
        let mut bad = good.clone();
        change(&mut bad);
        Template::parse(bad.to_string().as_bytes())
    };
    with(&|_| {}).unwrap();
    let bad: [&dyn Fn(&mut Value); 14] = [
        &|t| t["name"] = json!(" "),
        &|t| t["script"] = json!("run me"),
        &|t| t["template_version"] = json!(99),
        &|t| t["template_version"] = json!(0),
        &|t| t["duration"] = json!(-5),
        &|t| t["duration"] = json!(i64::MAX),
        &|t| t["graphic"]["width"] = json!(1e12),
        &|t| t["graphic"]["controls"][0]["targets"][0]["node"] = json!(9999),
        &|t| t["graphic"]["controls"][0]["targets"][0]["field"] = json!("/id"),
        &|t| t["graphic"]["controls"][0]["targets"][0]["field"] = json!("no pointer"),
        &|t| t["graphic"]["controls"][1]["name"] = t["graphic"]["controls"][0]["name"].clone(),
        &|t| t["animations"][0]["node"] = json!(9999),
        &|t| t["animations"][0]["preset"] = json!("no such"),
        &|t| {
            let picture = json!({ "type": "image", "asset": 7 });
            t["graphic"]["nodes"][0]["kind"]["children"][0]["kind"] = picture;
        },
    ];
    for (i, change) in bad.iter().enumerate() {
        assert!(with(change).is_err(), "number {i} is accepted");
    }
    assert!(Template::parse(&vec![b' '; 5_000_000]).is_err());
    assert!(Template::parse("[".repeat(100_000).as_bytes()).is_err());
}

#[test]
fn controls_that_point_at_nonsense_do_nothing() {
    let mut p = project([1920, 1080]);
    let made = put(&mut p, template("title").unwrap(), &[]).unwrap();
    let node = graphic(&p, made).control("Headline").unwrap().targets[0].node;
    let fields = [
        "/kind/content/no_such",
        "/kind/content/text/deeper",
        "/kind/content/size",
        "/fill",
    ];
    for field in fields {
        let controls = vec![Control::new("Odd", ControlKind::Text {}, node, field)];
        apply(
            &mut p,
            Operation::SetControls {
                clip: made,
                controls,
            },
        )
        .unwrap();
        let before = p.clone();
        assert!(set(&mut p, made, "Odd", json!("words")).is_err(), "{field}");
        assert_eq!(p, before);
    }
    assert!(set(&mut p, made, "Not there", json!("words")).is_err());
}
