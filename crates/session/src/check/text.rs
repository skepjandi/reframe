//! Mistakes in titles and captions: where they are, how large, how long, and whether they can be read
//! on what is behind them.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use reframe_core::caption::{CaptionStyle, Cue};
use reframe_core::graphic::{NodeKind, Paint};
use reframe_core::motion::DEAF;
use reframe_core::text::TextContent;
use reframe_core::{Clip, ClipKind, Id, Operation, Project, Rgba, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_fx::text::{FontSource, TextStyle, measure_text};
use reframe_media::CancelToken;
use reframe_render::{CutoutResolver, RenderOptions, Renderer, node_places};

use super::picture::{end, visible};
use super::{Bench, Code, from_seconds, motion, seconds, stop};
use crate::error::Result;
use crate::snapshots::text_box;

/// Kept free on every side, as a share of the canvas.
const MARGIN: f64 = reframe_core::graphic::layout::SAFE_MARGIN;
/// Letters smaller than this share of the shorter side are hard to read on a phone.
const SMALL: f64 = 0.022;
/// Fast readers manage so many letters a second.
const LETTERS: f64 = 24.0;
/// A letter of a script without spaces says as much as so many others.
const DENSE: f64 = 2.4;
/// A title has to be noticed first.
const NOTICED: f64 = 0.6;
/// Two texts may touch, so much of the smaller one may be hidden.
const HIDDEN: f64 = 0.15;
/// Less of a text than this is left in the picture when a camera has moved on from it.
const GONE: f64 = 0.25;
/// The contrast that large letters need, less something, because a picture is never even.
const CONTRAST: f64 = 2.0;
/// The longer side of the pictures that contrast is judged on.
const SIDE: f64 = 480.0;
/// Pictures that are drawn for that, for titles and for captions each.
const LOOKS: usize = 24;
/// Distance of captions from the lower edge, in pixels of the canvas.
const CAPTION_BOTTOM: f64 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Area {
    fn size(&self) -> f64 {
        (self.right - self.left).max(0.0) * (self.bottom - self.top).max(0.0)
    }

    fn common(&self, other: &Area) -> Area {
        Area {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    fn union(&self, other: &Area) -> Area {
        Area {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

/// A title or a caption on the canvas.
struct Shown {
    clip: Option<Id>,
    /// The node of a graphic that holds it.
    node: Option<Id>,
    text: String,
    from: Ticks,
    to: Ticks,
    area: Area,
    /// Height of the letters in pixels of the canvas.
    size: f64,
    color: Rgba,
    /// What is drawn around or behind the letters.
    backing: Option<Rgba>,
    /// Something around it does not show all of it.
    cut: bool,
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let start: String = line.chars().take(40).collect();
    if start.len() < line.len() {
        format!("{start}…")
    } else {
        start
    }
}

pub fn read(
    bench: &mut Bench,
    root: &Path,
    cutout: Option<&Arc<dyn CutoutResolver>>,
    cancel: &CancelToken,
) -> Result<()> {
    let project = bench.project;
    let titles: Vec<Shown> = visible(project)
        .flat_map(|clip| {
            title(project, clip).into_iter().chain(inside(
                project,
                clip,
                bench.pages.contains(&clip.id),
            ))
        })
        .collect();
    let mut cues: Vec<Cue> = project
        .placed_cues()
        .into_iter()
        .map(|placed| placed.cue)
        .collect();
    cues.sort_by_key(|cue| (cue.lane, cue.start));
    let captions: Vec<Shown> = cues
        .iter()
        .filter_map(|cue| caption(project, cue))
        .collect();
    titles.iter().for_each(|shown| place(bench, shown));
    for shown in titles.iter().chain(&captions) {
        size(bench, shown);
        time(bench, shown);
    }
    captions_at_once(bench, &cues);
    let all: Vec<&Shown> = titles.iter().chain(&captions).collect();
    for (index, shown) in titles.iter().enumerate() {
        all[index + 1..]
            .iter()
            .for_each(|other| overlap(bench, shown, other));
    }
    contrast(bench, root, cutout, &titles, false, cancel)?;
    contrast(bench, root, cutout, &captions, true, cancel)?;
    Ok(())
}

/// What is wrong with the words of a still, given as a project: cut off, or one on another.
pub fn of_still(project: &Project, root: &Path, cancel: &CancelToken) -> Result<Vec<String>> {
    let infos = HashMap::new();
    let mut bench = Bench {
        project,
        infos: &infos,
        known: HashMap::new(),
        words: HashMap::new(),
        findings: Vec::new(),
        unchecked: Vec::new(),
        pages: HashSet::new(),
    };
    read(&mut bench, root, None, cancel)?;
    let wrong = [Code::TextCutOff, Code::TextOverlap];
    let found = bench.findings.into_iter();
    let found = found.filter(|finding| wrong.contains(&finding.code));
    Ok(found.map(|finding| finding.message).collect())
}

/// When to look at something that rests in this part of a clip: where a camera move begins and ends,
/// else in the middle.
fn looks(clip: &Clip, (from, to): (Ticks, Ticks)) -> Vec<Ticks> {
    match motion::is_filmed(clip) {
        true => vec![from, Ticks(to.0 - 1)],
        false => vec![Ticks(from.0 + (to.0 - from.0) / 2)],
    }
}

fn title(project: &Project, clip: &Clip) -> Option<Shown> {
    let ClipKind::Text(content) = &clip.kind else {
        return None;
    };
    if content.text.trim().is_empty() || clip.opacity < 0.05 {
        return None;
    }
    // Where it rests, not where it flies in.
    let (backing, color) = (backing(content), content.color);
    let shown = text_box(project, clip, Ticks(clip.duration.0 / 2))?;
    // As far out as a camera takes it.
    let canvas = [project.canvas.width, project.canvas.height].map(f64::from);
    let filmed = looks(clip, (Ticks::ZERO, clip.duration))
        .into_iter()
        .map(|at| {
            let motion = clip.motions(at, DEAF).camera_only();
            (motion.offset(canvas), motion.scale)
        });
    let filmed: Vec<([f64; 2], f64)> = filmed.collect();
    let (sin, cos) = shown.rotation.to_radians().sin_cos();
    let wide = (shown.width * cos).abs() + (shown.height * sin).abs();
    let high = (shown.width * sin).abs() + (shown.height * cos).abs();
    let scale = clip.transform.scale_y.abs();
    Some(Shown {
        clip: Some(clip.id),
        node: None,
        text: content.text.clone(),
        from: clip.start,
        to: end(clip),
        area: {
            let areas = filmed.iter().map(|([x, y], by)| Area {
                left: shown.x + x - wide * by / 2.0,
                top: shown.y + y - high * by / 2.0,
                right: shown.x + x + wide * by / 2.0,
                bottom: shown.y + y + high * by / 2.0,
            });
            areas.reduce(|all, area| all.union(&area))?
        },
        size: content.size * scale,
        color,
        backing,
        cut: false,
    })
}

/// What is drawn around or behind the letters.
pub(super) fn backing(content: &TextContent) -> Option<Rgba> {
    let outline = content
        .stroke
        .filter(|stroke| stroke.width >= content.size * 0.02);
    let background = content
        .background
        .map(|b| b.color)
        .filter(|color| color.a >= 128);
    let shadow = content
        .shadow
        .map(|shadow| shadow.color)
        .filter(|color| color.a >= 128);
    background.or(outline.map(|stroke| stroke.color)).or(shadow)
}

/// The texts inside of a graphic, where each of them rests and as far out as a camera takes it.
fn inside(project: &Project, clip: &Clip, is_page: bool) -> Vec<Shown> {
    let ClipKind::Graphic(graphic) = &clip.kind else {
        return Vec::new();
    };
    let canvas = [
        f64::from(project.canvas.width),
        f64::from(project.canvas.height),
    ];
    let whole = Area {
        left: 0.0,
        top: 0.0,
        right: canvas[0],
        bottom: canvas[1],
    };
    let times = clip.animation_times();
    let texts = motion::leaves(graphic).into_iter().filter_map(|leaf| {
        let NodeKind::Text { content, .. } = &leaf.node.kind else {
            return None;
        };
        let still = is_page.then(|| motion::still(clip, &leaf.chain));
        let (from, to) = match still {
            // It runs by all the time, such as news at the lower edge.
            Some(None) => return None,
            Some(Some(still)) => still,
            None => motion::rest(clip, &times, &leaf.chain),
        };
        if content.text.trim().is_empty() || from >= to {
            return None;
        }
        let mut seen: Option<(Area, f64)> = None;
        let mut cut = false;
        for at in looks(clip, (from, to)) {
            let places = node_places(canvas, clip, at);
            let place = places.iter().find(|place| place.node == leaf.node.id)?;
            let [left, top, right, bottom] = place.area;
            let area = Area {
                left,
                top,
                right,
                bottom,
            };
            // A camera that travels leaves things behind.
            let left_behind =
                motion::is_filmed(clip) && area.common(&whole).size() < area.size() * GONE;
            if place.opacity < 0.05 || left_behind {
                continue;
            }
            cut |= is_page && place.cut.is_some_and(|cut| is_cut(&area, cut));
            seen = Some(match seen {
                Some((known, scale)) => (known.union(&area), scale.max(place.scale)),
                None => (area, place.scale),
            });
        }
        let (area, scale) = seen?;
        Some(Shown {
            clip: Some(clip.id),
            node: Some(leaf.node.id),
            text: content.text.clone(),
            from: Ticks(clip.start.0 + from.0),
            to: Ticks(clip.start.0 + to.0),
            area,
            size: content.size * scale,
            color: match &content.fill {
                Some(Paint::Solid { color }) => *color,
                fill => {
                    let stops = fill.as_ref().and_then(Paint::stops);
                    let first = stops.and_then(<[_]>::first);
                    first.map_or(content.color, |stop| stop.color)
                }
            },
            backing: backing(content),
            cut,
        })
    });
    texts.collect()
}

/// Whether what cuts it takes a part of the letters.
fn is_cut(area: &Area, [left, top, right, bottom]: [f64; 4]) -> bool {
    // Lines are higher than the letters in them.
    let (across, down) = (area.right - area.left, area.bottom - area.top);
    let (across, down) = (across.min(down) * 0.1, down * 0.25);
    area.left < left - across
        || area.right > right + across
        || area.top < top - down
        || area.bottom > bottom + down
}

fn caption(project: &Project, cue: &Cue) -> Option<Shown> {
    let usual = CaptionStyle::default();
    let settings = cue.style.as_ref().unwrap_or(&usual);
    let (width, height) = (
        f64::from(project.canvas.width),
        f64::from(project.canvas.height),
    );
    let style = TextStyle {
        font: match settings.font_family.as_str() {
            "sans-serif" => FontSource::Bundled,
            family => FontSource::Family(family.to_owned()),
        },
        size: settings.size.clamp(1.0, 1024.0) as f32,
        weight: if settings.bold { 700 } else { 400 },
        italic: settings.italic,
        max_width: Some((width * 0.9) as f32),
        ..TextStyle::default()
    };
    let metrics = measure_text(&style, &cue.text).ok()?;
    let (wide, high) = (f64::from(metrics.width), f64::from(metrics.height));
    // Higher lanes stand above the first one, about a caption higher.
    let bottom = height - CAPTION_BOTTOM - f64::from(cue.lane) * (high + 8.0);
    Some(Shown {
        clip: None,
        node: None,
        text: cue.text.clone(),
        from: cue.start,
        to: cue.end,
        area: Area {
            left: (width - wide) / 2.0,
            top: bottom - high,
            right: (width + wide) / 2.0,
            bottom,
        },
        size: settings.size,
        color: settings.color,
        backing: settings.outline_color,
        cut: false,
    })
}

fn clips(shown: &Shown) -> Vec<Id> {
    shown.clip.into_iter().collect()
}

/// Says which layers the last finding is about.
fn name_layers(bench: &mut Bench, shown: &[&Shown]) {
    if let Some(finding) = bench.findings.last_mut() {
        finding.nodes = shown.iter().filter_map(|shown| shown.node).collect();
    }
}

fn place(bench: &mut Bench, shown: &Shown) {
    let canvas = &bench.project.canvas;
    let (width, height) = (f64::from(canvas.width), f64::from(canvas.height));
    let within = |margin: f64| {
        // A pixel for the rounding of the letters.
        let (x, y) = (width * margin - 1.0, height * margin - 1.0);
        let area = &shown.area;
        area.left >= x && area.top >= y && area.right <= width - x && area.bottom <= height - y
    };
    let text = short(&shown.text);
    let (code, message) = if !within(0.0) {
        (
            Code::TextCutOff,
            format!("{text:?} runs over the edge of the picture"),
        )
    } else if shown.cut {
        (
            Code::TextCutOff,
            format!("{text:?} does not fit into the box around it"),
        )
    } else if !within(MARGIN) {
        (
            Code::TextOutsideSafeArea,
            format!("{text:?} is very close to the edge"),
        )
    } else {
        return;
    };
    bench.add(code, (shown.from, shown.to), &clips(shown), message);
    name_layers(bench, &[shown]);
}

fn size(bench: &mut Bench, shown: &Shown) {
    let canvas = &bench.project.canvas;
    let shorter = f64::from(canvas.width.min(canvas.height));
    if shown.size < shorter * SMALL {
        let least = (shorter * SMALL).ceil();
        let (text, size) = (short(&shown.text), shown.size);
        let message =
            format!("{text:?} is {size:.0} pixels high; {least:.0} can be read on a phone");
        bench.add(
            Code::TextTooSmall,
            (shown.from, shown.to),
            &clips(shown),
            message,
        );
        name_layers(bench, &[shown]);
    }
}

/// How long it takes to read a text once.
fn reading(text: &str) -> f64 {
    let dense = |letter: char| matches!(letter, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}');
    let letters = text.chars().filter(|letter| !letter.is_whitespace());
    letters
        .map(|letter| if dense(letter) { DENSE } else { 1.0 })
        .sum::<f64>()
        / LETTERS
}

fn time(bench: &mut Bench, shown: &Shown) {
    let mut needed = reading(&shown.text);
    if shown.clip.is_some() {
        needed = needed.max(NOTICED);
    }
    let there = Ticks(shown.to.0 - shown.from.0);
    if there < from_seconds(needed) {
        let (text, is, needed) = (
            short(&shown.text),
            seconds(there),
            seconds(from_seconds(needed)),
        );
        let message = format!("{text:?} shows for {is} s; reading it takes {needed} s");
        bench.add(
            Code::TextTooBrief,
            (shown.from, shown.to),
            &clips(shown),
            message,
        );
        name_layers(bench, &[shown]);
    }
}

/// `cues` are sorted by lane and time.
fn captions_at_once(bench: &mut Bench, cues: &[Cue]) {
    let frame = bench.project.canvas.frame_rate.ticks_per_frame();
    for pair in cues.windows(2) {
        let [one, next] = pair else { continue };
        if one.lane == next.lane && one.end.0 - next.start.0 > frame.0 {
            let (first, second) = (short(&one.text), short(&next.text));
            let message = format!("the captions {first:?} and {second:?} show at once");
            let span = (next.start, one.end.min(next.end));
            bench.add(Code::CaptionsOverlap, span, &[], message);
        }
    }
}

fn overlap(bench: &mut Bench, one: &Shown, other: &Shown) {
    let both = (one.from.max(other.from), one.to.min(other.to));
    if both.1.0 - both.0.0 < TICKS_PER_SECOND / 10 {
        return;
    }
    let smaller = one.area.size().min(other.area.size());
    if one.area.common(&other.area).size() > smaller * HIDDEN {
        let (first, second) = (short(&one.text), short(&other.text));
        let message = format!("{first:?} and {second:?} are drawn over one another");
        let clips: Vec<Id> = one.clip.into_iter().chain(other.clip).collect();
        bench.add(Code::TextOverlap, both, &clips, message);
        name_layers(bench, &[one, other]);
    }
}

/// Brightness as the eye sees it, from 0 to 1 (WCAG 2).
fn luminance([r, g, b]: [u8; 3]) -> f64 {
    let linear = |value: u8| {
        let value = f64::from(value) / 255.0;
        match value <= 0.04045 {
            true => value / 12.92,
            false => ((value + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn ratio(one: f64, other: f64) -> f64 {
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn rgb(color: Rgba) -> [u8; 3] {
    [color.r, color.g, color.b]
}

/// The share of the picture behind `area` on which `color` cannot be made out.
fn unreadable(picture: &Frame, area: &Area, scale: f64, color: Rgba) -> f64 {
    let letters = luminance(rgb(color));
    let edge = |value: f64, most: u32| (value * scale).round().clamp(0.0, f64::from(most)) as u32;
    let (width, height) = (picture.width(), picture.height());
    let across = edge(area.left, width)..edge(area.right, width);
    let (mut bad, mut all) = (0_u32, 0_u32);
    for y in edge(area.top, height)..edge(area.bottom, height) {
        for [r, g, b, _] in across.clone().filter_map(|x| picture.pixel(x, y)) {
            bad += u32::from(ratio(letters, luminance([r, g, b])) < CONTRAST);
            all += 1;
        }
    }
    f64::from(bad) / f64::from(all.max(1))
}

fn contrast(
    bench: &mut Bench,
    root: &Path,
    cutout: Option<&Arc<dyn CutoutResolver>>,
    texts: &[Shown],
    captions: bool,
    cancel: &CancelToken,
) -> Result<()> {
    let backed = |shown: &&Shown| {
        let letters = luminance(rgb(shown.color));
        let backing = shown.backing.map(|color| luminance(rgb(color)));
        backing.is_none_or(|backing| ratio(letters, backing) < CONTRAST)
    };
    let open: Vec<&Shown> = texts.iter().filter(backed).collect();
    if open.is_empty() {
        return Ok(());
    }
    let project = bench.project;
    let longer = f64::from(project.canvas.width.max(project.canvas.height));
    let scale = (SIDE / longer).clamp(reframe_render::options::MIN_PREVIEW_SCALE, 1.0);
    let options = RenderOptions {
        preview_scale: scale,
        ..RenderOptions::default()
    };
    let renderer = match cutout {
        Some(cutout) => Renderer::with_cutout_resolver(root, options, Arc::clone(cutout))?,
        None => Renderer::new(root, options)?,
    };
    let every = open.len().div_ceil(LOOKS);
    for shown in open.iter().step_by(every) {
        stop(cancel)?;
        let mut behind = project.clone();
        // A title does not stand on itself, and captions are above everything.
        match (shown.clip, shown.node) {
            (Some(clip), Some(node)) => {
                let changes = [("opacity".to_owned(), 0.into())].into_iter().collect();
                let hide = Operation::UpdateNode {
                    clip,
                    node,
                    changes,
                };
                // It is there: the text was read from it.
                let _ = reframe_core::apply(&mut behind, hide);
            }
            (Some(id), None) => {
                for track in &mut behind.timeline.overlay {
                    track.clips.retain(|clip| clip.id != id);
                }
                behind.timeline.main.clips.retain(|clip| clip.id != id);
            }
            (None, _) => behind.captions = Default::default(),
        }
        let middle = Ticks(shown.from.0 + (shown.to.0 - shown.from.0) / 2);
        // What cannot be drawn is a missing file, and told as one.
        let Ok(picture) = renderer.render_frame(&behind, middle) else {
            continue;
        };
        if unreadable(&picture, &shown.area, scale, shown.color) > 0.5 {
            let text = short(&shown.text);
            let message = format!("{text:?} has almost the colour of what is behind it");
            bench.add(
                Code::TextLowContrast,
                (shown.from, shown.to),
                &clips(shown),
                message,
            );
            name_layers(bench, &[shown]);
        }
    }
    if every > 1 {
        let what = if captions { "captions" } else { "titles" };
        let message = format!("the contrast of {what}: one in {every} was looked at");
        bench.unchecked.push(message);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_what_the_standard_says() {
        let white = luminance([255; 3]);
        assert!((ratio(white, luminance([0; 3])) - 21.0).abs() < 1e-9);
        assert!((ratio(white, luminance([0x76; 3])) - 4.54).abs() < 0.01);
        assert_eq!(ratio(white, white), 1.0);
    }

    #[test]
    fn a_dense_script_takes_as_long_for_fewer_letters() {
        assert_eq!(reading("twenty four letters or so....") as i64, 1);
        assert!((reading("十文字の日本語です。") - 1.0).abs() < 0.05);
        assert_eq!(reading("  "), 0.0);
    }

    #[test]
    fn half_a_picture_behind_the_letters_counts_as_half() {
        let mut picture = Frame::filled(10, 10, [255; 4]).unwrap();
        for y in 0..10 {
            for x in 0..5 {
                picture.set_pixel(x, y, [0, 0, 0, 255]);
            }
        }
        let area = Area {
            left: 0.0,
            top: 0.0,
            right: 20.0,
            bottom: 20.0,
        };
        assert_eq!(unreadable(&picture, &area, 0.5, Rgba::WHITE), 0.5);
        let outside = Area {
            left: 30.0,
            top: 30.0,
            right: 40.0,
            bottom: 40.0,
        };
        assert_eq!(unreadable(&picture, &outside, 0.5, Rgba::WHITE), 0.0);
    }
}
