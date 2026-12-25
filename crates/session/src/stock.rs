//! What the library offers without a download: icons and shapes as graphics, backgrounds that move,
//! and where the sounds of `reframe_audio::library` are kept once they were made.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use reframe_core::graphic::{Cap, Graphic, Hold, Join, Node, NodeKind, Outline, Paint, Pin, Stop};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::{
    AssetKind, Canvas, ClipKind, FrameRate, Id, Operation, Project, Rgba, TICKS_PER_SECOND, Ticks,
    apply,
};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer};
use serde_json::{Value, json};

use crate::bundled;
use crate::error::{AppError, Result};

const ICONS: &str = include_str!("../assets/icons/lucide.json");
/// Of a list: more than anybody scrolls through.
const MAX_FOUND: usize = 240;
/// The side of the square that icons and shapes are drawn in.
const SQUARE: f64 = 24.0;

/// One thing to add.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Item<'a> {
    pub key: &'a str,
    pub name: &'a str,
    /// `icon`, `shape`, `background`, `sound`, `music` or `sticker`.
    pub kind: &'static str,
    pub group: &'a str,
    words: &'a str,
    /// What to draw in a list: SVG path data in a square of 24.
    pub path: Option<&'a str>,
}

struct Icon {
    key: String,
    name: String,
    words: String,
    path: String,
}

fn icons() -> &'static [Icon] {
    static READ: OnceLock<Vec<Icon>> = OnceLock::new();
    READ.get_or_init(|| {
        let all: Vec<[String; 4]> = serde_json::from_str(ICONS).unwrap_or_default();
        let icon = |[id, tags, groups, path]: [String; 4]| {
            let mut name = id.replace('-', " ");
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            Icon {
                key: format!("icon/{id}"),
                name,
                words: format!("{tags} {groups}"),
                path,
            }
        };
        all.into_iter().map(icon).collect()
    })
}

struct Shape {
    key: &'static str,
    name: &'static str,
    words: &'static str,
    path: &'static str,
    /// Drawn as a line instead of filled.
    line: bool,
}

#[rustfmt::skip]
const SHAPES: &[Shape] = &[
    Shape { key: "shape/rectangle", name: "Rectangle", words: "box square bar", path: "M2 5h20v14h-20z", line: false },
    Shape { key: "shape/rounded", name: "Rounded rectangle", words: "box button card", path: "M5 5h14a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3h-14a3 3 0 0 1-3-3v-8a3 3 0 0 1 3-3z", line: false },
    Shape { key: "shape/circle", name: "Circle", words: "round dot", path: "M2 12a10 10 0 1 0 20 0a10 10 0 1 0-20 0z", line: false },
    Shape { key: "shape/ring", name: "Ring", words: "circle mark highlight round", path: "M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0z", line: true },
    Shape { key: "shape/frame", name: "Frame", words: "box border highlight", path: "M3 4h18v16h-18z", line: true },
    Shape { key: "shape/triangle", name: "Triangle", words: "play up", path: "M12 3L22 21H2z", line: false },
    Shape { key: "shape/diamond", name: "Diamond", words: "square turned", path: "M12 2L22 12L12 22L2 12z", line: false },
    Shape { key: "shape/hexagon", name: "Hexagon", words: "six honeycomb", path: "M7 3.34h10L22 12L17 20.66H7L2 12z", line: false },
    Shape { key: "shape/star", name: "Star", words: "rating favourite", path: "M12 2L15.09 8.26L22 9.27L17 14.14L18.18 21.02L12 17.77L5.82 21.02L7 14.14L2 9.27L8.91 8.26z", line: false },
    Shape { key: "shape/arrow", name: "Arrow", words: "point right direction", path: "M2 9h11V4l9 8l-9 8v-5H2z", line: false },
    Shape { key: "shape/line", name: "Line", words: "stroke underline divider", path: "M2 12H22", line: true },
    Shape { key: "shape/bubble", name: "Speech bubble", words: "talk chat quote", path: "M5 3h14a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3h-8l-5 5v-5h-1a3 3 0 0 1-3-3v-8a3 3 0 0 1 3-3z", line: false },
];

#[derive(Clone, Copy)]
enum Look {
    /// One colour runs into the next, and a light wanders over it.
    Gradient,
    Aurora,
    Blobs,
    Spotlight,
    Waves,
    Dots,
    Stripes,
    Rays,
    Rings,
}

struct Background {
    key: &'static str,
    name: &'static str,
    words: &'static str,
    look: Look,
    colors: [Rgba; 3],
}

const fn hex(rgb: u32) -> Rgba {
    Rgba::new((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}

#[rustfmt::skip]
const BACKGROUNDS: &[Background] = &[
    Background { key: "background/gradient", name: "Soft gradient", words: "colour calm plain", look: Look::Gradient, colors: [hex(0x3B4CCA), hex(0x7B2FBE), hex(0xF2A7C3)] },
    Background { key: "background/sunset", name: "Sunset", words: "warm orange gradient", look: Look::Gradient, colors: [hex(0xFF7E5F), hex(0xC43A6B), hex(0xFFD29D)] },
    Background { key: "background/aurora", name: "Aurora", words: "northern lights night green", look: Look::Aurora, colors: [hex(0x07111F), hex(0x1FB89A), hex(0x5B5BD6)] },
    Background { key: "background/nebula", name: "Nebula", words: "space night purple", look: Look::Aurora, colors: [hex(0x0C0718), hex(0xB03A9C), hex(0x3557D4)] },
    Background { key: "background/blobs", name: "Blobs", words: "bubbles liquid friendly", look: Look::Blobs, colors: [hex(0xFDF3E7), hex(0xF9B384), hex(0x86C5D8)] },
    Background { key: "background/spotlight", name: "Spotlight", words: "stage dark product", look: Look::Spotlight, colors: [hex(0x101318), hex(0x3A4660), hex(0x9FB2D8)] },
    Background { key: "background/waves", name: "Waves", words: "sea water layers", look: Look::Waves, colors: [hex(0x0E3B5C), hex(0x1C6E8C), hex(0x59B3B8)] },
    Background { key: "background/dots", name: "Dots", words: "pattern grid paper", look: Look::Dots, colors: [hex(0xF4F1EA), hex(0xC9C2B4), hex(0xC9C2B4)] },
    Background { key: "background/stripes", name: "Stripes", words: "pattern diagonal retro", look: Look::Stripes, colors: [hex(0xF6C945), hex(0xF1B51C), hex(0xF1B51C)] },
    Background { key: "background/rays", name: "Rays", words: "sun comic burst", look: Look::Rays, colors: [hex(0xE4572E), hex(0xF07F54), hex(0xF07F54)] },
    Background { key: "background/rings", name: "Rings", words: "circles radar pulse", look: Look::Rings, colors: [hex(0x151A2E), hex(0x4C6FFF), hex(0x4C6FFF)] },
];

/// Everything there is, in the order of a list.
pub fn items() -> Vec<Item<'static>> {
    let icons = icons().iter().map(|icon| Item {
        key: &icon.key,
        name: &icon.name,
        kind: "icon",
        group: "Icons",
        words: &icon.words,
        path: Some(&icon.path),
    });
    let shapes = SHAPES.iter().map(|shape| Item {
        key: shape.key,
        name: shape.name,
        kind: "shape",
        group: "Shapes",
        words: shape.words,
        path: Some(shape.path),
    });
    let backgrounds = BACKGROUNDS.iter().map(|background| Item {
        key: background.key,
        name: background.name,
        kind: "background",
        group: "Backgrounds",
        words: background.words,
        path: None,
    });
    let sounds = reframe_audio::library::items().map(|sound| Item {
        key: sound.key,
        name: sound.name,
        kind: if sound.loops { "music" } else { "sound" },
        group: sound.group,
        words: sound.words,
        path: None,
    });
    let stickers = bundled::entries("image").map(|(key, name)| Item {
        key,
        name,
        kind: "sticker",
        group: "Stickers",
        words: "",
        path: None,
    });
    let first = shapes.chain(backgrounds).chain(sounds).chain(stickers);
    first.chain(icons).collect()
}

/// Whether this names something that comes with the app, and not a file of the user.
pub fn has(key: &str) -> bool {
    items().iter().any(|item| item.key == key)
}

/// The items of a kind, or of all kinds, in which every word of `query` occurs. Those whose name begins
/// with it come first.
pub fn search(kind: Option<&str>, query: &str, only: Option<&[String]>) -> Vec<Value> {
    let query = query.trim().to_lowercase();
    let wanted: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, Item<'_>)> = items()
        .into_iter()
        .filter(|item| kind.is_none_or(|kind| item.kind == kind))
        .filter(|item| only.is_none_or(|only| only.iter().any(|key| key == item.key)))
        .filter_map(|item| {
            let name = item.name.to_lowercase();
            let about = format!("{name} {} {}", item.group.to_lowercase(), item.words);
            let fits = wanted.iter().all(|word| about.contains(word));
            let rank = match name.strip_prefix(&query) {
                Some("") => 0,
                Some(_) => 1,
                None => 2,
            };
            fits.then_some((rank, item))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    let entry = |(_, item): (u8, Item<'_>)| {
        json!({ "key": item.key, "name": item.name, "kind": item.kind, "group": item.group,
            "path": item.path })
    };
    found.into_iter().take(MAX_FOUND).map(entry).collect()
}

// ---------------------------------------------------------------- graphics

/// A graphic and how its nodes move: the place of the node in the list, and the animation.
pub type Drawn = (Graphic, Vec<(usize, Animation)>);

/// An icon or shape in the middle of a canvas of this size.
pub fn drawn(key: &str, canvas: [f64; 2], color: Option<Rgba>) -> Option<Drawn> {
    let color = color.unwrap_or(Rgba::WHITE);
    let icon = icons().iter().find(|icon| icon.key == key);
    let shape = SHAPES.iter().find(|shape| shape.key == key);
    let (name, path, line) = match (icon, shape) {
        (Some(icon), _) => (icon.name.as_str(), icon.path.as_str(), true),
        (_, Some(shape)) => (shape.name, shape.path, shape.line),
        _ => return None,
    };
    let side = canvas[0].min(canvas[1]) * 0.3;
    let mut node = Node::new(NodeKind::Path {
        data: path.to_owned(),
        view: Some([SQUARE, SQUARE]),
        rule: Default::default(),
    });
    node.name = name.to_owned();
    if line {
        node.stroke = Some(Outline {
            cap: Cap::Round,
            join: Join::Round,
            ..Outline::new(color, side / SQUARE * 2.0)
        });
    } else {
        node.fill = Some(Paint::solid(color));
    }
    let mut graphic = Graphic::new(canvas[0], canvas[1]);
    let at = [(canvas[0] - side) / 2.0, (canvas[1] - side) / 2.0];
    graphic.nodes.push(node.at(at[0], at[1], side, side));
    Some((graphic, Vec::new()))
}

fn looping(preset: &str, seconds: f64, strength: f64, seed: u32) -> Animation {
    Animation {
        strength,
        seed,
        ..Animation::new(
            preset,
            AnimationSlot::Loop,
            Ticks((seconds * TICKS_PER_SECOND as f64) as i64),
        )
    }
}

fn clear(color: Rgba) -> Rgba {
    Rgba { a: 0, ..color }
}

/// A soft round light.
fn glow(color: Rgba, alpha: u8) -> Paint {
    Paint::Radial {
        center: [0.5, 0.5],
        radius: 0.5,
        stops: vec![
            Stop {
                at: 0.0,
                color: Rgba { a: alpha, ..color },
            },
            Stop {
                at: 1.0,
                color: clear(color),
            },
        ],
    }
}

/// A background for a canvas of this size. `colors` replace its own, in order.
pub fn background(key: &str, canvas: [f64; 2], colors: &[Rgba]) -> Option<Drawn> {
    let background = BACKGROUNDS.iter().find(|known| known.key == key)?;
    let color = |n: usize| *colors.get(n).unwrap_or(&background.colors[n]);
    let [w, h] = canvas;
    let (long, short) = (w.max(h), w.min(h));
    let filling = Pin {
        x: Hold::Stretch,
        y: Hold::Stretch,
    };
    let placed = Pin {
        x: Hold::Scale,
        y: Hold::Scale,
    };
    let shape = |name: &str, kind: NodeKind, fill: Paint| Node {
        name: name.to_owned(),
        fill: Some(fill),
        pin: placed,
        ..Node::new(kind)
    };
    let round = |name: &str, fill: Paint| shape(name, NodeKind::Ellipse {}, fill);
    let path = |name: &str, data: String, color: Rgba| {
        let kind = NodeKind::Path {
            data,
            view: None,
            rule: Default::default(),
        };
        shape(name, kind, Paint::solid(color)).at(0.0, 0.0, w, h)
    };
    let ground = |fill: Paint| Node {
        pin: filling,
        ..shape("Ground", NodeKind::Rectangle { corner_radius: 0.0 }, fill).at(0.0, 0.0, w, h)
    };
    let plain = |n: usize| ground(Paint::solid(color(n)));
    let mut graphic = Graphic::new(w, h);
    let mut moves = Vec::new();
    match background.look {
        Look::Gradient => {
            graphic.nodes.push(ground(Paint::Linear {
                from: [0.0, 0.0],
                to: [1.0, 1.0],
                stops: vec![
                    Stop {
                        at: 0.0,
                        color: color(0),
                    },
                    Stop {
                        at: 1.0,
                        color: color(1),
                    },
                ],
            }));
            let size = long * 1.1;
            for (n, at) in [[0.75, 0.2], [0.2, 0.85]].into_iter().enumerate() {
                let (x, y) = (w * at[0] - size / 2.0, h * at[1] - size / 2.0);
                graphic
                    .nodes
                    .push(round("Light", glow(color(2), 120)).at(x, y, size, size));
                moves.push((n + 1, looping("drift", 14.0 + 5.0 * n as f64, 6.0, 0)));
            }
        }
        Look::Aurora => {
            graphic.nodes.push(plain(0));
            for (n, [x, y, tilt]) in [
                [0.15, 0.2, -18.0],
                [0.6, 0.1, 12.0],
                [0.35, 0.45, -8.0],
                [0.8, 0.5, 20.0],
            ]
            .into_iter()
            .enumerate()
            {
                let (wide, high) = (long * 0.95, short * 0.6);
                let mut veil = round("Veil", glow(color(1 + n % 2), 190)).at(
                    w * x - wide / 2.0,
                    h * y - high / 2.0,
                    wide,
                    high,
                );
                veil.rotation = tilt;
                graphic.nodes.push(veil);
                moves.push((n + 1, looping("drift", 11.0 + 3.0 * n as f64, 5.0, 0)));
            }
        }
        Look::Blobs => {
            graphic.nodes.push(plain(0));
            for (n, [x, y, size]) in [
                [0.1, 0.15, 0.9],
                [0.95, 0.35, 0.75],
                [0.2, 0.9, 0.7],
                [0.85, 0.95, 0.95],
            ]
            .into_iter()
            .enumerate()
            {
                let size = short * size;
                graphic
                    .nodes
                    .push(round("Blob", Paint::solid(color(1 + n % 2))).at(
                        w * x - size / 2.0,
                        h * y - size / 2.0,
                        size,
                        size,
                    ));
                moves.push((n + 1, looping("drift", 9.0 + 2.0 * n as f64, 3.0, 0)));
            }
        }
        Look::Spotlight => {
            graphic.nodes.push(plain(0));
            for (n, (size, alpha)) in [(1.7, 255), (0.8, 90)].into_iter().enumerate() {
                let size = long * size;
                graphic
                    .nodes
                    .push(round("Light", glow(color(1 + n), alpha)).at(
                        (w - size) / 2.0,
                        (h - size) / 2.0,
                        size,
                        size,
                    ));
                moves.push((n + 1, looping("pulse", 7.0 + 2.0 * n as f64, 0.6, 0)));
            }
        }
        Look::Waves => {
            graphic.nodes.push(plain(0));
            for (n, [level, high]) in [[0.55, 0.05], [0.7, 0.04], [0.84, 0.03]]
                .into_iter()
                .enumerate()
            {
                // Wider and deeper than the picture, so that moving it shows no edge.
                let (top, swing, step) = (h * level, h * high, w * 0.25);
                let mut data = format!("M{:.1} {top:.1}", -w * 0.25);
                for crest in 0..6 {
                    let up = if crest % 2 == n % 2 { -swing } else { swing };
                    data.push_str(&format!("q{:.1} {up:.1} {step:.1} 0", step / 2.0));
                }
                data.push_str(&format!("V{:.1}H{:.1}z", h * 1.2, -w * 0.25));
                let mix = |a: u8, b: u8| {
                    (f64::from(a) + (f64::from(b) - f64::from(a)) * n as f64 / 2.0) as u8
                };
                let (a, b) = (color(1), color(2));
                let tone = Rgba::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), 255);
                graphic.nodes.push(path("Wave", data, tone));
                moves.push((n + 1, looping("drift", 6.0 + 1.7 * n as f64, 2.0, 0)));
            }
        }
        Look::Dots => {
            graphic.nodes.push(plain(0));
            let (step, r) = (short / 14.0, short / 150.0);
            let (across, down) = ((w / step) as i32 + 3, (h / step) as i32 + 3);
            let mut data = String::new();
            for (x, y) in (-2..across).flat_map(|x| (-2..down).map(move |y| (x, y))) {
                let (x, y) = (f64::from(x) * step - r, f64::from(y) * step);
                let d = 2.0 * r;
                data.push_str(&format!(
                    "M{x:.1} {y:.1}a{r:.1} {r:.1} 0 1 0 {d:.1} 0a{r:.1} {r:.1} 0 1 0 {:.1} 0z",
                    -d
                ));
            }
            graphic.nodes.push(path("Dots", data, color(1)));
            moves.push((1, looping("drift", 12.0, 1.5, 0)));
        }
        Look::Stripes => {
            graphic.nodes.push(plain(0));
            let step = short / 5.0;
            let mut data = String::new();
            let mut x = -h - 2.0 * step;
            while x < w + step {
                let (top, half) = (x + h * 1.2, step / 2.0);
                data.push_str(&format!(
                    "M{x:.1} {:.1}L{top:.1} {:.1}h{half:.1}L{:.1} {:.1}z",
                    h * 1.1,
                    -h * 0.1,
                    x + half,
                    h * 1.1
                ));
                x += step;
            }
            graphic.nodes.push(path("Stripes", data, color(1)));
            moves.push((1, looping("drift", 8.0, 1.0, 0)));
        }
        Look::Rays => {
            graphic.nodes.push(plain(0));
            let (r, middle) = (long * 0.9, long * 0.9);
            let mut data = String::new();
            for ray in 0..12 {
                let point = |turn: f64| {
                    let angle = turn / 24.0 * std::f64::consts::TAU;
                    (middle + r * angle.cos(), middle + r * angle.sin())
                };
                let ((ax, ay), (bx, by)) = (
                    point(f64::from(ray) * 2.0),
                    point(f64::from(ray) * 2.0 + 1.0),
                );
                data.push_str(&format!(
                    "M{middle:.1} {middle:.1}L{ax:.1} {ay:.1}L{bx:.1} {by:.1}z"
                ));
            }
            let size = 2.0 * middle;
            graphic.nodes.push(path("Rays", data, color(1)).at(
                (w - size) / 2.0,
                (h - size) / 2.0,
                size,
                size,
            ));
            moves.push((1, looping("spin", 60.0, 1.0, 0)));
        }
        Look::Rings => {
            graphic.nodes.push(plain(0));
            for n in 0..5 {
                let size = short * (0.3 + 0.35 * f64::from(n));
                let faint = Rgba {
                    a: 200 - 35 * n as u8,
                    ..color(1)
                };
                let mut ring = round("Ring", Paint::solid(clear(color(1)))).at(
                    (w - size) / 2.0,
                    (h - size) / 2.0,
                    size,
                    size,
                );
                ring.stroke = Some(Outline::new(faint, short / 180.0));
                graphic.nodes.push(ring);
                let mut pulse = looping("pulse", 4.0, 0.8, 0);
                pulse.delay = Ticks(i64::from(n) * TICKS_PER_SECOND / 4);
                moves.push((n as usize + 1, pulse));
            }
        }
    }
    Some((graphic, moves))
}

/// What a background looks like after a second, small.
pub(crate) fn picture(name: &str) -> Result<Frame> {
    let canvas = Canvas::new(192, 108, FrameRate::FPS_30);
    let size = [f64::from(canvas.width), f64::from(canvas.height)];
    let drawn = background(&format!("background/{name}"), size, &[]);
    let (graphic, moves) = drawn.ok_or_else(|| AppError::missing("no such background"))?;
    let mut project = Project::new("Background", canvas)?;
    let track = project.timeline.main.id;
    let second = Ticks(TICKS_PER_SECOND);
    let (start, duration) = (Ticks::ZERO, Ticks(5 * TICKS_PER_SECOND));
    let kind = ClipKind::Graphic(Box::new(graphic));
    apply(
        &mut project,
        Operation::AddClip {
            track,
            kind,
            start,
            duration,
            trim_in: start,
        },
    )?;
    let clip = &project.timeline.main.clips[0];
    let nodes: Vec<Id> = match &clip.kind {
        ClipKind::Graphic(graphic) => graphic.nodes.iter().map(|node| node.id).collect(),
        _ => Vec::new(),
    };
    let animations = moves.into_iter().map(|(n, animation)| Animation {
        node: nodes.get(n).copied(),
        ..animation
    });
    let (clip, animations) = (clip.id, animations.collect());
    apply(&mut project, Operation::AddAnimations { clip, animations })?;
    Ok(Renderer::new(".", RenderOptions::default())?.render_frame(&project, second)?)
}

// ---------------------------------------------------------------- sounds

/// The file of a sound or a bundled asset, made now if it was not needed before.
pub fn file(key: &str) -> Result<(PathBuf, AssetKind)> {
    let missing = || AppError::missing(format!("the library has no {key:?}"));
    let Some(made) = reframe_audio::library::render(key) else {
        let (path, kind) = bundled::asset_path(key).ok_or_else(missing)?;
        return match kind.as_str() {
            "image" => Ok((path, AssetKind::Image)),
            "lut" => Ok((path, AssetKind::Lut)),
            _ => Err(missing()),
        };
    };
    let path = sound_place(key).ok_or_else(missing)?;
    if !path.is_file() {
        let sound = made.map_err(|error| AppError::state(error.to_string()))?;
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error| AppError::io(path, error)
        };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(failed(folder))?;
        }
        // Two windows may make it at the same time.
        let part = path.with_extension(format!("{}.part", std::process::id()));
        std::fs::write(&part, reframe_audio::library::wav(&sound)).map_err(failed(&part))?;
        std::fs::rename(&part, &path).map_err(failed(&path))?;
    }
    Ok((path, AssetKind::Audio))
}

/// A folder that looks like a project, so that the engine can play from it.
pub(crate) fn sound_root() -> PathBuf {
    let version = env!("CARGO_PKG_VERSION");
    std::env::temp_dir().join(format!("reframe-sounds-{version}"))
}

fn sound_place(key: &str) -> Option<PathBuf> {
    let name = key.split('/').nth(1)?;
    Some(sound_root().join("media").join(format!("{name}.wav")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_by_name_word_and_group() {
        let keys = |kind, query: &str| -> Vec<String> {
            let found = search(kind, query, None).into_iter();
            found
                .map(|item| item["key"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(keys(Some("icon"), "heart")[0], "icon/heart");
        assert!(keys(None, "money").contains(&"sfx/coin".to_owned()));
        assert!(keys(Some("music"), "").len() >= 12);
        assert!(keys(Some("background"), "NIGHT purple") == ["background/nebula"]);
        assert!(keys(None, "surely nothing like this").is_empty());
        assert!(keys(None, "a").len() <= MAX_FOUND);
        let only = ["shape/star".to_owned()];
        assert_eq!(search(None, "", Some(&only)).len(), 1);
    }

    #[test]
    fn every_key_is_there_once_and_can_be_added() {
        let all = items();
        let keys: std::collections::BTreeSet<&str> = all.iter().map(|item| item.key).collect();
        assert_eq!(keys.len(), all.len());
        assert!(all.iter().filter(|item| item.kind == "icon").count() > 2000);
        for canvas in [[1080.0, 1920.0], [1920.0, 1080.0]] {
            for item in &all {
                let made = match item.kind {
                    "background" => background(item.key, canvas, &[]),
                    "icon" | "shape" => drawn(item.key, canvas, None),
                    _ => continue,
                };
                let (graphic, moves) = made.unwrap_or_else(|| panic!("{}", item.key));
                assert!(
                    graphic.nodes.len() <= 8,
                    "{} is not a few objects",
                    item.key
                );
                assert!(
                    moves.iter().all(|(n, _)| *n < graphic.nodes.len()),
                    "{}",
                    item.key
                );
                // The core takes it, and so does everything that reads a project file.
                let mut project = Project::untitled();
                let track = project.timeline.main.id;
                let kind = ClipKind::Graphic(Box::new(graphic));
                let (start, duration) = (Ticks::ZERO, Ticks(TICKS_PER_SECOND));
                let add = Operation::AddClip {
                    track,
                    kind,
                    start,
                    duration,
                    trim_in: start,
                };
                apply(&mut project, add).unwrap_or_else(|e| panic!("{}: {e}", item.key));
            }
        }
    }

    #[test]
    fn every_background_has_a_picture_of_its_own_that_moves() {
        let mut pictures = std::collections::BTreeSet::new();
        for background in BACKGROUNDS {
            let name = background.key.split('/').nth(1).unwrap();
            let picture = picture(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((picture.width(), picture.height()), (192, 108));
            assert!(
                pictures.insert(picture.data().to_vec()),
                "{name} is another one"
            );
        }
        assert!(picture("nothing").is_err());
    }
}
