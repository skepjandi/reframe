//! Mistakes in a still: how its layers lie together, what cannot be read or seen, and pictures that are too
//! small. It says nothing about taste.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use reframe_core::graphic::{Graphic, Node, NodeKind};
use reframe_core::text::Align;
use reframe_core::{ClipKind, Id, Operation, Project, Ticks};
use reframe_frame::Frame;
use reframe_media::CancelToken;
use reframe_render::{CutoutResolver, NodePlace, RenderOptions, Renderer, node_places};

use super::{Bench, Code, Measures, Report, brand, sorted, stop, text};
use crate::error::{AppError, Result};
use crate::media::AssetInfo;
use crate::state::EditorState;

/// The longer side of the pictures that are looked at.
const SIDE: f64 = 480.0;
/// Layers that are looked at one by one.
const MOST_LAYERS: usize = 80;
/// So much of the picture covered makes a layer the background.
const GROUND: f64 = 0.9;
/// Edges between these are close, but not the same: parts of the shorter side.
const NEARLY: std::ops::Range<f64> = 0.0015..0.012;
/// Pairs that are named.
const MOST_PAIRS: usize = 5;
/// A difference of brightness between neighbours that the eye takes for an edge.
const EDGE: i32 = 24;
/// Letters over more edges than this are hard to read.
const BUSY: f64 = 0.2;
/// A picture may be shown so much larger than it is.
const ENLARGED: f64 = 1.5;
const FONTS: usize = 2;
const SIZES: usize = 4;
/// How much brighter or darker than the inside the edge of a cutout may be.
const FRINGE: i32 = 50;

/// A still that is ready to be looked over.
pub struct StillCheck {
    project: Arc<Project>,
    revision: u64,
    root: PathBuf,
    infos: HashMap<Id, AssetInfo>,
    cutout: Option<Arc<dyn CutoutResolver>>,
}

struct Layer<'a> {
    node: &'a Node,
    /// Left, top, right and bottom on the canvas.
    area: [f64; 4],
    scale: f64,
}

impl Layer<'_> {
    fn called(&self) -> String {
        let name = match (&self.node.kind, self.node.name.trim()) {
            (NodeKind::Text { content, .. }, _) => &content.text,
            (_, "") => return format!("layer {}", self.node.id),
            (_, name) => name,
        };
        let line = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = line.chars().take(40).collect();
        format!("{short:?}")
    }

    /// Where it begins, its middle and where it ends, so far as the eye takes it for a line: text does that
    /// on the side it is set to, and has no edge above and below.
    fn ends(&self, axis: usize) -> [Option<f64>; 3] {
        let (from, to) = (self.area[axis], self.area[axis + 2]);
        let all = [from, (from + to) / 2.0, to].map(Some);
        let NodeKind::Text { content, .. } = &self.node.kind else {
            return all;
        };
        let [first, middle, last] = all;
        match (axis, content.align) {
            (0, Align::Left) => [first, None, None],
            (0, Align::Center) => [None, middle, None],
            (0, Align::Right) => [None, None, last],
            _ => [None; 3],
        }
    }

    fn is_text(&self) -> bool {
        matches!(self.node.kind, NodeKind::Text { .. })
    }
}

fn brightness(pixel: &[u8; 4]) -> i32 {
    let [r, g, b, _] = pixel.map(i32::from);
    (r * 54 + g * 183 + b * 19) / 256
}

/// The share of an area with an edge in it.
fn edges(picture: &Frame, [left, top, right, bottom]: [f64; 4]) -> f64 {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let pixels = picture.data().as_chunks::<4>().0;
    let side = |value: f64, most: usize| value.round().clamp(0.0, most as f64) as usize;
    let (from, to) = (side(left, w), side(right, w.saturating_sub(1)));
    let (first, last) = (side(top, h), side(bottom, h.saturating_sub(1)));
    let (mut found, mut all) = (0u32, 0u32);
    for y in first..last {
        for x in from..to {
            let at = brightness(&pixels[y * w + x]);
            let across = (at - brightness(&pixels[y * w + x + 1])).abs();
            let down = (at - brightness(&pixels[(y + 1) * w + x])).abs();
            found += u32::from(across.max(down) > EDGE);
            all += 1;
        }
    }
    f64::from(found) / f64::from(all.max(1))
}

/// The share of the soft edge of a cut-out picture that looks like what it was cut from, and not like the
/// thing itself.
fn fringe(picture: &Frame) -> f64 {
    const IN: usize = 4;
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    let pixels = picture.data().as_chunks::<4>().0;
    let (mut odd, mut all) = (0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            let own = &pixels[y * w + x];
            if !(60..=200).contains(&own[3]) {
                continue;
            }
            // The nearest full pixel, up to a few further in.
            let ways = [
                (1i64, 1i64),
                (-1, 1),
                (1, -1),
                (-1, -1),
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
            ];
            let inside = ways.iter().find_map(|(dx, dy)| {
                let x = usize::try_from(x as i64 + dx * IN as i64).ok()?;
                let y = usize::try_from(y as i64 + dy * IN as i64).ok()?;
                let pixel = (x < w && y < h).then(|| &pixels[y * w + x])?;
                (pixel[3] == 255).then_some(pixel)
            });
            if let Some(inside) = inside {
                odd += u32::from((brightness(own) - brightness(inside)).abs() > FRINGE);
                all += 1;
            }
        }
    }
    if all < 40 {
        return 0.0;
    }
    f64::from(odd) / f64::from(all)
}

fn differs(one: &Frame, other: &Frame) -> bool {
    let pairs = one.data().iter().zip(other.data());
    pairs.into_iter().any(|(a, b)| a.abs_diff(*b) > 2)
}

impl EditorState {
    /// Gets a still ready to be looked over.
    pub fn check_still(&self, still: Id) -> Result<StillCheck> {
        let project = self.project();
        let found = project.still(still);
        let found =
            found.ok_or_else(|| AppError::missing(format!("still {still} does not exist")))?;
        let shown = found.as_project(project, None);
        Ok(StillCheck {
            cutout: self.cutout_for(&shown),
            project: Arc::new(shown),
            revision: self.revision(),
            root: self.root(),
            infos: self.assets.all().clone(),
        })
    }
}

impl StillCheck {
    pub fn run(&self, cancel: &CancelToken) -> Result<Report> {
        let mut bench = Bench {
            project: &self.project,
            infos: &self.infos,
            known: HashMap::new(),
            words: HashMap::new(),
            findings: Vec::new(),
            unchecked: Vec::new(),
            pages: std::collections::HashSet::new(),
        };
        text::read(&mut bench, &self.root, self.cutout.as_ref(), cancel)?;
        // Nothing comes or goes in a still.
        bench.findings.retain(|own| own.code != Code::TextTooBrief);
        if let Some(clip) = self.project.timeline.main.clips.first()
            && let ClipKind::Graphic(graphic) = &clip.kind
        {
            self.missing(&mut bench, graphic);
            let canvas = &self.project.canvas;
            let size = [f64::from(canvas.width), f64::from(canvas.height)];
            let places = node_places(size, clip, Ticks::ZERO);
            let layers = layers(graphic, &places);
            type_(&mut bench, &layers);
            brand::of_nodes(&mut bench, graphic);
            let parts = layers.iter().filter(|own| !ground(own, size));
            let parts: Vec<&Layer<'_>> = parts.collect();
            lines(&mut bench, &parts, size);
            margins(&mut bench, &parts, size);
            enlarged(&mut bench, &layers, &self.infos);
            self.seen(&mut bench, clip.id, &layers, cancel)?;
        }
        let (findings, left_out) = sorted(bench.findings);
        Ok(Report {
            revision: self.revision,
            still: self.project.timeline.main.clips.first().map(|clip| clip.id),
            findings,
            left_out,
            measures: Measures::default(),
            reference: None,
            unchecked: bench.unchecked,
        })
    }

    fn missing(&self, bench: &mut Bench, graphic: &Graphic) {
        let mut told = HashSet::new();
        graphic.visit(&mut |node| {
            let NodeKind::Image { asset, .. } = node.kind else {
                return;
            };
            let info = self.infos.get(&asset);
            let gone = info.is_some_and(|info| info.missing || info.error.is_some());
            if gone && told.insert(asset) {
                let message = format!("{} is missing", bench.name(asset));
                bench.about(Code::MissingMedia, &[node.id], message);
            }
        });
    }

    /// Looks at the picture with and without each layer.
    fn seen(
        &self,
        bench: &mut Bench,
        clip: Id,
        layers: &[Layer<'_>],
        cancel: &CancelToken,
    ) -> Result<()> {
        let canvas = &self.project.canvas;
        let longer = f64::from(canvas.width.max(canvas.height));
        let size = [canvas.width, canvas.height].map(f64::from);
        let scale = (SIDE / longer).clamp(reframe_render::options::MIN_PREVIEW_SCALE, 1.0);
        let options = RenderOptions {
            preview_scale: scale,
            ..RenderOptions::default()
        };
        let renderer = match &self.cutout {
            Some(cutout) => {
                Renderer::with_cutout_resolver(&self.root, options, Arc::clone(cutout))?
            }
            None => Renderer::new(&self.root, options)?,
        };
        // What cannot be drawn is a missing file, and told as one.
        let Ok(whole) = renderer.render_frame(&self.project, Ticks::ZERO) else {
            return Ok(());
        };
        for layer in layers.iter().take(MOST_LAYERS) {
            stop(cancel)?;
            let mut without = (*self.project).clone();
            let changes = [("opacity".to_owned(), 0.into())].into_iter().collect();
            let hide = Operation::UpdateNode {
                clip,
                node: layer.node.id,
                changes,
            };
            if reframe_core::apply(&mut without, hide).is_err() {
                continue;
            }
            let Ok(behind) = renderer.render_frame(&without, Ticks::ZERO) else {
                continue;
            };
            // White paper on white is still the paper.
            if !differs(&whole, &behind) && !ground(layer, size) {
                let message = format!(
                    "{} cannot be seen: it is covered, empty or outside",
                    layer.called()
                );
                bench.about(Code::LayerUnseen, &[layer.node.id], message);
                continue;
            }
            if let NodeKind::Text { content, .. } = &layer.node.kind
                && text::backing(content).is_none()
                && edges(&behind, layer.area.map(|v| v * scale)) > BUSY
            {
                let message = format!("{} stands on a busy part of the picture", layer.called());
                bench.about(Code::TextOnBusyPart, &[layer.node.id], message);
            }
        }
        if layers.len() > MOST_LAYERS {
            let message = format!(
                "{} of {} layers one by one",
                layers.len() - MOST_LAYERS,
                layers.len()
            );
            bench.unchecked.push(message);
        }
        self.cutouts(bench, &renderer, layers, cancel)
    }

    fn cutouts(
        &self,
        bench: &mut Bench,
        renderer: &Renderer,
        layers: &[Layer<'_>],
        cancel: &CancelToken,
    ) -> Result<()> {
        let pictures: HashSet<Id> = layers
            .iter()
            .filter(|layer| matches!(layer.node.kind, NodeKind::Image { .. }))
            .map(|layer| layer.node.id)
            .collect();
        if pictures.is_empty() {
            return Ok(());
        }
        let mut odd = Vec::new();
        renderer.parts(&self.project, |parts| {
            let mut open: Vec<&[_]> = vec![parts.placed];
            while let Some(placed) = open.pop() {
                for own in placed {
                    if cancel.is_cancelled() {
                        return Ok(());
                    }
                    open.push(&own.children);
                    if !pictures.contains(&own.node.id) {
                        continue;
                    }
                    let drawn = parts.picture(own, placed, None, false);
                    if let Ok(Some(drawn)) = drawn
                        && fringe(&drawn.frame) > 0.4
                    {
                        odd.push(own.node.id);
                    }
                }
            }
            Ok(())
        })?;
        for layer in layers.iter().filter(|layer| odd.contains(&layer.node.id)) {
            let message = format!("{} has a fringe of its old background", layer.called());
            bench.about(Code::CutoutFringe, &[layer.node.id], message);
        }
        Ok(())
    }
}

fn ground(layer: &Layer<'_>, size: [f64; 2]) -> bool {
    let [left, top, right, bottom] = layer.area;
    let wide = right.min(size[0]) - left.max(0.0);
    let high = bottom.min(size[1]) - top.max(0.0);
    wide.max(0.0) * high.max(0.0) >= GROUND * size[0] * size[1]
}

/// What is drawn by itself, from the bottom to the top: no groups, and nothing that only cuts another.
fn layers<'a>(graphic: &'a Graphic, places: &[NodePlace]) -> Vec<Layer<'a>> {
    let mut nodes = HashMap::new();
    graphic.visit(&mut |node| {
        nodes.insert(node.id, node);
    });
    let mut found = Vec::new();
    for place in places {
        let Some(node) = nodes.get(&place.node) else {
            continue;
        };
        let group = matches!(node.kind, NodeKind::Group { .. }) && node.combined().is_none();
        let marks = matches!(node.kind, NodeKind::Mark(_));
        if !group && !marks && place.opacity > 0.0 {
            found.push(Layer {
                node,
                area: place.area,
                scale: place.scale,
            });
        }
    }
    found
}

/// How many fonts and sizes there are.
fn type_(bench: &mut Bench, layers: &[Layer<'_>]) {
    let mut fonts = BTreeSet::new();
    let mut sizes: Vec<f64> = Vec::new();
    for layer in layers {
        if let NodeKind::Text { content, .. } = &layer.node.kind {
            fonts.insert(content.font_family.as_str());
            let size = content.size * layer.scale;
            if !sizes.iter().any(|known| (known / size - 1.0).abs() < 0.03) {
                sizes.push(size);
            }
        }
    }
    let texts: Vec<Id> = layers
        .iter()
        .filter(|own| own.is_text())
        .map(|own| own.node.id)
        .collect();
    if fonts.len() > FONTS {
        let names = fonts.into_iter().collect::<Vec<_>>().join(", ");
        bench.about(
            Code::TooManyFonts,
            &texts,
            format!("it has more than two fonts: {names}"),
        );
    } else if sizes.len() > SIZES {
        let message = format!("its letters have {} sizes", sizes.len());
        bench.about(Code::TooManyFonts, &texts, message);
    }
}

fn holds(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// Edges and middles that almost lie on one line.
fn lines(bench: &mut Bench, parts: &[&Layer<'_>], size: [f64; 2]) {
    let short = size[0].min(size[1]);
    let mut told = 0;
    for (index, one) in parts.iter().enumerate() {
        for other in &parts[index + 1..] {
            // What stands inside of something else goes by that.
            if holds(one.area, other.area) || holds(other.area, one.area) {
                continue;
            }
            for axis in 0..2 {
                let (a, b) = (one.ends(axis), other.ends(axis));
                let apart = a
                    .iter()
                    .zip(b)
                    .filter_map(|(a, b)| Some((a.as_ref()? - b?).abs()));
                let least = apart.fold(f64::INFINITY, f64::min);
                if !NEARLY.contains(&(least / short)) || told == MOST_PAIRS {
                    continue;
                }
                told += 1;
                let way = if axis == 0 { "across" } else { "down" };
                let message = format!(
                    "{} and {} are almost in one line, {least:.0} pixels apart {way}",
                    one.called(),
                    other.called()
                );
                bench.about(Code::NearlyAligned, &[one.node.id, other.node.id], message);
            }
        }
    }
}

/// The room between what is in the picture and its edges.
fn margins(bench: &mut Bench, parts: &[&Layer<'_>], size: [f64; 2]) {
    // What runs over an edge is meant to.
    let inside = parts.iter().filter(|layer| {
        let [left, top, right, bottom] = layer.area;
        left > 1.0 && top > 1.0 && right < size[0] - 1.0 && bottom < size[1] - 1.0
    });
    let areas: Vec<[f64; 4]> = inside.map(|layer| layer.area).collect();
    if areas.len() < 2 {
        return;
    }
    let short = size[0].min(size[1]);
    for (axis, names) in [(0, "left and right"), (1, "above and below")] {
        let from = areas
            .iter()
            .map(|area| area[axis])
            .fold(f64::INFINITY, f64::min);
        let to = areas.iter().map(|area| area[axis + 2]).fold(0.0, f64::max);
        let (first, last) = (from, size[axis] - to);
        let near = first.max(last) < size[axis] * 0.12;
        if near && (first - last).abs() > (0.02 * short).max(0.35 * first.max(last)) {
            let message = format!("the room {names} differs: {first:.0} and {last:.0} pixels");
            bench.about(Code::UnevenMargins, &[], message);
        }
    }
}

fn enlarged(bench: &mut Bench, layers: &[Layer<'_>], infos: &HashMap<Id, AssetInfo>) {
    for layer in layers {
        let NodeKind::Image { asset, fit, .. } = layer.node.kind else {
            continue;
        };
        let info = infos
            .get(&asset)
            .filter(|info| info.width > 0 && info.height > 0);
        let (Some(info), Some(w), Some(h)) = (info, layer.node.width, layer.node.height) else {
            continue;
        };
        let photo = layer.node.photo.as_deref().cloned().unwrap_or_default();
        let own = photo
            .lie([f64::from(info.width), f64::from(info.height)], [w, h], fit)
            .place;
        let larger = own.a.hypot(own.b).max(own.c.hypot(own.d)) * layer.scale;
        if larger > ENLARGED {
            let message = format!(
                "{} is shown {larger:.1} times larger than it is ({} × {})",
                layer.called(),
                info.width,
                info.height
            );
            bench.about(Code::PictureEnlarged, &[layer.node.id], message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_is_busy_and_a_slope_is_not() {
        let mut stripes = Frame::filled(80, 80, [0, 0, 0, 255]).unwrap();
        let mut slope = stripes.clone();
        for (x, y) in (0..80).flat_map(|y| (0..80).map(move |x| (x, y))) {
            let on = if (x / 3) % 2 == 0 { 230 } else { 20 };
            stripes.set_pixel(x, y, [on, on, on, 255]);
            slope.set_pixel(x, y, [(x * 3) as u8, (y * 3) as u8, 90, 255]);
        }
        let all = [0.0, 0.0, 80.0, 80.0];
        assert!(edges(&stripes, all) > BUSY);
        assert_eq!(edges(&slope, all), 0.0);
        assert_eq!(edges(&stripes, [90.0, 90.0, 120.0, 120.0]), 0.0);
    }

    #[test]
    fn a_white_edge_around_a_dark_thing_is_a_fringe() {
        let disc = |edge: u8| {
            let mut picture = Frame::new(100, 100).unwrap();
            for (x, y) in (0..100).flat_map(|y| (0..100).map(move |x| (x, y))) {
                let far = f64::from(x - 50).hypot(f64::from(y - 50));
                let alpha = ((41.5 - far) / 3.0).clamp(0.0, 1.0) * 255.0;
                let value = if far > 38.0 { edge } else { 30 };
                if alpha > 0.0 {
                    picture.set_pixel(x as u32, y as u32, [value, value, value, alpha as u8]);
                }
            }
            picture
        };
        assert!(fringe(&disc(240)) > 0.9);
        assert_eq!(fringe(&disc(40)), 0.0);
    }
}
