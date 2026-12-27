//! The cut as an [OpenTimelineIO](https://opentimeline.io) file, for other editors, and a list of what
//! could not go along.
//!
//! What the format has a place for is carried: tracks, cuts, gaps, transitions, constant speed, still
//! frames, nested timelines, markers and names. The rest of what a clip has is written below
//! `metadata.reframe`, which other programs keep and ignore.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use crate::audio::AudioProps;
use crate::clip::{Clip, ClipKind};
use crate::color::Rgba;
use crate::project::{Asset, AssetKind, Id, Project, Timeline, Track};
use crate::time::{FrameRate, Ticks};
use crate::visual::{Adjustments, BlendMode, Transform, Transition};

const MAX_NAME: usize = 60;

/// Something of the project that other editors do not get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loss {
    Text,
    Graphics,
    AdjustmentLayers,
    Captions,
    Placement,
    Opacity,
    Keyframes,
    Animations,
    Looks,
    Masks,
    Repairs,
    TransitionKind,
    SpeedCurves,
    Reversed,
    Sound,
    SoundEffects,
    MissingFiles,
    TooShort,
}

impl Loss {
    /// For people.
    pub fn text(self) -> &'static str {
        match self {
            Loss::Text => "Text: an empty clip with the words as its name keeps the place",
            Loss::Graphics => "Graphics: an empty clip keeps the place",
            Loss::AdjustmentLayers => "Adjustment layers",
            Loss::Captions => "Captions: export them as SRT and import that as well",
            Loss::Placement => "Position, size, rotation, crop and flips",
            Loss::Opacity => "Opacity and blend modes",
            Loss::Keyframes => "Keyframes",
            Loss::Animations => "Animations",
            Loss::Looks => "Effects, filters and colour adjustments",
            Loss::Masks => "Masks, green screen and cutouts",
            Loss::Repairs => "Stabilization, deflicker, smooth slow motion and motion blur",
            Loss::TransitionKind => "The kind of a transition: it became a dissolve",
            Loss::SpeedCurves => "Speed curves: the clip plays at its average speed",
            Loss::Reversed => "Reversed clips: check that the other editor plays them backwards",
            Loss::Sound => "Volume, pan and fades of sound",
            Loss::SoundEffects => "Voice effects, noise reduction and other sound processing",
            Loss::MissingFiles => "Clips whose file is not in the project any more",
            Loss::TooShort => "Clips shorter than one frame",
        }
    }
}

/// What goes along as finished, transparent clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Draw {
    Nothing,
    /// Text, graphics and stickers.
    Graphics,
    /// Also every clip with something that other editors do not get.
    Effects,
}

impl Draw {
    pub const ALL: [Draw; 3] = [Draw::Nothing, Draw::Graphics, Draw::Effects];

    pub fn name(self) -> &'static str {
        match self {
            Draw::Nothing => "nothing",
            Draw::Graphics => "graphics",
            Draw::Effects => "effects",
        }
    }

    pub fn parse(name: &str) -> Option<Draw> {
        Draw::ALL.into_iter().find(|draw| draw.name() == name)
    }
}

/// The clips of the main timeline that have to be drawn. Those with a transition are left out: a
/// drawn clip ends where the clip does, and a transition needs what comes after.
pub fn to_draw(project: &Project, draw: Draw) -> Vec<Id> {
    let timeline = &project.timeline;
    let tracks = std::iter::once(&timeline.main).chain(&timeline.overlay);
    let clips = tracks
        .filter(|track| !track.hidden)
        .flat_map(|track| &track.clips);
    let needs = |clip: &&Clip| match clip.kind {
        ClipKind::Effect => false,
        ClipKind::Text(_) | ClipKind::Graphic(_) | ClipKind::Page(_) | ClipKind::Sticker { .. } => {
            true
        }
        _ => draw == Draw::Effects && losses(clip, Half::Picture).next().is_some(),
    };
    let alone = |clip: &&Clip| clip.transition_in.is_none() && clip.transition_out.is_none();
    clips
        .filter(|clip| draw != Draw::Nothing && alone(clip) && needs(clip))
        .map(|clip| clip.id)
        .collect()
}

/// How often something was lost, and where first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lost {
    pub what: Loss,
    pub count: usize,
    pub first: Ticks,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub timeline: Value,
    pub lost: Vec<Lost>,
}

/// The address of a file on this computer, with everything but plain letters escaped.
pub fn file_url(path: &Path) -> String {
    let mut path = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        path = path.replace('\\', "/");
    }
    // `C:/x` needs a slash before it, a network share has two.
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let mut url = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => {
                url.push(char::from(byte));
            }
            // Writing to a string cannot fail.
            _ => drop(write!(url, "%{byte:02X}")),
        }
    }
    url
}

/// `url` says where the file of an asset is, as an address other programs can open. `drawn` has the
/// addresses of finished clips that are used instead of the originals (see [`to_draw`]).
pub fn write(
    project: &Project,
    url: &dyn Fn(&Asset) -> String,
    drawn: &BTreeMap<Id, String>,
) -> Written {
    let mut writer = Writer {
        project,
        url,
        drawn,
        rate: project.canvas.frame_rate,
        at: Ticks::ZERO,
        lost: BTreeMap::new(),
    };
    let mut stack = writer.stack(&project.timeline, &project.name);
    stack["markers"] = project
        .markers
        .iter()
        .map(|marker| {
            json!({
                "OTIO_SCHEMA": "Marker.2",
                "name": marker.label,
                "color": color_name(marker.color),
                "marked_range": writer.range(writer.frame(marker.time) as f64, 0),
                "metadata": {},
            })
        })
        .collect();
    let cues = project.placed_captions().cues;
    if let Some(first) = cues.iter().map(|cue| cue.start).min() {
        writer.lost.insert(Loss::Captions, (cues.len(), first));
    }
    let lost = writer.lost.into_iter();
    Written {
        timeline: json!({
            "OTIO_SCHEMA": "Timeline.1",
            "name": project.name,
            "global_start_time": null,
            "tracks": stack,
            "metadata": { "reframe": {
                "width": project.canvas.width,
                "height": project.canvas.height,
            } },
        }),
        lost: lost
            .map(|(what, (count, first))| Lost { what, count, first })
            .collect(),
    }
}

struct Writer<'a> {
    project: &'a Project,
    url: &'a dyn Fn(&Asset) -> String,
    drawn: &'a BTreeMap<Id, String>,
    rate: FrameRate,
    /// Where the timeline that is being written begins in the whole one.
    at: Ticks,
    lost: BTreeMap<Loss, (usize, Ticks)>,
}

/// Which half of a track is written: other editors keep the sound of a video on a track of its own.
#[derive(Clone, Copy, PartialEq)]
enum Half {
    Picture,
    Sound,
}

impl Writer<'_> {
    fn lose(&mut self, what: Loss, clip: &Clip) {
        let at = Ticks(self.at.0.saturating_add(clip.start.0));
        let entry = self.lost.entry(what).or_insert((0, at));
        *entry = (entry.0 + 1, entry.1.min(at));
    }

    /// The nearest frame.
    fn frame(&self, time: Ticks) -> i64 {
        let half = self.rate.ticks_per_frame().0 / 2;
        self.rate.frame_index(Ticks(time.0.saturating_add(half)))
    }

    fn time(&self, frames: f64) -> Value {
        json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": self.rate.as_f64(), "value": frames })
    }

    fn range(&self, start: f64, frames: i64) -> Value {
        json!({ "OTIO_SCHEMA": "TimeRange.1", "start_time": self.time(start),
            "duration": self.time(frames as f64) })
    }

    /// Tracks from the bottom up, as the format wants them.
    fn stack(&mut self, timeline: &Timeline, name: &str) -> Value {
        let solo = timeline.audio.iter().any(|track| track.solo);
        let pictures: Vec<&Track> = std::iter::once(&timeline.main)
            .chain(timeline.overlay.iter().rev())
            .collect();
        let mut tracks = Vec::new();
        for (n, track) in pictures.iter().enumerate() {
            let clips = self.children(track, Half::Picture);
            let name = format!("Video {}", n + 1);
            tracks.push(written_track(&name, "Video", clips, !track.hidden));
        }
        let mut sounds = 0;
        let mut sound = |clips: Vec<Value>, on: bool| {
            sounds += 1;
            written_track(&format!("Audio {sounds}"), "Audio", clips, on)
        };
        for track in &pictures {
            if track.clips.iter().any(|clip| self.has_sound(clip)) {
                let clips = self.children(track, Half::Sound);
                tracks.push(sound(clips, !track.muted));
            }
        }
        for track in &timeline.audio {
            let clips = self.children(track, Half::Sound);
            tracks.push(sound(clips, !track.muted && (track.solo || !solo)));
        }
        json!({
            "OTIO_SCHEMA": "Stack.1",
            "name": name,
            "source_range": null,
            "effects": [],
            "markers": [],
            "enabled": true,
            "children": tracks,
            "metadata": {},
        })
    }

    fn asset(&self, id: Id) -> Option<&Asset> {
        self.project.asset(id)
    }

    /// Whether a clip on a picture track is heard. A nested timeline brings its own sound tracks.
    fn has_sound(&self, clip: &Clip) -> bool {
        let ClipKind::Media { asset } = clip.kind else {
            return false;
        };
        let has = |asset: &Asset| {
            asset.kind == AssetKind::Video && asset.facts.as_ref().is_none_or(|f| f.has_audio)
        };
        !clip.audio.mute && self.asset(asset).is_some_and(has)
    }

    fn children(&mut self, track: &Track, half: Half) -> Vec<Value> {
        let mut children = Vec::new();
        let mut end = 0;
        let mut leaving: Option<&Transition> = None;
        for clip in &track.clips {
            let from = self.frame(clip.start);
            let to = self.frame(Ticks(clip.start.0.saturating_add(clip.duration.0)));
            if to <= from {
                self.lose(Loss::TooShort, clip);
                continue;
            }
            let entering = clip.transition_in.as_ref();
            if from > end {
                children.extend(self.transition(leaving.take(), None));
                children.push(self.gap(from - end));
                children.extend(
                    self.transition(None, entering)
                        .filter(|_| half == Half::Picture),
                );
            } else {
                children.extend(
                    self.transition(leaving.take(), entering)
                        .filter(|_| half == Half::Picture),
                );
            }
            end = to;
            children.push(match self.clip(clip, to - from, half) {
                Some(item) => item,
                None => self.gap(to - from),
            });
            if half == Half::Picture {
                leaving = clip.transition_out.as_ref();
                let kinds = [entering, leaving];
                let kinds = kinds.into_iter().flatten();
                for _ in kinds.filter(|t| t.kind != "fade" && t.kind != "dissolve") {
                    self.lose(Loss::TransitionKind, clip);
                }
            }
        }
        children.extend(self.transition(leaving, None));
        children
    }

    fn gap(&self, frames: i64) -> Value {
        json!({
            "OTIO_SCHEMA": "Gap.1",
            "name": "",
            "source_range": self.range(0.0, frames),
            "effects": [],
            "markers": [],
            "enabled": true,
            "metadata": {},
        })
    }

    /// One transition for the end of a clip and the beginning of the next. At a cut the neighbour plays
    /// on past its end, which is what the format means as well.
    fn transition(&self, out: Option<&Transition>, into: Option<&Transition>) -> Option<Value> {
        let kind = &into.or(out)?.kind;
        let frames = |t: Option<&Transition>| t.map_or(0, |t| self.frame(t.duration).max(1));
        Some(json!({
            "OTIO_SCHEMA": "Transition.1",
            "name": kind,
            "transition_type": "SMPTE_Dissolve",
            "in_offset": self.time(frames(out) as f64),
            "out_offset": self.time(frames(into) as f64),
            "metadata": { "reframe": { "kind": kind } },
        }))
    }

    /// `None`: nothing of it can be shown, so its place stays empty.
    fn clip(&mut self, clip: &Clip, frames: i64, half: Half) -> Option<Value> {
        if half == Half::Sound {
            let ClipKind::Media { asset } = clip.kind else {
                return None;
            };
            let is_sound = self
                .asset(asset)
                .is_some_and(|a| a.kind == AssetKind::Audio);
            if clip.audio.mute || !(is_sound || self.has_sound(clip)) {
                return None;
            }
        }
        if let Some(url) = self.drawn.get(&clip.id).filter(|_| half == Half::Picture) {
            if clip.blend != BlendMode::Normal {
                self.lose(Loss::Opacity, clip);
            }
            let name = match &clip.kind {
                ClipKind::Text(content) => text_name(&content.text),
                ClipKind::Media { asset } | ClipKind::Freeze { asset, .. } => {
                    self.asset(*asset).map_or("Clip", file_name).to_owned()
                }
                ClipKind::Sticker { .. } => "Sticker".to_owned(),
                _ => "Graphic".to_owned(),
            };
            let length = self.range(0.0, frames);
            let mut item = external(&name, url, length.clone());
            item["source_range"] = length;
            item["metadata"] = json!({ "reframe": extra(clip) });
            return Some(item);
        }
        for what in losses(clip, half) {
            self.lose(what, clip);
        }
        let source = self.source(clip, frames);
        let mut item = match &clip.kind {
            ClipKind::Effect => {
                self.lose(Loss::AdjustmentLayers, clip);
                return None;
            }
            ClipKind::Compound { timeline } => {
                let begin = self.at;
                self.at = Ticks(begin.0.saturating_add(clip.start.0));
                let nested = self.stack(timeline, "Compound clip");
                self.at = begin;
                nested
            }
            ClipKind::Text(content) => {
                self.lose(Loss::Text, clip);
                placeholder(&text_name(&content.text))
            }
            ClipKind::Graphic(_) | ClipKind::Page(_) => {
                self.lose(Loss::Graphics, clip);
                placeholder("Graphic")
            }
            ClipKind::Media { asset }
            | ClipKind::Sticker { asset }
            | ClipKind::Freeze { asset, .. } => match self.media(*asset) {
                Some(item) => item,
                None => {
                    self.lose(Loss::MissingFiles, clip);
                    placeholder("Missing file")
                }
            },
        };
        item["source_range"] = source;
        item["effects"] = self.speed(clip);
        item["metadata"] = json!({ "reframe": extra(clip) });
        Some(item)
    }

    fn media(&self, id: Id) -> Option<Value> {
        let asset = self.asset(id)?;
        let length = asset.facts.as_ref().map(|facts| facts.duration);
        let length = length.filter(|length| *length > Ticks::ZERO);
        let length = length.map(|length| self.range(0.0, self.frame(length).max(1)));
        let item = external(file_name(asset), &(self.url)(asset), json!(length));
        Some(item)
    }

    /// Where in the file the clip begins, and how long it is on the timeline. The speed effect says how
    /// much of the file that is.
    fn source(&self, clip: &Clip, frames: i64) -> Value {
        let begin = match clip.kind {
            ClipKind::Freeze { source_time, .. } => source_time,
            _ => clip.trim_in,
        };
        self.range(
            begin.0 as f64 / self.rate.ticks_per_frame().0 as f64,
            frames,
        )
    }

    fn speed(&self, clip: &Clip) -> Value {
        let warp = |schema: &str, scalar: f64| {
            json!([{ "OTIO_SCHEMA": schema, "name": "", "effect_name": schema.trim_end_matches(".1"),
                "time_scalar": scalar, "enabled": true, "metadata": {} }])
        };
        if matches!(clip.kind, ClipKind::Freeze { .. }) {
            return warp("FreezeFrame.1", 0.0);
        }
        if clip.speed.is_default() {
            return json!([]);
        }
        let average = || {
            let span = clip.time_map().ok()?.source_span();
            Some(span.0 as f64 / clip.duration.0 as f64)
        };
        let rate = clip.speed.curve.as_ref().and_then(|_| average());
        let rate = rate.unwrap_or_else(|| clip.speed.rate.to_f64());
        warp(
            "LinearTimeWarp.1",
            if clip.speed.reverse { -rate } else { rate },
        )
    }
}

/// What of one half of a clip other editors do not get.
fn losses(clip: &Clip, half: Half) -> impl Iterator<Item = Loss> {
    let sound = &clip.audio;
    let levels = sound.gain_db != 0.0
        || sound.pan != 0.0
        || sound.fade_in > Ticks::ZERO
        || sound.fade_out > Ticks::ZERO;
    let plain = AudioProps {
        gain_db: sound.gain_db,
        pan: sound.pan,
        mute: sound.mute,
        fade_in: sound.fade_in,
        fade_out: sound.fade_out,
        extracted_from: sound.extracted_from,
        ..AudioProps::default()
    };
    let found = match half {
        Half::Sound => vec![(Loss::Sound, levels), (Loss::SoundEffects, *sound != plain)],
        Half::Picture => vec![
            (Loss::Placement, clip.transform != Transform::default()),
            (
                Loss::Opacity,
                clip.opacity != 1.0 || clip.blend != BlendMode::Normal,
            ),
            (Loss::Keyframes, !clip.keyframes.is_empty()),
            (Loss::Animations, !clip.animations.is_empty()),
            (
                Loss::Looks,
                !clip.effects.is_empty()
                    || clip.filter.is_some()
                    || clip.lut.is_some()
                    || clip.adjustments != Adjustments::default(),
            ),
            (
                Loss::Masks,
                clip.mask.is_some() || clip.chroma_key.is_some() || clip.cutout,
            ),
            (
                Loss::Repairs,
                clip.stabilization.is_some()
                    || clip.deflicker.is_some()
                    || clip.slowmo
                    || clip.motion_blur != 0.0,
            ),
            (Loss::SpeedCurves, clip.speed.curve.is_some()),
            (Loss::Reversed, clip.speed.reverse),
        ],
    };
    let found = found.into_iter().filter(|(_, there)| *there);
    found.map(|(what, _)| what)
}

/// What the format has no place for but another program, or a person, may still want.
fn extra(clip: &Clip) -> Value {
    json!({
        "clip": clip.id.0,
        "position": [clip.transform.position_x, clip.transform.position_y],
        "scale": [clip.transform.scale_x, clip.transform.scale_y],
        "rotation": clip.transform.rotation,
        "opacity": clip.opacity,
        "gain_db": clip.audio.gain_db,
        "pan": clip.audio.pan,
        "fade_in_seconds": clip.audio.fade_in.as_secs_f64(),
        "fade_out_seconds": clip.audio.fade_out.as_secs_f64(),
    })
}

fn text_name(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let words: String = words.chars().take(MAX_NAME).collect();
    format!("Text: {words}")
}

fn file_name(asset: &Asset) -> &str {
    asset.path.rsplit('/').next().unwrap_or(&asset.path)
}

/// A clip of a file.
fn external(name: &str, url: &str, length: Value) -> Value {
    let mut item = placeholder(name);
    item["media_references"]["DEFAULT_MEDIA"] = json!({
        "OTIO_SCHEMA": "ExternalReference.1",
        "name": name,
        "target_url": url,
        "available_range": length,
        "available_image_bounds": null,
        "metadata": {},
    });
    item
}

fn placeholder(name: &str) -> Value {
    json!({
        "OTIO_SCHEMA": "Clip.2",
        "name": name,
        "source_range": null,
        "effects": [],
        "markers": [],
        "enabled": true,
        "media_references": { "DEFAULT_MEDIA": {
            "OTIO_SCHEMA": "MissingReference.1",
            "name": "",
            "available_range": null,
            "available_image_bounds": null,
            "metadata": {},
        } },
        "active_media_reference_key": "DEFAULT_MEDIA",
        "metadata": {},
    })
}

fn written_track(name: &str, kind: &str, children: Vec<Value>, on: bool) -> Value {
    json!({
        "OTIO_SCHEMA": "Track.1",
        "name": name,
        "kind": kind,
        "source_range": null,
        "effects": [],
        "markers": [],
        "enabled": on,
        "children": children,
        "metadata": {},
    })
}

/// The nearest of the colours the format has names for.
fn color_name(color: Rgba) -> &'static str {
    const NAMES: [(&str, [i32; 3]); 11] = [
        ("PINK", [255, 175, 175]),
        ("RED", [255, 0, 0]),
        ("ORANGE", [255, 128, 0]),
        ("YELLOW", [255, 255, 0]),
        ("GREEN", [0, 200, 0]),
        ("CYAN", [0, 255, 255]),
        ("BLUE", [0, 0, 255]),
        ("PURPLE", [128, 0, 200]),
        ("MAGENTA", [255, 0, 255]),
        ("BLACK", [0, 0, 0]),
        ("WHITE", [255, 255, 255]),
    ];
    let have = [color.r, color.g, color.b].map(i32::from);
    let far =
        |other: &[i32; 3]| -> i32 { have.iter().zip(other).map(|(a, b)| (a - b).pow(2)).sum() };
    let nearest = NAMES.iter().min_by_key(|(_, rgb)| far(rgb));
    nearest.map_or("RED", |(name, _)| name)
}
