//! A kit restyles everything that has a role, and nothing else.
#![allow(clippy::unwrap_used, clippy::panic)]

use reframe_core::brand::{Brand, Feel, Logo, Palette, Type, TypeRole};
use reframe_core::caption::{CaptionStyle, Cue};
use reframe_core::clip::ClipKind;
use reframe_core::color::Role;
use reframe_core::graphic::chart::{Chart, ChartKind, Series};
use reframe_core::graphic::{Graphic, Node, NodeKind, Outline, Paint, Stop};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::project::{Id, TrackKind};
use reframe_core::property::PropertyPath;
use reframe_core::text::{Span, TextContent};
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_core::{Canvas, Operation, Project, Rgba, apply};

const GREY: Rgba = Rgba::new(9, 9, 9, 255);

fn kit(seed: u8, family: &str) -> Brand {
    let color = |part: u8| Rgba::new(seed, part, 255 - seed, 255);
    let font = |weight| Type {
        family: family.to_owned(),
        weight,
    };
    Brand {
        name: format!("Kit {seed}"),
        colors: Palette {
            background: color(10),
            surface: color(20),
            text: color(30),
            muted: color(40),
            accent: color(50),
        },
        heading: font(800),
        body: font(400),
        corner_radius: 12.0,
        stroke_width: 3.0,
        motion: Feel::Calm,
        captions: None,
        logos: Vec::new(),
    }
}

fn set(p: &mut Project, brand: Option<Brand>) -> Operation {
    let brand = brand.map(Box::new);
    apply(p, Operation::SetBrand { brand }).unwrap().inverse
}

/// As it is after it was written to the journal and read again.
fn reread(op: &Operation) -> Operation {
    serde_json::from_str(&serde_json::to_string(op).unwrap()).unwrap()
}

/// A title, a graphic inside a compound clip, moving colours and captions, all with roles.
fn project() -> Project {
    let canvas = Canvas::new(1920, 1080, FrameRate::new(30, 1).unwrap());
    let mut p = Project::new("Brand", canvas).unwrap();
    let track = apply(
        &mut p,
        Operation::AddTrack {
            kind: TrackKind::Overlay,
            index: None,
        },
    );
    let track = track.unwrap().created[0];
    let second = Ticks(TICKS_PER_SECOND);
    let content = TextContent {
        role: Some(TypeRole::Heading),
        color: GREY.with_role(Role::Text),
        spans: vec![Span {
            color: Some(GREY.with_role(Role::Accent)),
            ..Span::new(0, 2)
        }],
        ..TextContent::new("Title")
    };
    let add = Operation::AddText {
        track,
        content,
        start: Ticks::ZERO,
        duration: second,
    };
    let title = apply(&mut p, add).unwrap().created[0];
    let key = |time, role| Keyframe {
        time,
        value: KeyValue::Color {
            color: GREY.with_role(role),
        },
        interpolation: Interpolation::Linear,
    };
    let track_of_color = KeyframeTrack::new(vec![
        key(Ticks::ZERO, Role::Text),
        key(Ticks(TICKS_PER_SECOND / 2), Role::Muted),
    ]);
    p.timeline.overlay[0].clips[0]
        .keyframes
        .insert(PropertyPath::TextColor, track_of_color.unwrap());
    assert_eq!(p.timeline.overlay[0].clips[0].id, title);

    let half_clear = Rgba::new(9, 9, 9, 128).with_role(Role::Surface);
    let card = Node {
        fill: Some(Paint::Linear {
            from: [0.0, 0.0],
            to: [1.0, 1.0],
            stops: vec![
                Stop {
                    at: 0.0,
                    color: half_clear,
                },
                Stop {
                    at: 1.0,
                    color: GREY,
                },
            ],
        }),
        stroke: Some(Outline::new(GREY.with_role(Role::Accent), 2.0)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(0.0, 0.0, 10.0, 10.0)
    };
    let graphic = Graphic {
        nodes: vec![card],
        ..Graphic::new(100.0, 100.0)
    };
    let add = Operation::AddClip {
        track,
        kind: ClipKind::Graphic(Box::new(graphic)),
        start: second,
        duration: second,
        trim_in: Ticks::ZERO,
    };
    let card = apply(&mut p, add).unwrap().created[0];
    apply(&mut p, Operation::CreateCompound { clips: vec![card] }).unwrap();
    let mut cue = Cue::new(Ticks::ZERO, second, "Said");
    cue.style = Some(CaptionStyle {
        role: Some(TypeRole::Body),
        color: GREY.with_role(Role::Text),
        highlight_color: Some(GREY.with_role(Role::Accent)),
        ..CaptionStyle::default()
    });
    apply(&mut p, Operation::AddCue { cue }).unwrap();
    p
}

/// Every colour in the project, as the file has it.
fn colors(p: &Project) -> Vec<String> {
    fn walk(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) if text.starts_with('#') => found.push(text.clone()),
            serde_json::Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            serde_json::Value::Object(map) => map.values().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(p).unwrap();
    value.as_object_mut().unwrap().remove("brand");
    let mut found = Vec::new();
    walk(&value, &mut found);
    found
}

#[test]
fn a_kit_reaches_every_colour_with_a_role_and_no_other() {
    let mut p = project();
    let before = colors(&p);
    let with_role = before.iter().filter(|text| text.contains(' ')).count();
    assert_eq!(with_role, 8);
    let kit = kit(200, "Oswald");
    set(&mut p, Some(kit.clone()));
    let after = colors(&p);
    assert_eq!(after.len(), before.len());
    for (old, new) in before.iter().zip(&after) {
        let (old, new): (Rgba, Rgba) = (old.parse().unwrap(), new.parse().unwrap());
        assert_eq!((old.role, old.a), (new.role, new.a));
        match old.role {
            Some(role) => {
                let wanted = kit.colors.get(role);
                assert_eq!((new.r, new.g, new.b), (wanted.r, wanted.g, wanted.b));
            }
            None => assert_eq!(old, new),
        }
    }
    let ClipKind::Text(title) = &p.timeline.overlay[0].clips[0].kind else {
        panic!("a title");
    };
    assert_eq!((title.font_family.as_str(), title.weight), ("Oswald", 800));
    let style = p.captions.cues[0].style.as_ref().unwrap();
    assert_eq!((style.font_family.as_str(), style.bold), ("Oswald", false));
}

#[test]
fn one_undo_restores_the_project_also_from_the_journal() {
    let mut p = project();
    let plain = p.clone();
    let undo_first = reread(&set(&mut p, Some(kit(200, "Oswald"))));
    let first = p.clone();
    let undo_second = reread(&set(&mut p, Some(kit(90, "Inter"))));
    assert_ne!(p, first);
    apply(&mut p, undo_second).unwrap();
    assert_eq!(p, first);
    // Before the first kit there was none.
    apply(&mut p, undo_first).unwrap();
    assert_eq!(p, plain);
    assert!(p.brand.is_none());
}

#[test]
fn what_is_added_later_follows_the_kit_and_stays_when_it_goes() {
    let mut p = project();
    let kit = kit(77, "Inter");
    set(&mut p, Some(kit.clone()));
    let track = p.timeline.overlay[0].id;
    let content = TextContent {
        role: Some(TypeRole::Body),
        color: GREY.with_role(Role::Accent),
        ..TextContent::new("Later")
    };
    let add = Operation::AddText {
        track,
        content,
        start: Ticks(5 * TICKS_PER_SECOND),
        duration: Ticks(TICKS_PER_SECOND),
    };
    apply(&mut p, add).unwrap();
    let last = |p: &Project| {
        let ClipKind::Text(text) = &p.timeline.overlay[0].clips.last().unwrap().kind else {
            panic!("a text");
        };
        (text.color, text.font_family.clone(), text.weight)
    };
    let accent = kit.colors.accent.with_role(Role::Accent);
    assert_eq!(last(&p), (accent, "Inter".to_owned(), 400));
    let looks = colors(&p);
    set(&mut p, None);
    assert_eq!(colors(&p), looks);
}

#[test]
fn a_kit_from_someone_else_is_checked() {
    let mut p = project();
    let good = kit(1, "Inter");
    let bad: [fn(&mut Brand); 9] = [
        |b| b.name = "  ".into(),
        |b| b.name = "x".repeat(10_000),
        |b| b.colors.accent = GREY.with_role(Role::Text),
        |b| b.colors.background.a = 100,
        |b| b.heading.family = String::new(),
        |b| b.body.weight = 0,
        |b| b.corner_radius = f64::NAN,
        |b| b.stroke_width = -1.0,
        |b| {
            b.logos = vec![Logo {
                name: "Logo".into(),
                asset: Id(999),
            }];
        },
    ];
    let before = p.clone();
    for (i, change) in bad.iter().enumerate() {
        let mut brand = good.clone();
        change(&mut brand);
        let brand = Some(Box::new(brand));
        assert!(apply(&mut p, Operation::SetBrand { brand }).is_err(), "{i}");
        assert_eq!(p, before);
    }
    let mut json = serde_json::to_value(&good).unwrap();
    json["script"] = "run me".into();
    assert!(serde_json::from_value::<Brand>(json).is_err());
}

#[test]
fn every_kit_that_comes_with_reframe_is_valid_and_readable() {
    use reframe_core::brand::{kit, kit_ids};
    let kits: Vec<Brand> = kit_ids().map(|id| kit(id).unwrap()).collect();
    assert_eq!(kits.len(), 8);
    for brand in &kits {
        assert_eq!(brand.hard_to_read(), [], "{}", brand.name);
        let mut p = project();
        set(&mut p, Some(brand.clone()));
        // The style for captions already has the colours and the font of its own kit.
        assert_eq!(p.brand.as_deref(), Some(brand), "{}", brand.name);
    }
    // No two share a background, an accent or a heading.
    let distinct = |of: fn(&Brand) -> String| {
        let all: std::collections::BTreeSet<_> = kits.iter().map(of).collect();
        assert_eq!(all.len(), kits.len());
    };
    distinct(|b| b.colors.background.to_string());
    distinct(|b| b.colors.accent.to_string());
    distinct(|b| b.heading.family.clone());
    assert!(kit("no such kit").is_none());
}

#[test]
fn a_kit_file_is_read_with_care() {
    let good = serde_json::to_vec(&kit(5, "Inter")).unwrap();
    assert_eq!(Brand::parse(&good).unwrap(), kit(5, "Inter"));
    let mut with_logo = kit(5, "Inter");
    with_logo.logos = vec![Logo {
        name: "Logo".into(),
        asset: Id(1),
    }];
    let with_logo = serde_json::to_vec(&with_logo).unwrap();
    let huge = vec![b' '; 100_000];
    let deep = "[".repeat(50_000);
    for bad in [
        &b""[..],
        b"{}",
        b"null",
        &good[..40],
        &with_logo,
        &huge,
        deep.as_bytes(),
    ] {
        assert!(Brand::parse(bad).is_err());
    }
}

#[test]
fn a_chart_follows_the_kit_where_it_has_roles() {
    let first = Series {
        color: Some(Rgba::WHITE.with_role(Role::Accent)),
        ..Series::new("A")
    };
    let second = Series {
        color: Some(GREY),
        ..Series::new("B")
    };
    let mut chart = Chart::new(ChartKind::Bar, vec!["a".into()], vec![first, second]);
    for series in &mut chart.series {
        series.values = vec![Some(1.0)];
    }
    chart.style.role = Some(TypeRole::Body);
    chart.style.color = Rgba::WHITE.with_role(Role::Text);
    let node = NodeKind::Chart {
        chart: Box::new(chart),
    };
    let mut p = project();
    let add = Operation::AddClip {
        track: p.timeline.overlay[0].id,
        kind: ClipKind::Graphic(Box::new(Graphic {
            nodes: vec![Node::new(node).at(0.0, 0.0, 100.0, 100.0)],
            ..Graphic::new(200.0, 200.0)
        })),
        start: Ticks(100 * TICKS_PER_SECOND),
        duration: Ticks(TICKS_PER_SECOND),
        trim_in: Ticks::ZERO,
    };
    let clip = apply(&mut p, add).unwrap().created[0];
    let brand = kit(77, "Lora");
    set(&mut p, Some(brand.clone()));
    let ClipKind::Graphic(graphic) = &p.timeline.clip(clip).unwrap().kind else {
        panic!("a graphic");
    };
    let NodeKind::Chart { chart } = &graphic.nodes[0].kind else {
        panic!("a chart");
    };
    let role = |role| Some(brand.colors.get(role).with_role(role));
    assert_eq!(chart.series[0].color, role(Role::Accent));
    assert_eq!(chart.series[1].color, Some(GREY));
    assert_eq!(Some(chart.style.color), role(Role::Text));
    assert_eq!(chart.style.font_family, "Lora");
}

#[test]
fn a_page_follows_the_kit_by_the_names_of_its_variables() {
    let mut p = Project::new(
        "Pages",
        Canvas::new(1920, 1080, reframe_core::FrameRate::FPS_30),
    )
    .unwrap();
    let track = Operation::AddTrack {
        kind: reframe_core::TrackKind::Overlay,
        index: None,
    };
    let track = apply(&mut p, track).unwrap().created[0];
    let html = "<meta name=\"size\" content=\"1920x1080\"><style>:root { --brand-accent: red; \
                --font-heading: serif; --own: red; } p { color: var(--brand-accent); }</style><p>Hi</p>";
    let add = Operation::AddClip {
        track,
        kind: reframe_core::ClipKind::Page(Box::new(reframe_core::page::Page::new(html))),
        start: reframe_core::Ticks::ZERO,
        duration: reframe_core::Ticks::from_secs(2).unwrap(),
        trim_in: reframe_core::Ticks::ZERO,
    };
    let clip = apply(&mut p, add).unwrap().created[0];
    let text = |p: &Project| match &p.timeline.clip(clip).unwrap().kind {
        reframe_core::ClipKind::Page(page) => page.html().to_owned(),
        _ => String::new(),
    };
    let undo = set(&mut p, Some(kit(7, "Oswald")));
    let branded = html
        .replace("--brand-accent: red", "--brand-accent: #0732F8")
        .replace("--font-heading: serif", "--font-heading: \"Oswald\"");
    assert_eq!(text(&p), branded);
    apply(&mut p, undo).unwrap();
    assert_eq!(text(&p), html);
}
