//! Layers to groups. Every layer is a group as large as its composition, with the layer's transform
//! about its anchor; the groups of its parents are around it.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reframe_core::color::Rgba;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::{
    Fit, Graphic, Hold, ImageFit, MAX_NODES, Matte, MatteBy, Node, NodeKind, NodeProperty as P,
    Paint, Pin, Place, TextFit,
};
use reframe_core::keyframe::{Interpolation, KeyValue, Keyframe, KeyframeTrack};
use reframe_core::text::{Align, TextContent};
use reframe_core::visual::BlendMode;
use reframe_core::{Id, TICKS_PER_SECOND, Ticks};
use serde_json::Value;

use super::Notes;
use super::anim::{Anim, Clock, number, track};
use crate::{Imported, VectorError};

const MAX_NAME: usize = 100;
/// Layers and shapes that are looked at, those that draw nothing included.
const MAX_STEPS: usize = 20_000;
const MAX_KEYS: usize = 60_000;
const MAX_PARENTS: usize = 8;
const MAX_INSIDE: usize = 5;
/// As deep as the core takes groups.
const MAX_DEPTH: usize = 15;

pub(super) type Made<T> = Result<T, VectorError>;

pub(super) struct Builder<'a> {
    root: &'a Value,
    /// Files of the archive.
    files: &'a [(String, Vec<u8>)],
    pub notes: Notes,
    pub tracks: Vec<(Id, P, KeyframeTrack<KeyValue>)>,
    pictures: Vec<Vec<u8>>,
    nodes: usize,
    steps: usize,
    keys: usize,
}

/// A composition: its layers, how large it is, and how its time runs.
struct Comp<'a> {
    layers: &'a [Value],
    size: [f64; 2],
    clock: Clock,
    /// Its own frames at which it begins and ends to be seen.
    seen: [f64; 2],
    inside: usize,
}

pub(super) fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

fn on(value: &Value) -> bool {
    value == &Value::Bool(true) || number(value).is_some_and(|value| value != 0.0)
}

pub(super) fn depth(node: &Node) -> usize {
    1 + node.children().iter().map(depth).max().unwrap_or(0)
}

pub(super) fn import(root: &Value, files: &[(String, Vec<u8>)], notes: Notes) -> Made<Imported> {
    let value = |name: &str| number(&root[name]);
    let layers = root["layers"].as_array();
    let layers = layers.ok_or(VectorError::NotReadable("it has no layers"))?;
    let rate = value("fr").filter(|rate| (0.1..=1_000.0).contains(rate));
    let rate = rate.ok_or(VectorError::NotReadable("its frame rate cannot be"))?;
    let (from, to) = (value("ip").unwrap_or(0.0), value("op").unwrap_or(0.0));
    if to <= from || (to - from) / rate > 36_000.0 {
        return Err(VectorError::NotReadable("its length cannot be"));
    }
    let side = |name| value(name).filter(|side| (1.0..=32_768.0).contains(side));
    let size = side("w").zip(side("h"));
    let (width, height) = size.ok_or(VectorError::NotReadable("its size cannot be"))?;
    #[expect(clippy::cast_precision_loss)]
    let second = TICKS_PER_SECOND as f64;
    // 29.97 stands for 30000/1001, and so on; an hour later that is more than a second.
    let whole = rate.round();
    let film = whole * 1_000.0 / 1_001.0;
    let ticks_per_frame = match (rate - film).abs() < 0.006 {
        true => second / whole * 1_001.0 / 1_000.0,
        false => second / rate,
    };
    let mut builder = Builder {
        root,
        files,
        notes,
        tracks: Vec::new(),
        pictures: Vec::new(),
        nodes: 0,
        steps: 0,
        keys: 0,
    };
    let clock = Clock {
        start: -from,
        rate: 1.0,
        ticks_per_frame,
        end: to - from,
    };
    let comp = Comp {
        layers,
        size: [width, height],
        clock,
        seen: [from, to],
        inside: 0,
    };
    let children = builder.comp(&comp)?;
    if children.is_empty() {
        return Err(VectorError::Empty);
    }
    let all = builder.group(children, [width, height], text(root, "nm"), true)?;
    if depth(&all) > MAX_DEPTH {
        return Err(VectorError::TooMuch("it is nested too deeply"));
    }
    let mut graphic = Graphic::new(width, height);
    graphic.fit = Fit::Own;
    graphic.nodes = vec![all];
    #[expect(clippy::cast_possible_truncation)]
    let duration = Ticks(((to - from) * ticks_per_frame).round() as i64);
    Ok(Imported {
        graphic,
        keyframes: builder.tracks,
        duration: Some(duration),
        pictures: builder.pictures,
        notes: builder.notes.into_vec(),
    })
}

impl<'a> Builder<'a> {
    pub fn node(&mut self, kind: NodeKind, name: &str) -> Made<Node> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(VectorError::TooMuch("shapes"));
        }
        let name = name
            .chars()
            .filter(|letter| !letter.is_control())
            .take(MAX_NAME);
        Ok(Node {
            id: Id(self.nodes as u64),
            name: name.collect(),
            pin: Pin {
                x: Hold::Start,
                y: Hold::Start,
            },
            ..Node::new(kind)
        })
    }

    pub fn step(&mut self) -> Made<()> {
        self.steps += 1;
        match self.steps > MAX_STEPS {
            true => Err(VectorError::TooMuch("layers and shapes")),
            false => Ok(()),
        }
    }

    pub fn group(
        &mut self,
        children: Vec<Node>,
        [width, height]: [f64; 2],
        name: &str,
        clip: bool,
    ) -> Made<Node> {
        let kind = NodeKind::Group {
            combine: None,
            stack: None,
            clip,
            children,
        };
        Ok(self.node(kind, name)?.at(0.0, 0.0, width, height))
    }

    /// A property that `usual` describes. Its expression, if it has one, is not run.
    pub fn read(&mut self, property: &Value, usual: &[f64]) -> Made<Anim> {
        if property["x"].is_string() {
            self.notes
                .add("Expressions are programs and were not run; what they move stands still.");
            let anim = Anim::read(property, usual)?;
            return Ok(Anim::still(&anim.sample(f64::MIN)));
        }
        Anim::read(property, usual)
    }

    pub fn keep(
        &mut self,
        node: Id,
        property: P,
        found: Option<KeyframeTrack<KeyValue>>,
    ) -> Made<()> {
        let Some(found) = found else {
            return Ok(());
        };
        self.keys += found.len();
        if self.keys > MAX_KEYS {
            return Err(VectorError::TooMuch("keyframes"));
        }
        self.tracks.push((node, property, found));
        Ok(())
    }

    /// Sets a number of a node, and its keyframes. Returns what it is at the start.
    pub fn number(
        &mut self,
        node: Id,
        property: P,
        anim: &Anim,
        clock: &Clock,
        by: f64,
    ) -> Made<f64> {
        let (min, max) = property.range();
        let value = move |value: f64| (value * by).clamp(min, max);
        let first = |all: &[f64]| all.first().copied().unwrap_or(0.0);
        let keys = track(&[anim], clock, &|parts| {
            KeyValue::Number(value(first(&parts[0])))
        });
        self.keep(node, property, keys)?;
        Ok(value(first(&anim.first(clock))))
    }

    /// Places a group as `transform` says.
    pub fn transform(
        &mut self,
        node: &mut Node,
        transform: &Value,
        clock: &Clock,
        opacity: bool,
    ) -> Made<()> {
        let [width, height] = [node.width, node.height].map(|side| side.unwrap_or(1.0));
        let position = &transform["p"];
        let split = on(&position["s"]);
        let places = match split {
            true => vec![
                self.read(&position["x"], &[0.0])?,
                self.read(&position["y"], &[0.0])?,
            ],
            false => vec![self.read(position, &[0.0, 0.0])?],
        };
        let anchor = self.read(&transform["a"], &[0.0, 0.0])?;
        let scale = self.read(&transform["s"], &[100.0, 100.0])?;
        let turn = match transform.get("rz") {
            Some(turn) => self.read(turn, &[0.0])?,
            None => self.read(&transform["r"], &[0.0])?,
        };
        if ["rx", "ry", "or"].iter().any(|name| {
            Anim::read(&transform[name], &[0.0]).is_ok_and(|anim| {
                anim.moves() || anim.first(clock).iter().any(|value| *value != 0.0)
            })
        }) {
            self.notes.add("Turns in depth (3D) are shown flat.");
        }
        let skew = self.read(&transform["sk"], &[0.0])?;
        if skew.moves() || skew.first(clock)[0] != 0.0 {
            self.notes.add("Slanting (skew) is left out.");
        }
        // The pivot cannot move. Where the anchor does, the place makes up for it.
        let mut pivot = anchor.first(clock);
        pivot.resize(2, 0.0);
        let limit = |at: f64, side: f64| (at / side).clamp(-10.0, 10.0);
        (node.pivot_x, node.pivot_y) = (limit(pivot[0], width), limit(pivot[1], height));
        let fixed = [node.pivot_x * width, node.pivot_y * height];
        let whole = move |parts: &[Vec<f64>]| {
            let [scale, turn, anchor] = [&parts[0], &parts[1], &parts[2]];
            let place = match &parts[3..] {
                [x, y] => [x[0], y[0]],
                rest => [rest[0][0], rest[0][1]],
            };
            let about = Affine::rotate(turn[0])
                .after(Affine::scale(scale[0] / 100.0, scale[1] / 100.0))
                .apply([fixed[0] - anchor[0], fixed[1] - anchor[1]]);
            [0, 1]
                .map(|axis| (place[axis] + about[axis] - fixed[axis]).clamp(-100_000.0, 100_000.0))
        };
        let still = [
            Anim::still(&scale.first(clock)),
            Anim::still(&turn.first(clock)),
        ];
        // With the pivot at the anchor, turning and scaling do not change the place.
        let mut parts = match anchor.moves() || pivot != fixed {
            true => vec![&scale, &turn, &anchor],
            false => vec![&still[0], &still[1], &anchor],
        };
        parts.extend(&places);
        let first: Vec<_> = parts.iter().map(|part| part.first(clock)).collect();
        [node.x, node.y] = whole(&first);
        let keys = track(&parts, clock, &|parts| KeyValue::Point {
            point: whole(parts),
        });
        self.keep(node.id, P::Position, keys)?;

        node.rotation = self.number(node.id, P::Rotation, &turn, clock, 1.0)?;
        for (axis, property) in [P::ScaleX, P::ScaleY].into_iter().enumerate() {
            let value = move |all: &[f64]| (all[axis] / 100.0).clamp(-100.0, 100.0);
            let keys = track(&[&scale], clock, &|parts| {
                KeyValue::Number(value(&parts[0]))
            });
            self.keep(node.id, property, keys)?;
            let first = value(&scale.first(clock));
            match axis {
                0 => node.scale_x = first,
                _ => node.scale_y = first,
            }
        }
        if opacity {
            let opacity = self.read(&transform["o"], &[100.0])?;
            node.opacity = self.number(node.id, P::Opacity, &opacity, clock, 0.01)?;
        }
        Ok(())
    }

    /// The layers of a composition, from the bottom to the top.
    fn comp(&mut self, comp: &Comp<'_>) -> Made<Vec<Node>> {
        let index = |layer: &Value| number(&layer["ind"]);
        let mut made: Vec<(Option<f64>, Option<Node>)> = Vec::new();
        // Which node a layer is cut by: the one before it in the file, or one it names.
        let mut cuts: Vec<(usize, Option<f64>, f64)> = Vec::new();
        for (at, layer) in comp.layers.iter().enumerate() {
            self.step()?;
            let kind = number(&layer["tt"]).unwrap_or(0.0);
            if kind > 0.0 {
                cuts.push((at, number(&layer["tp"]), kind));
            }
            let node = match on(&layer["hd"]) {
                true => None,
                false => self.layer(layer, comp)?,
            };
            made.push((index(layer), node));
        }
        for (at, by, kind) in cuts {
            let place = match by {
                Some(by) => made.iter().position(|(index, _)| *index == Some(by)),
                None => at.checked_sub(1),
            };
            let cutter = place.and_then(|place| made.get(place)?.1.as_ref());
            let usable = cutter
                .filter(|node| node.matte.is_none())
                .map(|node| node.id);
            let Some(cutter) = usable else {
                self.notes
                    .add("A layer that is cut by another one is shown whole.");
                continue;
            };
            let used = made.iter().any(|(_, node)| {
                let mine = made[at].1.as_ref().map(|node| node.id);
                let matte = node.as_ref().and_then(|node| node.matte);
                matte.is_some_and(|matte| Some(matte.node) == mine)
            });
            if used {
                self.notes
                    .add("A layer that is cut by another one is shown whole.");
                continue;
            }
            if let Some(node) = &mut made[at].1 {
                node.matte = Some(Matte {
                    node: cutter,
                    by: match kind >= 3.0 {
                        true => MatteBy::Brightness,
                        false => MatteBy::Alpha,
                    },
                    invert: kind == 2.0 || kind == 4.0,
                });
            }
        }
        // One that only cuts is not seen, also when nothing is cut by it.
        let mut nodes = Vec::with_capacity(made.len());
        for (layer, (_, node)) in comp.layers.iter().zip(made) {
            if let Some(mut node) = node {
                let id = node.id;
                let cuts = nodes
                    .iter()
                    .any(|other: &Node| other.matte.is_some_and(|matte| matte.node == id));
                node.hidden = on(&layer["td"]) && !cuts && !later_cut(comp.layers, layer);
                nodes.push(node);
            }
        }
        nodes.reverse();
        Ok(nodes)
    }

    fn layer(&mut self, layer: &Value, comp: &Comp<'_>) -> Made<Option<Node>> {
        let kind = number(&layer["ty"]).unwrap_or(-1.0);
        let stretch = number(&layer["sr"]).filter(|rate| (0.01..=100.0).contains(rate));
        let stretch = stretch.unwrap_or(1.0);
        let start = number(&layer["st"]).unwrap_or(0.0);
        // Keyframes of a layer count in the time of its composition; what is inside of it, in
        // its own.
        let inner = Clock {
            start: comp.clock.outer(start),
            rate: comp.clock.rate * stretch,
            ..comp.clock
        };
        let mut size = comp.size;
        let from = number(&layer["ip"]).unwrap_or(comp.seen[0]);
        let to = number(&layer["op"]).unwrap_or(comp.seen[1]);
        let content = if kind == 0.0 {
            let side = |name| number(&layer[name]).filter(|side| (1.0..=32_768.0).contains(side));
            size = [side("w").unwrap_or(size[0]), side("h").unwrap_or(size[1])];
            if !layer["tm"].is_null() {
                self.notes
                    .add("A composition whose time is bent runs at its usual speed.");
            }
            let asset = self.asset(layer).map(|asset| &asset["layers"]);
            let Some(layers) = asset.and_then(Value::as_array) else {
                return Ok(None);
            };
            if comp.inside >= MAX_INSIDE {
                return Err(VectorError::TooMuch("compositions inside of each other"));
            }
            self.comp(&Comp {
                layers,
                size,
                clock: inner,
                seen: [(from - start) / stretch, (to - start) / stretch],
                inside: comp.inside + 1,
            })?
        } else if kind == 1.0 {
            self.solid(layer)?.into_iter().collect()
        } else if kind == 2.0 {
            self.picture(layer)?.into_iter().collect()
        } else if kind == 3.0 {
            // It is there for the layers that hang on it.
            return Ok(None);
        } else if kind == 4.0 {
            let shapes = layer["shapes"].as_array();
            let shapes = shapes.map_or(&[][..], Vec::as_slice);
            self.shapes(shapes, &comp.clock, 0, None)?
        } else if kind == 5.0 {
            self.words(layer)?.into_iter().collect()
        } else {
            self.notes.add(match kind {
                6.0 => "The sound in the file is left out; import it as media.",
                13.0 => "The camera is left out.",
                _ => "A kind of layer that is not known is left out.",
            });
            return Ok(None);
        };
        if content.is_empty() {
            return Ok(None);
        }
        for (name, note) in [
            ("ef", "Effects on layers are left out."),
            ("sy", "Layer styles are left out."),
        ] {
            if layer[name].as_array().is_some_and(|all| !all.is_empty()) {
                self.notes.add(note);
            }
        }
        if on(&layer["ddd"]) {
            self.notes.add("Layers in depth (3D) are shown flat.");
        }
        if on(&layer["ao"]) {
            self.notes
                .add("A layer that turns along its way keeps its direction.");
        }
        let content = self.masked(content, layer, comp, size)?;
        let name = text(layer, "nm");
        let mut node = self.group(content, size, name, kind == 0.0)?;
        self.transform(&mut node, &layer["ks"], &comp.clock, true)?;
        node = self.hang(node, layer, comp)?;
        let hides = from > comp.seen[0] || to < comp.seen[1];
        if hides {
            node = self.seen(node, comp, from, to)?;
        }
        node.blend = self.blend(&layer["bm"]);
        Ok(Some(node))
    }

    /// Puts the groups of the layer's parents around it.
    fn hang(&mut self, mut node: Node, layer: &Value, comp: &Comp<'_>) -> Made<Node> {
        let mut parent = number(&layer["parent"]);
        for _ in 0..MAX_PARENTS {
            let Some(index) = parent else {
                return Ok(node);
            };
            let mut layers = comp.layers.iter();
            let Some(found) = layers.find(|layer| number(&layer["ind"]) == Some(index)) else {
                return Ok(node);
            };
            self.step()?;
            let mut around = self.group(vec![node], comp.size, text(found, "nm"), false)?;
            self.transform(&mut around, &found["ks"], &comp.clock, false)?;
            node = around;
            parent = number(&found["parent"]);
        }
        match parent {
            Some(_) => Err(VectorError::TooMuch("layers that hang on each other")),
            None => Ok(node),
        }
    }

    /// A group around `node` that is there only from `from` to `to`.
    fn seen(&mut self, node: Node, comp: &Comp<'_>, from: f64, to: f64) -> Made<Node> {
        let name = node.name.clone();
        let mut around = self.group(vec![node], comp.size, &name, false)?;
        let clock = &comp.clock;
        let there = clock.outer(from) <= 0.0;
        around.opacity = if there { 1.0 } else { 0.0 };
        let mut keys = vec![(Ticks::ZERO, around.opacity)];
        if !there {
            keys.push((clock.ticks(from), 1.0));
        }
        if clock.outer(to) < clock.end {
            keys.push((clock.ticks(to).max(Ticks::ZERO), 0.0));
        }
        keys.dedup_by(|later, earlier| {
            let same = later.0 <= earlier.0;
            if same {
                earlier.1 = later.1;
            }
            same
        });
        if keys.len() > 1 {
            let keys = keys.into_iter().map(|(time, value)| Keyframe {
                time,
                value: KeyValue::Number(value),
                interpolation: Interpolation::Hold,
            });
            self.keep(
                around.id,
                P::Opacity,
                KeyframeTrack::new(keys.collect()).ok(),
            )?;
        }
        Ok(around)
    }

    fn masked(
        &mut self,
        content: Vec<Node>,
        layer: &Value,
        comp: &Comp<'_>,
        size: [f64; 2],
    ) -> Made<Vec<Node>> {
        let Some(masks) = layer["masksProperties"].as_array() else {
            return Ok(content);
        };
        let used: Vec<&Value> = masks
            .iter()
            .filter(|mask| text(mask, "mode") != "n")
            .collect();
        let Some(first) = used.first() else {
            return Ok(content);
        };
        let cuts = |mask: &Value| (text(mask, "mode") == "s") != on(&mask["inv"]);
        let invert = cuts(first);
        let plain = used
            .iter()
            .all(|mask| matches!(text(mask, "mode"), "a" | "s") && cuts(mask) == invert);
        if !plain {
            self.notes
                .add("Masks that are combined in special ways are left out.");
            return Ok(content);
        }
        let mut shapes = Vec::new();
        for mask in used {
            self.step()?;
            let shape = Anim::read(&mask["x"], &[0.0])?;
            if shape.moves() || shape.first(&comp.clock)[0] != 0.0 {
                self.notes.add("Masks are not made larger or smaller.");
            }
            let Some(mut node) = self.outline(&mask["pt"], &comp.clock)? else {
                continue;
            };
            node.fill = Some(Paint::solid(Rgba::WHITE));
            let opacity = self.read(&mask["o"], &[100.0])?;
            node.opacity = self.number(node.id, P::Opacity, &opacity, &comp.clock, 0.01)?;
            shapes.push(node);
        }
        if shapes.is_empty() {
            return Ok(content);
        }
        let by = self.group(shapes, size, "mask", false)?;
        let mut inside = self.group(content, size, "", false)?;
        inside.matte = Some(Matte {
            node: by.id,
            by: MatteBy::Alpha,
            invert,
        });
        Ok(vec![by, inside])
    }

    fn blend(&mut self, value: &Value) -> BlendMode {
        let mode = number(value).unwrap_or(0.0);
        let modes = [
            BlendMode::Normal,
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::Darken,
            BlendMode::Lighten,
            BlendMode::ColorDodge,
            BlendMode::ColorBurn,
            BlendMode::HardLight,
            BlendMode::SoftLight,
            BlendMode::Difference,
            BlendMode::Exclusion,
            BlendMode::Hue,
            BlendMode::Saturation,
            BlendMode::Color,
            BlendMode::Luminosity,
            BlendMode::Add,
        ];
        let known = modes.into_iter().enumerate();
        #[expect(clippy::cast_precision_loss)]
        let found = known.into_iter().find(|(at, _)| *at as f64 == mode);
        found.map(|(_, mode)| mode).unwrap_or_else(|| {
            self.notes
                .add("A way of blending that is not known is left out.");
            BlendMode::Normal
        })
    }

    fn asset(&self, layer: &Value) -> Option<&'a Value> {
        let id = &layer["refId"];
        let mut assets = self.root["assets"].as_array()?.iter();
        assets.find(|asset| !id.is_null() && asset["id"] == *id)
    }

    fn solid(&mut self, layer: &Value) -> Made<Option<Node>> {
        let side = |name| number(&layer[name]).filter(|side| (0.0..=32_768.0).contains(side));
        let Some((width, height)) = side("sw").zip(side("sh")) else {
            return Ok(None);
        };
        let color = serde_json::from_value(layer["sc"].clone()).unwrap_or(Rgba::BLACK);
        let kind = NodeKind::Rectangle { corner_radius: 0.0 };
        let mut node = self.node(kind, "")?.at(0.0, 0.0, width, height);
        node.fill = Some(Paint::solid(color));
        Ok(Some(node))
    }

    fn picture(&mut self, layer: &Value) -> Made<Option<Node>> {
        let Some(asset) = self.asset(layer).cloned() else {
            return Ok(None);
        };
        let path = text(&asset, "p");
        let bytes = match path.strip_prefix("data:") {
            Some(data) => {
                let data = data.split_once(";base64,").map(|(_, data)| data);
                data.and_then(|data| STANDARD.decode(data).ok())
            }
            None => {
                let name = path.rsplit('/').next().unwrap_or(path);
                let mut files = self.files.iter();
                let found = files.find(|(file, _)| file.rsplit('/').next() == Some(name));
                found.map(|(_, bytes)| bytes.clone())
            }
        };
        let known = |bytes: &Vec<u8>| {
            bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(b"\xff\xd8\xff")
        };
        let Some(bytes) = bytes.filter(known) else {
            self.notes
                .add("A picture that is not in the file, or no PNG or JPEG, is left out.");
            return Ok(None);
        };
        let side = |name| number(&asset[name]).filter(|side| (1.0..=32_768.0).contains(side));
        let Some((width, height)) = side("w").zip(side("h")) else {
            return Err(VectorError::NotReadable("a picture has no size"));
        };
        let place = self.pictures.iter().position(|known| *known == bytes);
        let place = place.unwrap_or_else(|| {
            self.pictures.push(bytes);
            self.pictures.len() - 1
        });
        let kind = NodeKind::Image {
            asset: Id(place as u64 + 1),
            fit: ImageFit::Stretch,
            corner_radius: 0.0,
        };
        Ok(Some(self.node(kind, "")?.at(0.0, 0.0, width, height)))
    }

    fn words(&mut self, layer: &Value) -> Made<Option<Node>> {
        let about = &layer["t"];
        let documents = about["d"]["k"].as_array();
        let Some(style) = documents
            .and_then(|all| all.first())
            .map(|first| &first["s"])
        else {
            return Ok(None);
        };
        if documents.is_some_and(|all| all.len() > 1) {
            self.notes.add("A text that changes keeps its first words.");
        }
        if about["a"].as_array().is_some_and(|all| !all.is_empty()) {
            self.notes.add("Animations of single letters are left out.");
        }
        let words = text(style, "t").replace(['\r', '\u{3}'], "\n");
        if words.trim().is_empty() {
            return Ok(None);
        }
        let size = number(&style["s"]).unwrap_or(24.0).clamp(1.0, 4_000.0);
        let mut content = TextContent::new(&words);
        content.size = size;
        let wanted = text(style, "f");
        let mut fonts = self.root["fonts"]["list"].as_array().into_iter().flatten();
        let font = fonts.find(|font| text(font, "fName") == wanted);
        let family = font.map_or(wanted, |font| text(font, "fFamily"));
        if !family.is_empty() && family.chars().count() <= 100 {
            family.clone_into(&mut content.font_family);
            self.notes.add(&format!(
                "It needs the font {family}; without it another one is shown."
            ));
        }
        let cut = font
            .map_or("", |font| text(font, "fStyle"))
            .to_ascii_lowercase();
        content.italic = cut.contains("italic") || cut.contains("oblique");
        let weights = [
            ("light", 300),
            ("medium", 500),
            ("semibold", 600),
            ("bold", 700),
            ("black", 900),
        ];
        let mut weights = weights.into_iter();
        if let Some((_, weight)) = weights.find(|(name, _)| cut.contains(name)) {
            content.weight = weight;
        }
        content.color = color(&style["fc"]).unwrap_or(Rgba::BLACK);
        let (align, hold) = match number(&style["j"]).unwrap_or(0.0) {
            1.0 => (Align::Right, Hold::End),
            2.0 => (Align::Center, Hold::Center),
            _ => (Align::Left, Hold::Start),
        };
        content.align = align;
        content.letter_spacing = number(&style["tr"]).unwrap_or(0.0) / 1_000.0 * size;
        self.notes
            .add("Texts may sit a little higher or lower than in the file.");
        let kind = NodeKind::Text {
            content: Box::new(content),
            fit: TextFit::Grow,
            vertical: Place::Start,
        };
        let mut node = self.node(kind, "")?;
        let corner = |name: &str, axis: usize| number(&style[name][axis]);
        match corner("sz", 0).zip(corner("sz", 1)) {
            Some((width, height)) if width > 0.0 && height > 0.0 => {
                (node.width, node.height) = (Some(width), Some(height));
                node.x = corner("ps", 0).unwrap_or(0.0);
                node.y = corner("ps", 1).unwrap_or(0.0);
            }
            _ => {
                // It stands on its first line; most fonts rise nine tenths of their size.
                node.pin.x = hold;
                node.y = -0.95 * size;
            }
        }
        Ok(Some(node))
    }
}

fn later_cut(layers: &[Value], cutter: &Value) -> bool {
    let index = number(&cutter["ind"]);
    let named = layers
        .iter()
        .any(|layer| index.is_some() && number(&layer["tp"]) == index);
    let mut pairs = layers.windows(2);
    let next = pairs.any(|two| {
        std::ptr::eq(&two[0], cutter) && number(&two[1]["tt"]).is_some_and(|kind| kind > 0.0)
    });
    named || next
}

/// A colour of three or four shares.
pub(super) fn color(value: &Value) -> Option<Rgba> {
    let parts: Vec<f64> = value.as_array()?.iter().filter_map(number).collect();
    (parts.len() >= 3).then(|| shares(&parts, 1.0))
}

pub(super) fn shares(parts: &[f64], opacity: f64) -> Rgba {
    // Some old files count to 255.
    let by = if parts.iter().take(3).any(|part| *part > 1.0) {
        1.0
    } else {
        255.0
    };
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = |value: f64| value.round().clamp(0.0, 255.0) as u8;
    let part = |at: usize| byte(parts.get(at).copied().unwrap_or(0.0) * by);
    Rgba::new(part(0), part(1), part(2), byte(opacity * 255.0))
}
