//! The JSON snapshots QML binds to, built from the session. Each has a typed form (the structs
//! in `schema.rs`) and a `*_json` string form; the QObject publishes the strings.

use reframe_core::brief::Brief;
use reframe_core::graphic::Fit;
use reframe_core::graphic::NodeProperty;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::layout::Moment;
use reframe_core::motion::AnimationSlot;
use reframe_core::placed::PlacedCue;
use reframe_core::property::PropertyPath;
use reframe_core::visual::{AdjustmentParam, MaskShape};
use reframe_core::{
    AspectPreset, Asset, AssetKind, Clip, ClipKind, Id, Project, TICKS_PER_SECOND, Ticks, TrackKind,
};
use serde_json::json;
use std::collections::HashMap;
use std::time::UNIX_EPOCH;

use crate::media::AssetInfo;
use crate::props;
use crate::registries::{aspect_id, aspect_label, registries_json};
use crate::schema::*;
use crate::shortcuts;
use crate::state::{DEFAULT_PPS, EditorState};

/// Maps a clip's source picture to the canvas the way the renderer draws it.
struct Stage<'a> {
    canvas: (f64, f64),
    source: (f64, f64),
    /// Text and stickers are drawn at their own pixel size, everything else fits the canvas.
    natural_size: bool,
    transform: &'a reframe_core::visual::Transform,
}

/// Where the text of a text clip is on the canvas at the clip-relative time `at`, as the renderer
/// draws it: its middle, size and turn.
pub(crate) fn text_box(project: &Project, clip: &Clip, at: Ticks) -> Option<StageBoxJson> {
    let ClipKind::Text(content) = &clip.kind else {
        return None;
    };
    let style = reframe_render::text::style(content, 1.0, project.canvas.width);
    let size = reframe_fx::text::measure_text(&style, &content.text).ok()?;
    let shown = reframe_render::convert::resolve(clip, at);
    let stage = Stage {
        canvas: (
            f64::from(project.canvas.width),
            f64::from(project.canvas.height),
        ),
        source: (f64::from(size.width), f64::from(size.height)),
        natural_size: true,
        transform: &shown.transform,
    };
    Some(stage.picture())
}

/// From the units of a graphic, whose box is `frame`, to canvas pixels at the time `at` in its clip.
pub(crate) fn graphic_on_canvas(
    canvas: [f64; 2],
    clip: &Clip,
    at: Ticks,
    frame: [f64; 2],
) -> Affine {
    let canvas = (canvas[0], canvas[1]);
    let own = match &clip.kind {
        ClipKind::Graphic(graphic) => graphic.fit == Fit::Own,
        ClipKind::Page(page) => page.fit == Fit::Own,
        _ => false,
    };
    let shown = reframe_render::convert::resolve(clip, at);
    let stage = Stage {
        canvas,
        source: if own { (frame[0], frame[1]) } else { canvas },
        natural_size: own,
        transform: &shown.transform,
    };
    let show = |x: f64, y: f64| {
        let scale = [stage.source.0 / frame[0], stage.source.1 / frame[1]];
        let at = stage.place((x * scale[0], y * scale[1]), (0.0, 0.0), 0.0);
        [at.x, at.y]
    };
    // Three points say all about it. Far apart, so that rounding does not matter.
    let [w, h] = frame;
    let (o, x, y) = (show(0.0, 0.0), show(w, 0.0), show(0.0, h));
    Affine {
        a: (x[0] - o[0]) / w,
        b: (x[1] - o[1]) / w,
        c: (y[0] - o[0]) / h,
        d: (y[1] - o[1]) / h,
        e: o[0],
        f: o[1],
    }
}

impl Stage<'_> {
    /// The part of the source the crop keeps: its left top corner and its size, in source pixels.
    fn kept(&self) -> ((f64, f64), (f64, f64)) {
        let crop = &self.transform.crop;
        let (w, h) = self.source;
        (
            (w * crop.left, h * crop.top),
            (
                (w * (1.0 - crop.left - crop.right)).max(1.0),
                (h * (1.0 - crop.top - crop.bottom)).max(1.0),
            ),
        )
    }

    fn fit(&self) -> f64 {
        let (_, (w, h)) = self.kept();
        (self.canvas.0 / w).min(self.canvas.1 / h)
    }

    /// Canvas pixels per source pixel across and down, without flips.
    fn scale(&self) -> (f64, f64) {
        let size = if self.natural_size {
            (self.source.0 / self.canvas.0).max(self.source.1 / self.canvas.1)
        } else {
            1.0
        };
        let zoom = self.fit() * size;
        (
            zoom * self.transform.scale_x.abs(),
            zoom * self.transform.scale_y.abs(),
        )
    }

    /// Where a rectangle of the source, turned by `rotation` degrees, lands on the canvas.
    fn place(&self, center: (f64, f64), size: (f64, f64), rotation: f64) -> StageBoxJson {
        let t = self.transform;
        let ((left, top), (w, h)) = self.kept();
        let fit = self.fit();
        let (sx, sy) = self.scale();
        let sign = |flip: bool, scale: f64| if flip == (scale < 0.0) { 1.0 } else { -1.0 };
        let (fx, fy) = (sign(t.flip_h, t.scale_x), sign(t.flip_v, t.scale_y));
        let anchor = (left + w * t.anchor_x, top + h * t.anchor_y);
        let origin = (
            self.canvas.0 / 2.0 + w * (t.anchor_x - 0.5) * fit + t.position_x,
            self.canvas.1 / 2.0 + h * (t.anchor_y - 0.5) * fit + t.position_y,
        );
        let dx = (center.0 - anchor.0) * sx * fx;
        let dy = (center.1 - anchor.1) * sy * fy;
        let (sin, cos) = t.rotation.to_radians().sin_cos();
        StageBoxJson {
            x: origin.0 + cos * dx - sin * dy,
            y: origin.1 + sin * dx + cos * dy,
            width: size.0 * sx,
            height: size.1 * sy,
            rotation: t.rotation + rotation * fx * fy,
        }
    }

    fn picture(&self) -> StageBoxJson {
        let ((left, top), (w, h)) = self.kept();
        self.place((left + w / 2.0, top + h / 2.0), (w, h), 0.0)
    }

    fn mask(&self, mask: &reframe_core::visual::Mask) -> StageBoxJson {
        let (w, h) = self.source;
        self.place(
            (w * mask.center_x, h * mask.center_y),
            (w * mask.width, h * mask.height),
            mask.rotation,
        )
    }
}

/// Height in pixels of the thumbnails the timeline shows.
pub const THUMB_HEIGHT: u32 = 56;
const MAX_THUMBS_PER_CLIP: usize = 64;

fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
}

/// Pixels for `t` at `pps` pixels per second.
pub fn px(t: Ticks, pps: f64) -> f64 {
    t.0 as f64 * pps / TICKS_PER_SECOND as f64
}

fn asset_kind_name(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Video => "video",
        AssetKind::Audio => "audio",
        AssetKind::Image => "image",
        AssetKind::Lut => "lut",
        AssetKind::Font => "font",
    }
}

/// How far `clip`'s start and end could be trimmed outwards, in timeline time, before its source
/// (`length` long) runs out. A clip on a speed curve only grows by changing its speed.
fn trim_room(clip: &Clip, length: Ticks) -> Option<(Ticks, Ticks)> {
    if !matches!(clip.kind, ClipKind::Media { .. }) || length <= Ticks::ZERO {
        return None;
    }
    if clip.speed.curve.is_some() {
        return Some((Ticks::ZERO, Ticks::ZERO));
    }
    let span = clip.time_map().ok()?.source_span();
    let rate = clip.speed.rate;
    let timeline = |source: i64| {
        Ticks((i128::from(source.max(0)) * i128::from(rate.den()) / i128::from(rate.num())) as i64)
    };
    let before = timeline(clip.trim_in.0);
    let after = timeline(
        length
            .0
            .saturating_sub(clip.trim_in.0)
            .saturating_sub(span.0),
    );
    Some(if clip.speed.reverse {
        (after, before)
    } else {
        (before, after)
    })
}

fn fnv(values: &[i64]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for v in values {
        for byte in v.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// Tells the pictures of two files apart. Undo gives ids back, so another file can have the same one.
fn file_key(path: &str) -> i64 {
    path.bytes().fold(0, |key: i64, byte| {
        key.wrapping_mul(0x0100_01b3) ^ i64::from(byte)
    })
}

/// The last full timeline publish, so the next one sends only what changed.
#[derive(Debug, Clone, Default)]
pub struct TimelineBase {
    header: String,
    captions: String,
    tracks: String,
    clips: HashMap<u64, String>,
}

/// What a track is called on the timeline.
pub(crate) fn track_name(kind: TrackKind, index: usize) -> String {
    match kind {
        TrackKind::Main => "Main".to_owned(),
        TrackKind::Overlay => format!("Overlay {}", index + 1),
        TrackKind::Audio => format!("Audio {}", index + 1),
    }
}

fn track_row(
    track: &reframe_core::Track,
    kind: TrackKind,
    index: usize,
    magnet: bool,
) -> TrackRowJson {
    TrackRowJson {
        id: track.id.0,
        kind: match kind {
            TrackKind::Main => "main",
            TrackKind::Overlay => "overlay",
            TrackKind::Audio => "audio",
        }
        .to_owned(),
        index,
        name: track_name(kind, index),
        locked: track.locked,
        muted: track.muted,
        hidden: track.hidden,
        solo: track.solo,
        magnetic: kind == TrackKind::Main && magnet,
        clip_ids: track.clips.iter().map(|clip| clip.id.0).collect(),
    }
}

fn is_hdr(asset: &Asset) -> bool {
    let color = asset.facts.as_ref().and_then(|facts| facts.color);
    color.is_some_and(|color| color.is_hdr())
}

fn brief_json(brief: &Brief) -> BriefJson {
    let by_user = brief.by_user.iter().map(|field| field.name().to_owned());
    BriefJson {
        purpose: brief.purpose.clone(),
        audience: brief.audience.clone(),
        platform: brief.platform.clone(),
        tone: brief.tone.clone(),
        length: brief.length.map_or(0, |length| length.0),
        aspect: brief.aspect.map(aspect_id).unwrap_or_default(),
        must_include: brief.must_include.clone(),
        must_avoid: brief.must_avoid.clone(),
        reference: brief.reference.map_or(0, |id| id.0),
        notes: brief.notes.clone(),
        by_user: by_user.collect(),
    }
}

impl EditorState {
    pub fn project_snapshot(&self) -> ProjectJson {
        let project = self.project();
        let canvas = &project.canvas;
        let aspect = match AspectPreset::detect(canvas.width, canvas.height) {
            AspectPreset::Custom { .. } => "custom".to_owned(),
            named => aspect_label(named),
        };
        ProjectJson {
            name: project.name.clone(),
            kind: project.kind,
            width: canvas.width,
            height: canvas.height,
            fps_num: canvas.frame_rate.num(),
            fps_den: canvas.frame_rate.den(),
            fps: canvas.frame_rate.as_f64(),
            aspect,
            duration: project.duration().0,
            clip_count: project.clip_count(),
            asset_count: project.assets.len(),
            marker_count: project.markers.len(),
            cue_count: project.placed_cues().len(),
            magnet: project.timeline.magnet,
            background: serde_json::to_value(canvas.background).unwrap_or(json!(null)),
            color: canvas.color,
            tried_color: self.tried_color(),
            hdr_video_count: project.assets.iter().filter(|asset| is_hdr(asset)).count(),
            brief: brief_json(&project.brief),
            brand: json!(project.brand),
            folder: self.folder().map(|f| f.display().to_string()),
            dirty: self.is_dirty(),
            revision: self.revision(),
            stills: self.stills_snapshot(),
            open_still: self.open_still_snapshot(),
            still_moments: self.moments_snapshot(),
            recovery_pending: self.recovery_pending(),
            missing_media: self
                .missing_media()
                .iter()
                .map(|(id, path)| MissingMediaJson {
                    asset: id.0,
                    path: path.clone(),
                })
                .collect(),
        }
    }

    pub fn project_json(&self) -> String {
        to_json(&self.project_snapshot())
    }

    /// The canvas aspect id (`vertical9x16`...) for the project, or `custom`.
    pub fn aspect_id(&self) -> String {
        let canvas = &self.project().canvas;
        aspect_id(AspectPreset::detect(canvas.width, canvas.height))
    }

    fn clip_json(&self, clip: &Clip, track: Id) -> ClipJson {
        let asset = clip.asset();
        let info: Option<&AssetInfo> = asset.and_then(|a| self.assets.get(a));
        let (kind_name, name) = match &clip.kind {
            ClipKind::Media { .. } => {
                let kind = info.map_or(AssetKind::Video, |i| i.kind);
                (
                    asset_kind_name(kind),
                    info.map_or_else(String::new, |i| i.name.clone()),
                )
            }
            ClipKind::Text(text) => ("text", text.text.chars().take(40).collect()),
            ClipKind::Sticker { .. } => {
                ("sticker", info.map_or_else(String::new, |i| i.name.clone()))
            }
            ClipKind::Effect => ("effect", "Adjustment".to_owned()),
            ClipKind::Compound { .. } => ("compound", "Compound".to_owned()),
            ClipKind::Freeze { .. } => ("freeze", "Freeze".to_owned()),
            ClipKind::Graphic(graphic) => {
                let words = graphic.first_words().unwrap_or("Graphic");
                ("graphic", words.chars().take(40).collect())
            }
            ClipKind::Page(page) => {
                let words = page.first_words().unwrap_or("Page");
                ("page", words.chars().take(40).collect())
            }
        };
        let has_audio = match &clip.kind {
            ClipKind::Media { .. } => {
                info.is_some_and(|i| i.has_audio || i.kind == AssetKind::Audio)
            }
            ClipKind::Compound { .. } => true,
            _ => false,
        };
        let has_picture = match &clip.kind {
            ClipKind::Media { .. } => info.is_some_and(|i| i.has_video && !i.missing),
            ClipKind::Sticker { .. } | ClipKind::Freeze { .. } => info.is_some_and(|i| !i.missing),
            _ => false,
        };
        // Pictures are counted at the default zoom, so zooming never changes a clip's JSON.
        let width = px(clip.duration, DEFAULT_PPS);
        let (thumb, thumb_count) = if has_picture {
            let aspect = info
                .filter(|i| i.width > 0 && i.height > 0)
                .map_or(16.0 / 9.0, |i| f64::from(i.width) / f64::from(i.height));
            let tile = (f64::from(THUMB_HEIGHT) * aspect).max(1.0);
            let count = ((width / tile).ceil() as usize).clamp(1, MAX_THUMBS_PER_CLIP);
            let key = fnv(&[
                clip.trim_in.0,
                clip.duration.0,
                clip.speed.rate.num(),
                clip.speed.rate.den(),
                i64::from(clip.speed.reverse),
                count as i64,
                info.map_or(0, |i| file_key(&i.path)),
            ]);
            (
                Some(format!(
                    "image://thumbs/clip/{}/{count}/{THUMB_HEIGHT}/{key}",
                    clip.id.0
                )),
                count,
            )
        } else {
            (None, 0)
        };
        let applied = |t: &Option<reframe_core::visual::Transition>| {
            t.as_ref().map(|t| TransitionJson {
                kind: t.kind.clone(),
                duration: t.duration.0,
            })
        };
        let waveform = match (asset, info) {
            // Before the peaks are there, there is no picture to ask for.
            (Some(id), Some(info))
                if has_audio && self.worker.analysis(id).is_some_and(|a| a.peaks.is_some()) =>
            {
                let key = fnv(&[
                    clip.trim_in.0,
                    clip.duration.0,
                    clip.speed.rate.num(),
                    clip.speed.rate.den(),
                    i64::from(clip.speed.reverse),
                    id.0 as i64,
                    file_key(&info.path),
                ]);
                Some(format!(
                    "image://waveforms/clip/{}/{key}/{}",
                    clip.id.0, info.duration.0
                ))
            }
            _ => None,
        };
        let room = info
            .filter(|i| matches!(i.kind, AssetKind::Video | AssetKind::Audio))
            .and_then(|i| trim_room(clip, i.duration));
        ClipJson {
            id: clip.id.0,
            track: track.0,
            kind: kind_name.to_owned(),
            name,
            asset: asset.map(|a| a.0),
            start: clip.start.0,
            duration: clip.duration.0,
            end: clip.start.0.saturating_add(clip.duration.0),
            trim_in: clip.trim_in.0,
            source_offset: room.map(|(before, _)| before.0),
            source_duration: room.map(|(before, after)| {
                before
                    .0
                    .saturating_add(clip.duration.0)
                    .saturating_add(after.0)
            }),
            speed: clip.speed.rate.to_f64(),
            reversed: clip.speed.reverse,
            muted: clip.audio.mute,
            has_audio,
            missing: info.is_some_and(|i| i.missing),
            effect_count: clip.effects.len(),
            has_keyframes: !clip.keyframes.is_empty(),
            transition_in: applied(&clip.transition_in),
            transition_out: applied(&clip.transition_out),
            thumb,
            thumb_count,
            waveform,
            link: clip.link.map(|link| link.id.0),
            out_of_sync: self.project().out_of_sync(clip.id).map(|late| late.0),
            group: clip.group.map(|group| self.project().outermost(group).0),
            follow: clip.follow,
        }
    }

    /// Every track top to bottom with its row fields; each clip stays with its track.
    fn track_rows(&self) -> Vec<(TrackRowJson, &reframe_core::Track)> {
        let timeline = &self.project().timeline;
        let overlays = timeline
            .overlay
            .iter()
            .enumerate()
            .map(|(i, t)| (t, TrackKind::Overlay, i));
        let audio = timeline
            .audio
            .iter()
            .enumerate()
            .map(|(i, t)| (t, TrackKind::Audio, i));
        overlays
            .chain(std::iter::once((&timeline.main, TrackKind::Main, 0)))
            .chain(audio)
            .map(|(track, kind, index)| (track_row(track, kind, index, timeline.magnet), track))
            .collect()
    }

    pub fn timeline_snapshot(&self) -> TimelineJson {
        let tracks = self
            .track_rows()
            .into_iter()
            .map(|(row, track)| TrackJson {
                row,
                clips: track
                    .clips
                    .iter()
                    .map(|c| self.clip_json(c, track.id))
                    .collect(),
            })
            .collect();
        TimelineJson {
            header: self.timeline_header(),
            captions: self.captions_snapshot(),
            tracks,
        }
    }

    pub fn timeline_json(&self) -> String {
        to_json(&self.timeline_snapshot())
    }

    pub fn timeline_header(&self) -> TimelineHeaderJson {
        let project = self.project();
        TimelineHeaderJson {
            duration: project.duration().0,
            snapping: self.snapping,
            magnet: project.timeline.magnet,
            preview_scale: self.preview_scale(),
            markers: project
                .markers
                .iter()
                .map(|m| MarkerJson {
                    id: m.id.0,
                    time: m.time.0,
                    label: m.label.clone(),
                    color: m.color.to_string(),
                    follow: m.follow,
                })
                .collect(),
            pins: self.pins_snapshot(),
            teleprompter: TeleprompterJson {
                script: project.teleprompter.script.clone(),
                speed: project.teleprompter.speed,
                font_size: project.teleprompter.font_size,
                mirror: project.teleprompter.mirror,
                countdown_seconds: u32::try_from(
                    project
                        .teleprompter
                        .countdown
                        .0
                        .saturating_add(TICKS_PER_SECOND - 1)
                        .div_euclid(TICKS_PER_SECOND),
                )
                .unwrap_or(u32::MAX),
            },
        }
    }

    fn captions_snapshot(&self) -> Vec<CueJson> {
        self.project()
            .placed_cues()
            .iter()
            .map(|PlacedCue { clip, cue: c }| CueJson {
                id: c.id.0,
                clip: clip.map(|clip| clip.0),
                start: c.start.0,
                end: c.end.0,
                start_secs: crate::props::ticks_to_secs(c.start),
                end_secs: crate::props::ticks_to_secs(c.end),
                text: c.text.clone(),
                lane: c.lane,
                language: c.language.clone(),
                style: c.style.clone().unwrap_or_default(),
            })
            .collect()
    }

    /// The timeline as the QML store applies it: everything the first time, then only what changed
    /// since the last call. Each clip is serialized once and compared with its last value.
    pub fn timeline_delta(&mut self) -> String {
        let base = self.timeline_base.take();
        let header = to_json(&self.timeline_header());
        let mut rows = Vec::new();
        let mut clips = HashMap::new();
        let mut changed = Vec::new();
        for (row, track) in self.track_rows() {
            rows.push(row);
            for clip in &track.clips {
                let json = to_json(&self.clip_json(clip, track.id));
                let id = clip.id.0;
                if !base
                    .as_ref()
                    .is_some_and(|b| b.clips.get(&id) == Some(&json))
                {
                    changed.push(id);
                }
                clips.insert(id, json);
            }
        }
        let tracks = to_json(&rows);
        let mut removed: Vec<u64> = base.as_ref().map_or_else(Vec::new, |b| {
            b.clips
                .keys()
                .filter(|id| !clips.contains_key(*id))
                .copied()
                .collect()
        });
        removed.sort_unstable();
        let full = base.is_none();
        let next = TimelineBase {
            header,
            captions: to_json(&self.captions_snapshot()),
            tracks,
            clips,
        };
        let part = |of: fn(&TimelineBase) -> &String| -> String {
            let known = base.as_ref().is_some_and(|base| of(base) == of(&next));
            if known {
                "null".to_owned()
            } else {
                of(&next).clone()
            }
        };
        let header_out = part(|base| &base.header);
        let captions_out = part(|base| &base.captions);
        let tracks_out = part(|base| &base.tracks);
        let clips_out = changed
            .iter()
            .filter_map(|id| next.clips.get(id))
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let removed_out = removed
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let out = format!(
            r#"{{"full":{full},"header":{header_out},"captions":{captions_out},"tracks":{tracks_out},"clips":[{clips_out}],"removed":[{removed_out}]}}"#
        );
        self.timeline_base = Some(next);
        out
    }

    /// The next [`EditorState::timeline_delta`] sends the whole timeline again.
    pub fn forget_timeline_base(&mut self) {
        self.timeline_base = None;
    }

    pub fn playhead_snapshot(&self) -> PlayheadJson {
        let (loop_start, loop_end) = self.loop_range.map_or((0, 0), |(a, b)| (a.0, b.0));
        PlayheadJson {
            playhead: self.playhead.0,
            playing: self.playing,
            loop_enabled: self.loop_enabled,
            loop_start,
            loop_end,
            load: self.load.name().to_owned(),
            sound_pending: self.sound_pending,
        }
    }

    pub fn playhead_json(&self) -> String {
        to_json(&self.playhead_snapshot())
    }

    pub fn zoom_json(&self) -> String {
        to_json(&ZoomJson { pps: self.pps })
    }

    pub fn selection_json(&self) -> String {
        to_json(&SelectionJson {
            clips: self.selection.clips().iter().map(|c| c.0).collect(),
            primary: self.selection.primary().map(|c| c.0),
            track: self.selection.track().map(|t| t.0),
        })
    }

    pub fn teleprompter_live_snapshot(&self) -> TeleprompterLiveJson {
        let prompter = &self.project().teleprompter;
        let time = self.prompter_time();
        let left = prompter.countdown_left(time);
        let countdown_seconds = if left.0 <= 0 {
            0
        } else {
            u32::try_from(
                left.0
                    .saturating_add(TICKS_PER_SECOND - 1)
                    .div_euclid(TICKS_PER_SECOND),
            )
            .unwrap_or(u32::MAX)
        };
        TeleprompterLiveJson {
            position_lines: prompter.scroll_lines(time),
            countdown_seconds,
            playing: self.prompter_playing(),
            time: time.0,
            duration: self.prompter_duration().0,
        }
    }

    pub fn teleprompter_live_json(&self) -> String {
        to_json(&self.teleprompter_live_snapshot())
    }

    pub fn inspector_snapshot(&self) -> InspectorJson {
        let project = self.project();
        let empty = InspectorJson {
            clip: None,
            count: self.selection.clips().len(),
            kind: String::new(),
            name: String::new(),
            start: 0,
            duration: 0,
            playhead_in_clip: None,
            look_key: String::new(),
            sections: Vec::new(),
            effects: Vec::new(),
            filter: None,
            transition_in: None,
            transition_out: None,
            animation_in: None,
            animation_out: None,
            animation_loop: None,
            animation_whole: None,
            mask: None,
            chroma_key: false,
            lut: None,
            cutout: false,
            measuring: json!({}),
            curves: json!({}),
            hsl: json!([]),
            stage: None,
            keyframes: Vec::new(),
            graphic: None,
        };
        let Some(clip) = self.selection.primary().and_then(|id| project.clip(id)) else {
            return empty;
        };
        let loc = project.timeline.find_clip(clip.id);
        let clip_json = loc.map(|l| self.clip_json(clip, l.track));
        let at = self.playhead_in(clip);
        let applied = |id: &str, amount: f64| {
            Some(AppliedJson {
                id: id.to_owned(),
                amount,
            })
        };
        let animation = |slot| {
            let animation = clip.animation(slot)?;
            applied(&animation.preset, animation.duration.0 as f64)
        };
        let keyframes = clip
            .keyframes
            .iter()
            .map(|(path, track)| KeyframeLaneJson {
                path: path.to_string(),
                keys: track
                    .keys()
                    .iter()
                    .map(|k| KeyJson {
                        time: k.time.0,
                        value: crate::props::key_json(k.value),
                        interpolation: serde_json::to_value(k.interpolation)
                            .ok()
                            .and_then(|v| match v {
                                serde_json::Value::String(s) => Some(s),
                                serde_json::Value::Object(o) => o.keys().next().cloned(),
                                _ => None,
                            })
                            .unwrap_or_default(),
                    })
                    .collect(),
            })
            .collect();
        // What the player shows at the playhead, keyframes included, so the handles sit on it.
        let shown = reframe_render::convert::resolve(clip, at.unwrap_or(Ticks::ZERO));
        let geometry = self.stage_of(clip, &shown.transform);
        let (across, down) = geometry.scale();
        let stage = StageJson {
            clip: Some(geometry.picture()),
            mask: shown.mask.as_ref().map(|mask| geometry.mask(mask)),
            source_width: geometry.source.0 * across,
            source_height: geometry.source.1 * down,
        };
        let mut sections = props::sections(project, clip, at);
        // With pictures of the open graphic selected, the panels for colours are about the last of them.
        let picture = self.selected_pictures(Some(clip.id)).pop();
        let photo = picture.map(|node| {
            let moment = Moment {
                keyframes: &clip.keyframes,
                time: at.unwrap_or(Ticks::ZERO),
                motions: &reframe_core::motion::Motions::rest(),
            };
            let photo = node.photo.as_deref().cloned().unwrap_or_default();
            (node.id, photo.at(|property| moment.number(&node, property)))
        });
        let (adjustments, filter, lut, cutout) = match photo {
            Some((node, photo)) => {
                let rows = sections
                    .iter_mut()
                    .flat_map(|section| &mut section.properties);
                for row in rows {
                    let param = row.path.strip_prefix("adjust.");
                    if let Some(param) = param.and_then(AdjustmentParam::from_name) {
                        row.value = json!(photo.adjustments.get(param));
                        let property = NodeProperty::Adjust(param);
                        let track = clip.keyframes.get(&PropertyPath::Node { node, property });
                        row.keyframed = track.is_some();
                        row.key_here =
                            track.is_some_and(|t| t.keys().iter().any(|key| Some(key.time) == at));
                    }
                }
                (photo.adjustments, photo.filter, photo.lut, photo.cutout)
            }
            None => (
                clip.adjustments.clone(),
                clip.filter.clone(),
                clip.lut,
                clip.cutout,
            ),
        };
        InspectorJson {
            clip: Some(clip.id.0),
            kind: clip_json
                .as_ref()
                .map(|c| c.kind.clone())
                .unwrap_or_default(),
            name: clip_json.map(|c| c.name).unwrap_or_default(),
            start: clip.start.0,
            duration: clip.duration.0,
            playhead_in_clip: at.map(|t| t.0),
            look_key: loc
                .and_then(|l| project.timeline.track(l.track))
                .filter(|(_, kind)| *kind != TrackKind::Audio)
                .map(|_| crate::look::key(self.folder(), project, clip))
                .unwrap_or_default(),
            sections,
            effects: props::effect_instances(clip, at, project.still_of(clip.id).is_none()),
            filter: filter.as_ref().and_then(|f| applied(&f.id, f.intensity)),
            transition_in: clip
                .transition_in
                .as_ref()
                .and_then(|t| applied(&t.kind, t.duration.0 as f64)),
            transition_out: clip
                .transition_out
                .as_ref()
                .and_then(|t| applied(&t.kind, t.duration.0 as f64)),
            animation_in: animation(AnimationSlot::In),
            animation_out: animation(AnimationSlot::Out),
            animation_loop: animation(AnimationSlot::Loop),
            animation_whole: animation(AnimationSlot::Whole),
            mask: clip.mask.as_ref().map(|m| {
                let (roundness, points, inner_ratio) = match m.shape {
                    MaskShape::Rectangle { corner_radius } => (corner_radius, 0, 0.0),
                    MaskShape::Star {
                        points,
                        inner_ratio,
                    } => (0.0, points, inner_ratio),
                    _ => (0.0, 0, 0.0),
                };
                MaskJson {
                    shape: props::mask_shape_name(&m.shape).to_owned(),
                    invert: m.invert,
                    roundness,
                    points,
                    inner_ratio,
                }
            }),
            chroma_key: clip.chroma_key.is_some(),
            lut: lut.map(|id| id.0),
            cutout,
            measuring: self.measuring_json(clip.id),
            curves: json!(adjustments.curves),
            hsl: json!(adjustments.hsl),
            stage: Some(stage),
            keyframes,
            graphic: self.graphic_shown(clip),
            ..empty
        }
    }

    /// How `clip` lies on the canvas with `transform`.
    fn stage_of<'a>(
        &self,
        clip: &Clip,
        transform: &'a reframe_core::visual::Transform,
    ) -> Stage<'a> {
        let [width, height] = self.project().size_around(clip.id);
        let canvas = (f64::from(width), f64::from(height));
        Stage {
            canvas,
            source: match &clip.kind {
                ClipKind::Text(content) => {
                    reframe_render::text::clip_size(content, width).unwrap_or(canvas)
                }
                ClipKind::Graphic(graphic) if graphic.fit == Fit::Own => {
                    (graphic.width, graphic.height)
                }
                ClipKind::Page(page) if page.fit == Fit::Own => page
                    .size()
                    .map_or(canvas, |[w, h]| (f64::from(w), f64::from(h))),
                _ => clip
                    .asset()
                    .and_then(|id| self.assets.get(id))
                    .filter(|info| info.width > 0 && info.height > 0)
                    .map_or(canvas, |i| (f64::from(i.width), f64::from(i.height))),
            },
            natural_size: match &clip.kind {
                ClipKind::Text(_) | ClipKind::Sticker { .. } => true,
                ClipKind::Graphic(graphic) => graphic.fit == Fit::Own,
                ClipKind::Page(page) => page.fit == Fit::Own,
                _ => false,
            },
            transform,
        }
    }

    /// The topmost clip the player shows at a point, in canvas pixels. Of a graphic only what is
    /// drawn counts; clips on locked and hidden tracks and adjustment layers are passed over.
    pub fn clip_under(&self, at: [f64; 2]) -> Option<Id> {
        let project = self.project();
        let timeline = &project.timeline;
        let tracks = timeline.overlay.iter().chain([&timeline.main]);
        let clips = tracks
            .filter(|track| !track.locked && !track.hidden)
            .flat_map(|track| &track.clips)
            .filter(|clip| {
                clip.start <= self.playhead && clip.end().is_ok_and(|end| self.playhead < end)
            });
        let is_there = |clip: &&Clip| match &clip.kind {
            ClipKind::Effect => false,
            ClipKind::Graphic(_) => self
                .with_arranger(project, clip.id, |arranger, map| {
                    let back = map.inverse()?;
                    arranger.pick(back.apply(at), None, 0.0)
                })
                .is_ok_and(|node| node.is_some()),
            _ => {
                let time = Ticks(self.playhead.0 - clip.start.0);
                let shown = reframe_render::convert::resolve(clip, time);
                self.stage_of(clip, &shown.transform).picture().holds(at)
            }
        };
        clips.into_iter().find(is_there).map(|clip| clip.id)
    }

    pub fn inspector_json(&self) -> String {
        to_json(&self.inspector_snapshot())
    }

    /// The playhead relative to the clip's start, when it lies inside the clip.
    pub fn playhead_in(&self, clip: &Clip) -> Option<Ticks> {
        if self.project().still_of(clip.id).is_some() {
            return Some(Ticks::ZERO);
        }
        let end = clip.end().ok()?;
        (self.playhead >= clip.start && self.playhead <= end)
            .then_some(Ticks(self.playhead.0 - clip.start.0))
    }

    pub fn assets_snapshot(&self) -> AssetsJson {
        let project = self.project();
        let uses = |id: Id| {
            project
                .timeline
                .tracks()
                .flat_map(|(t, _)| t.clips.iter())
                .filter(|clip| clip.uses(id))
                .count()
        };
        AssetsJson {
            assets: project
                .assets
                .iter()
                .map(|asset| {
                    let info = self.assets.get(asset.id);
                    let analysis = self.worker.analysis(asset.id);
                    AssetJson {
                        id: asset.id.0,
                        kind: asset_kind_name(asset.kind).to_owned(),
                        name: info.map_or_else(String::new, |i| i.name.clone()),
                        path: asset.path.clone(),
                        duration: info.map_or(0, |i| i.duration.0),
                        width: info.map_or(0, |i| i.width),
                        height: info.map_or(0, |i| i.height),
                        fps: info.and_then(|i| i.fps),
                        has_video: info.is_some_and(|i| i.has_video),
                        has_audio: info.is_some_and(|i| i.has_audio),
                        missing: info.is_some_and(|i| i.missing),
                        error: info.and_then(|i| i.error.clone()),
                        made_by: asset.made.as_ref().map(|made| made.by.clone()),
                        uses: uses(asset.id),
                        poster: analysis.as_ref().and_then(|a| a.poster.as_ref()).map(|_| {
                            let key = file_key(&asset.path);
                            format!("image://thumbs/asset/{}/{key:x}", asset.id.0)
                        }),
                        credit: asset.credit.clone(),
                        lut_colors: (asset.kind == AssetKind::Lut).then_some(asset.lut_colors),
                        waveform_buckets: analysis.and_then(|a| a.peaks).map_or(0, |p| p.len()),
                    }
                })
                .collect(),
        }
    }

    pub fn assets_json(&self) -> String {
        to_json(&self.assets_snapshot())
    }

    pub fn history_snapshot(&self) -> HistoryJson {
        let history = self.history();
        HistoryJson {
            can_undo: history.can_undo(),
            can_redo: history.can_redo(),
            undo_label: history.undo_label(),
            redo_label: history.redo_label(),
            undo_count: history.undo_len(),
            redo_count: history.redo_len(),
            turn: self.last_turn(),
        }
    }

    pub fn history_json(&self) -> String {
        to_json(&self.history_snapshot())
    }

    pub fn export_json(&self) -> String {
        to_json(&self.export_status().json())
    }

    pub fn registries_json(&self) -> &'static str {
        registries_json()
    }

    /// The recent projects as `[{path, name, folder, exists, modified, poster}]`; `folder` is the
    /// project folder's own name, which tells apart projects that share a title, `modified` the
    /// time of the last save in ms (0 when unknown), and `poster` the picture's file, or "".
    pub fn recent_json(&self) -> String {
        let list: Vec<serde_json::Value> = self
            .recent_projects()
            .into_iter()
            .map(|p| {
                let project_file = p.path.join(reframe_core::store::PROJECT_FILE);
                let modified = std::fs::metadata(&project_file)
                    .and_then(|metadata| metadata.modified())
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |time| time.as_millis() as u64);
                let poster = p.path.join(reframe_core::store::PROJECT_POSTER);
                let poster = if poster.is_file() { poster.display().to_string() } else { String::new() };
                json!({
                    "path": p.path.display().to_string(),
                    "name": p.name,
                    "folder": p.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    "exists": project_file.is_file(),
                    "modified": modified,
                    "poster": poster,
                    "kind": p.kind,
                })
            })
            .collect();
        to_json(&list)
    }

    /// The `shortcuts` snapshot: the sheet's groups and the id-to-sequences map QML dispatches
    /// key events against.
    pub fn shortcuts_snapshot(&self) -> ShortcutsJson {
        let keymap = self.shortcuts();
        let mut groups: Vec<ShortcutGroupJson> = Vec::new();
        for entry in shortcuts::REGISTRY {
            let item = ShortcutEntryJson {
                id: entry.id.to_owned(),
                label: entry.label.to_owned(),
                keys: keymap.sequences(entry.id).to_vec(),
                custom: !keymap
                    .sequences(entry.id)
                    .iter()
                    .map(String::as_str)
                    .eq(entry.keys.iter().copied()),
            };
            match groups.last_mut() {
                Some(group) if group.title == entry.group => group.items.push(item),
                _ => groups.push(ShortcutGroupJson {
                    title: entry.group.to_owned(),
                    items: vec![item],
                }),
            }
        }
        ShortcutsJson {
            bindings: shortcuts::REGISTRY
                .iter()
                .map(|entry| (entry.id.to_owned(), keymap.sequences(entry.id).to_vec()))
                .collect(),
            groups,
        }
    }

    pub fn shortcuts_json(&self) -> String {
        to_json(&self.shortcuts_snapshot())
    }

    /// The small summary the first shell skeleton binds to (`Editor.snapshot`): name, canvas,
    /// frame rate, duration in seconds and counts. Kept so existing QML keeps working.
    pub fn snapshot_json(&self) -> String {
        let project = self.project();
        to_json(&json!({
            "name": project.name,
            "width": project.canvas.width,
            "height": project.canvas.height,
            "fps": project.canvas.frame_rate.as_f64(),
            "duration_secs": project.duration().as_secs_f64(),
            "main_clips": project.timeline.main.clips.len(),
            "overlay_tracks": project.timeline.overlay.len(),
            "audio_tracks": project.timeline.audio.len(),
        }))
    }
}
#[cfg(test)]
mod tests {
    //! Snapshot coverage: every published `*_json` string parses into its typed form with the
    //! documented encoding - integer tick times, `image://` thumbnail URLs, registry ids - over a
    //! real stored project whose only asset is a tiny video generated at test time with
    //! reframe-media's own encoder, driven purely through `invoke_json`. Also covered: the empty
    //! scratch project's shape, the `px` pixel math (exact values plus a proptest over the legal
    //! zoom range) and the `playhead_in` clip boundaries.

    use super::*;
    use crate::audio_engine::silent_factory;
    use crate::state::DEFAULT_PPS;
    use proptest::prelude::*;
    use reframe_core::FrameRate;
    use reframe_frame::{Audio, Frame};
    use reframe_media::{
        AudioCodec, AudioExport, Container, Encoder, ExportSettings, HwPolicy, RateControl,
        VideoCodec,
    };
    use std::path::Path;
    use tempfile::TempDir;

    const TPS: i64 = TICKS_PER_SECOND;

    /// A 96x64 test pattern: a gradient with the frame index burned into the top row.
    fn pattern_frame(width: u32, height: u32, index: u32) -> Frame {
        let mut frame = Frame::new(width, height).expect("frame");
        let bits = 12;
        let cell_w = (width / bits).max(1);
        let cell_h = (height / 4).max(1);
        for y in 0..height {
            for x in 0..width {
                let bit = (x / cell_w).min(bits - 1);
                let pixel = if y < cell_h && x < cell_w * bits {
                    if (index >> bit) & 1 == 1 {
                        [235, 235, 235, 255]
                    } else {
                        [20, 20, 20, 255]
                    }
                } else {
                    [
                        (x * 255 / width.max(1)) as u8 / 2 + 60,
                        (y * 255 / height.max(1)) as u8 / 2 + 60,
                        128,
                        255,
                    ]
                };
                frame.set_pixel(x, y, pixel);
            }
        }
        frame
    }

    /// A one-second 96x64 H.264 MP4 with a 440 Hz tone, written at test time.
    fn tiny_video(path: &Path) {
        let mut settings =
            ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
        settings.hardware = HwPolicy::Off;
        settings.rate_control = RateControl::Crf(10);
        settings.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 1));
        let samples: Vec<f32> = (0..48_000)
            .map(|n| 0.5 * (std::f32::consts::TAU * 440.0 * n as f32 / 48_000.0).sin())
            .collect();
        let tone = Audio::from_interleaved(48_000, 1, samples).expect("audio");
        let mut encoder = Encoder::create(path, &settings).expect("encoder");
        encoder.push_audio(&tone).expect("audio");
        for index in 0..30u32 {
            encoder
                .push_video(&pattern_frame(96, 64, index), i64::from(index))
                .expect("frame");
        }
        encoder.finish().expect("finish");
    }

    /// Runs `name` through the JSON dispatch (the same entry point QML uses) and insists on a
    /// successful round trip of the returned `ActionResult`.
    fn run(state: &mut EditorState, name: &str, args: serde_json::Value) -> ActionResult {
        let json = state.invoke_json(name, &args.to_string());
        let result: ActionResult = serde_json::from_str(&json).expect("result json");
        assert!(result.ok, "{name} failed: {:?}", result.error);
        result
    }

    /// A stored project driven purely through dispatch: an overlay track, one imported video on
    /// the main track, a text clip, a marker, the video clip selected, the playhead inside it and
    /// a keyframe set. Returns the state, the imported asset, the video clip and the project
    /// folder (the last must outlive the session, whose journal writes into it).
    fn built_project() -> (EditorState, Id, Id, TempDir) {
        let dir = TempDir::new().expect("tempdir");
        let mut state = EditorState::with_audio(silent_factory());
        run(
            &mut state,
            "new_project",
            json!({
                "name": "Snapshots",
                "width": 1920,
                "height": 1080,
                "folder": dir.path().display().to_string(),
            }),
        );
        let source = dir.path().join("tiny.mp4");
        tiny_video(&source);
        let imported = run(
            &mut state,
            "import_media",
            json!({ "paths": [source.display().to_string()] }),
        );
        let asset = Id(imported.created[0]);
        run(&mut state, "add_track", json!({ "kind": "overlay" }));
        let placed = run(&mut state, "add_to_timeline", json!({ "asset": asset.0 }));
        let clip = Id(placed.created[0]);
        run(
            &mut state,
            "add_text",
            json!({ "text": "Hello world", "start": 0 }),
        );
        run(
            &mut state,
            "add_marker",
            json!({ "time": TPS, "label": "m", "color": "#FFC400" }),
        );
        run(&mut state, "select", json!({ "clips": [clip.0] }));
        run(&mut state, "seek", json!({ "time": TPS / 2 }));
        run(
            &mut state,
            "set_keyframe",
            json!({ "clip": clip.0, "path": "transform.scale_x", "value": 1.5 }),
        );
        (state, asset, clip, dir)
    }

    #[test]
    fn timeline_json_is_the_documented_encoding() {
        let (mut state, asset, clip, _dir) = built_project();
        for _ in 0..500 {
            if state.worker.analysis(asset).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            state.poll();
        }
        let raw: serde_json::Value = serde_json::from_str(&state.timeline_json()).unwrap();
        let typed: TimelineJson = serde_json::from_value(raw.clone()).unwrap();

        // Times are integer ticks. The timeline carries no playhead, zoom or selection, and no
        // pixel geometry: QML computes positions from the zoom it receives on its own.
        assert!(raw["duration"].is_i64(), "duration is not an integer tick");
        for key in ["playhead", "playhead_x", "duration_x", "pps", "selected"] {
            assert!(raw.get(key).is_none(), "timeline still publishes {key}");
        }
        assert_eq!(typed.header.duration, 3 * TPS);
        assert!(typed.header.snapping);

        // Overlay tracks first, then the main track, then audio tracks.
        let kinds: Vec<&str> = typed.tracks.iter().map(|t| t.row.kind.as_str()).collect();
        assert_eq!(kinds, ["overlay", "main"]);
        let main = typed
            .tracks
            .iter()
            .find(|t| t.row.kind == "main")
            .expect("main track");
        assert_eq!(main.row.index, 0);

        // The imported video clip. Its pixel box, selection flag and waveform samples are not
        // published: the waveform is an image URL the view loads on its own.
        assert_eq!(main.clips.len(), 1);
        assert_eq!(main.row.clip_ids, [main.clips[0].id]);
        let video = &main.clips[0];
        let encoded = serde_json::to_value(video).unwrap();
        for key in ["start", "duration", "end", "trim_in"] {
            assert!(
                encoded[key].is_i64(),
                "clip {key} is not an integer tick: {:?}",
                encoded[key]
            );
        }
        for key in ["x", "width", "selected", "peaks"] {
            assert!(encoded.get(key).is_none(), "clip still publishes {key}");
        }
        assert_eq!(video.id, clip.0);
        assert_eq!(video.track, main.row.id);
        assert_eq!(video.kind, "video");
        assert_eq!(video.name, "tiny.mp4");
        assert_eq!(video.asset, Some(asset.0));
        assert_eq!(video.start, 0);
        assert_eq!(video.end, video.duration);
        assert!(video.duration > 0 && video.duration < 2 * TPS);
        assert_eq!(video.trim_in, 0);
        assert_eq!(video.speed, 1.0);
        assert!(!video.reversed && !video.muted && !video.missing);
        assert!(video.has_audio);
        let waveform = video.waveform.as_deref().expect("waveform URL");
        assert!(waveform.starts_with(&format!("image://waveforms/clip/{}/", clip.0)));
        assert_eq!(video.effect_count, 0);
        assert!(video.has_keyframes);
        assert_eq!(video.transition_in, None);
        assert_eq!(video.transition_out, None);
        let thumb = video.thumb.as_deref().expect("thumbnail strip");
        assert!(thumb.starts_with(&format!("image://thumbs/clip/{}/", clip.0)));
        assert!(thumb.contains(&format!("/{THUMB_HEIGHT}/")));
        assert!(video.thumb_count >= 1 && video.thumb_count <= 64);

        // The text clip has no audio, so no waveform URL.
        let overlay = &typed.tracks[0];
        assert_eq!(overlay.row.index, 0);
        assert_eq!(overlay.clips.len(), 1);
        let text = &overlay.clips[0];
        assert_eq!(text.kind, "text");
        assert_eq!(text.name, "Hello world");
        assert_eq!(text.asset, None);
        assert_eq!(text.start, 0);
        assert_eq!(text.duration, 3 * TPS);
        assert!(!text.has_audio);
        assert_eq!(text.waveform, None);
        assert_eq!(text.thumb, None);
        assert_eq!(text.thumb_count, 0);

        // The marker added through dispatch. Its position is ticks only.
        assert_eq!(typed.header.markers.len(), 1);
        let marker = &typed.header.markers[0];
        assert_eq!(marker.time, TPS);
        assert_eq!(marker.label, "m");
        assert_eq!(marker.color, "#FFC400FF");
        assert!(typed.captions.is_empty());
    }

    #[test]
    fn playhead_zoom_and_selection_are_published_apart() {
        let (state, _asset, clip, _dir) = built_project();
        let playhead: PlayheadJson = serde_json::from_str(&state.playhead_json()).unwrap();
        assert_eq!(playhead.playhead, TPS / 2);
        assert!(!playhead.playing && !playhead.loop_enabled);
        let zoom: ZoomJson = serde_json::from_str(&state.zoom_json()).unwrap();
        assert_eq!(zoom.pps, DEFAULT_PPS);
        let selection: SelectionJson = serde_json::from_str(&state.selection_json()).unwrap();
        assert_eq!(selection.clips, vec![clip.0]);
        assert_eq!(selection.primary, Some(clip.0));
        assert_eq!(selection.track, None);
    }

    #[test]
    fn inspector_json_lists_the_sections_and_the_keyframe_lane() {
        let (state, _asset, clip, _dir) = built_project();
        let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
        assert_eq!(inspector.clip, Some(clip.0));
        assert_eq!(inspector.count, 1);
        assert_eq!(inspector.kind, "video");
        assert_eq!(inspector.name, "tiny.mp4");
        assert_eq!(inspector.start, 0);
        assert!(inspector.duration > 0);
        assert_eq!(inspector.playhead_in_clip, Some(TPS / 2));

        // The sections props.rs emits for a video clip with sound - and only those.
        let ids: Vec<&str> = inspector.sections.iter().map(|s| s.id.as_str()).collect();
        for expected in [
            "transform",
            "crop",
            "opacity",
            "blend",
            "adjust",
            "speed",
            "audio",
        ] {
            assert!(
                ids.contains(&expected),
                "missing section {expected} in {ids:?}"
            );
        }
        for absent in ["mask", "chroma", "filter", "text"] {
            assert!(!ids.contains(&absent), "unexpected section {absent}");
        }

        // Ranges, steps and units come from the property registries.
        let find = |path: &str| {
            inspector
                .sections
                .iter()
                .flat_map(|s| &s.properties)
                .find(|p| p.path == path)
                .expect(path)
        };
        let scale = find("transform.scale_x");
        assert_eq!(scale.kind, "number");
        assert_eq!(scale.min, Some(0.01));
        assert_eq!(scale.max, Some(100.0));
        assert_eq!(scale.step, Some(0.01));
        assert_eq!(scale.unit, None);
        assert!(scale.keyframable);
        assert!(scale.keyframed);
        assert!(scale.key_here);
        let volume = find("audio.volume");
        assert_eq!(volume.unit.as_deref(), Some("dB"));
        assert_eq!(volume.min, Some(-60.0));
        assert_eq!(volume.max, Some(24.0));
        assert_eq!(volume.step, Some(0.1));
        let fade = find("audio.fade_in");
        assert_eq!(fade.kind, "seconds");
        assert_eq!(fade.unit.as_deref(), Some("s"));
        assert_eq!(fade.min, Some(0.0));

        // The keyframe lane added through dispatch.
        assert_eq!(inspector.keyframes.len(), 1);
        let lane = &inspector.keyframes[0];
        assert_eq!(lane.path, "transform.scale_x");
        assert_eq!(lane.keys.len(), 1);
        assert_eq!(lane.keys[0].time, TPS / 2);
        assert_eq!(lane.keys[0].value, 1.5);
        assert_eq!(lane.keys[0].interpolation, "linear");

        // Nothing else is applied to this clip.
        assert!(inspector.effects.is_empty());
        assert_eq!(inspector.filter, None);
        assert_eq!(inspector.transition_in, None);
        assert_eq!(inspector.transition_out, None);
        assert_eq!(inspector.mask, None);
        assert!(!inspector.chroma_key);
    }

    #[test]
    fn assets_and_project_json_report_the_imported_media() {
        let (state, asset, _clip, _dir) = built_project();
        let assets: AssetsJson = serde_json::from_str(&state.assets_json()).unwrap();
        assert_eq!(assets.assets.len(), 1);
        let entry = &assets.assets[0];
        assert_eq!(entry.id, asset.0);
        assert_eq!(entry.kind, "video");
        assert_eq!(entry.name, "tiny.mp4");
        assert_eq!(entry.path, "media/tiny.mp4");
        assert!(entry.duration > 0 && entry.duration < 2 * TPS);
        assert_eq!(entry.width, 96);
        assert_eq!(entry.height, 64);
        assert!((entry.fps.expect("fps") - 30.0).abs() < 0.01);
        assert!(entry.has_video);
        assert!(entry.has_audio);
        assert!(!entry.missing);
        assert_eq!(entry.error, None);
        assert_eq!(entry.uses, 1);
        // `poster` and `waveform_buckets` are filled by the background worker, so whether they
        // have landed yet is timing-dependent; the worker itself is covered by media.rs's tests.

        let project: ProjectJson = serde_json::from_str(&state.project_json()).unwrap();
        assert_eq!(project.name, "Snapshots");
        assert_eq!(project.width, 1920);
        assert_eq!(project.height, 1080);
        assert_eq!(project.fps_num, 30);
        assert_eq!(project.fps_den, 1);
        assert_eq!(project.fps, 30.0);
        assert_eq!(project.aspect, "16:9");
        assert_eq!(project.duration, 3 * TPS);
        assert_eq!(project.clip_count, 2);
        assert_eq!(project.asset_count, 1);
        assert_eq!(project.marker_count, 1);
        assert_eq!(project.cue_count, 0);
        assert!(project.folder.as_deref().is_some_and(|f| !f.is_empty()));
        assert!(project.dirty);
        assert!(project.missing_media.is_empty());
    }

    #[test]
    fn history_json_tracks_undo_and_redo() {
        let (mut state, _asset, _clip, _dir) = built_project();
        let history: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
        assert!(history.can_undo);
        assert!(!history.can_redo);
        assert!(history.undo_count >= 2);
        assert_eq!(history.redo_count, 0);
        assert!(!history.undo_label.expect("undo label").is_empty());
        assert_eq!(history.redo_label, None);

        run(&mut state, "undo", json!({}));
        let undone: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
        assert!(undone.can_redo);
        assert_eq!(undone.redo_count, 1);
        assert_eq!(undone.undo_count + 1, history.undo_count);
        assert!(undone.undo_label.is_some());
        assert!(!undone.redo_label.expect("redo label").is_empty());

        run(&mut state, "redo", json!({}));
        let redone: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
        assert!(!redone.can_redo);
        assert_eq!(redone.undo_count, history.undo_count);
        assert_eq!(redone.redo_count, 0);
    }

    #[test]
    fn registries_json_is_stable_and_complete() {
        let state = EditorState::with_audio(silent_factory());
        let text = state.registries_json();
        assert_eq!(text, registries_json());
        let parsed: RegistriesJson = serde_json::from_str(text).expect("registries parse");

        assert!(!parsed.filters.is_empty());
        for f in &parsed.filters {
            assert!(!f.id.is_empty() && !f.name.is_empty() && !f.category.is_empty());
        }
        assert!(!parsed.effects.is_empty());
        assert!(parsed.effects.iter().any(|e| !e.params.is_empty()));
        for effect in &parsed.effects {
            for param in &effect.params {
                assert!(
                    ["float", "int", "bool", "angle", "seed"].contains(&param.kind.as_str()),
                    "param kind {}",
                    param.kind
                );
                assert!(param.min <= param.max);
            }
        }
        let fade = parsed
            .transitions
            .iter()
            .find(|t| t.id == "fade")
            .expect("fade transition");
        assert_eq!(fade.default_duration, 352_800_000); // the documented 0.5 s default
        assert!(parsed.transitions.iter().any(|t| t.id == "dip_to_black"));
        assert!(parsed.blend_modes.iter().any(|m| m == "normal"));
        assert!(!parsed.animations_in_out.is_empty());
        assert!(!parsed.animations_loop.is_empty());
        assert!(!parsed.camera_presets.is_empty());
        assert!(parsed.camera_presets.iter().any(|id| id == "ken_burns"));
        assert!(!parsed.text_presets.is_empty());
        assert!(!parsed.text_animations.effects.is_empty());
        assert!(!parsed.text_animations.units.is_empty());
        assert!(parsed.voice_presets.iter().any(|v| v.id == "chipmunk"));
        assert!(parsed.voice_presets.iter().any(|v| v.id == "telephone"));
        let vertical = parsed
            .aspect_presets
            .iter()
            .find(|a| a.id == "vertical9x16")
            .expect("vertical aspect");
        assert_eq!((vertical.ratio_w, vertical.ratio_h), (9, 16));
        assert_eq!((vertical.width, vertical.height), (1080, 1920));
        let mp4 = parsed
            .export_presets
            .iter()
            .find(|p| p.id == "mp4-h264")
            .expect("h264 preset");
        assert_eq!(mp4.extension, "mp4");
        assert_eq!(mp4.kind, "video");
        assert!(
            parsed
                .export_presets
                .iter()
                .any(|p| p.id == "gif" && p.kind == "gif")
        );
        assert_eq!(parsed.export_resolutions, vec![480, 720, 1080, 1440, 2160]);
        assert_eq!(
            parsed.export_frame_rates,
            vec![24.0, 25.0, 30.0, 50.0, 60.0]
        );
        assert!(!parsed.adjustments.is_empty());
        assert!(parsed.mask_shapes.iter().any(|s| s == "circle"));
        assert!(parsed.interpolations.iter().any(|s| s == "linear"));
        assert!(parsed.caption_formats.iter().any(|f| f == "srt"));
    }

    #[test]
    fn an_empty_project_publishes_well_formed_snapshots() {
        let state = EditorState::with_audio(silent_factory());

        let timeline: TimelineJson = serde_json::from_str(&state.timeline_json()).unwrap();
        assert_eq!(timeline.tracks.len(), 1);
        assert_eq!(timeline.tracks[0].row.kind, "main");
        assert!(timeline.tracks[0].clips.is_empty());
        assert!(timeline.header.markers.is_empty());
        assert!(timeline.captions.is_empty());
        assert_eq!(timeline.header.duration, 0);

        let playhead: PlayheadJson = serde_json::from_str(&state.playhead_json()).unwrap();
        assert_eq!(playhead.playhead, 0);
        assert_eq!((playhead.loop_start, playhead.loop_end), (0, 0));
        let selection: SelectionJson = serde_json::from_str(&state.selection_json()).unwrap();
        assert_eq!(selection.clips, Vec::<u64>::new());
        assert_eq!(selection.primary, None);
        assert_eq!(selection.track, None);

        let project: ProjectJson = serde_json::from_str(&state.project_json()).unwrap();
        assert_eq!((project.width, project.height), (1080, 1920));
        assert_eq!(project.fps, 30.0);
        assert_eq!(project.aspect, "9:16");
        assert_eq!(project.duration, 0);
        assert_eq!(project.clip_count, 0);
        assert_eq!(project.asset_count, 0);
        assert_eq!(project.marker_count, 0);
        assert_eq!(project.cue_count, 0);
        assert_eq!(project.folder, None);
        assert!(!project.dirty);
        assert!(project.missing_media.is_empty());

        let inspector: InspectorJson = serde_json::from_str(&state.inspector_json()).unwrap();
        assert_eq!(inspector.clip, None);
        assert_eq!(inspector.count, 0);
        assert!(inspector.sections.is_empty());
        assert!(inspector.keyframes.is_empty());

        let assets: AssetsJson = serde_json::from_str(&state.assets_json()).unwrap();
        assert!(assets.assets.is_empty());

        let history: HistoryJson = serde_json::from_str(&state.history_json()).unwrap();
        assert!(!history.can_undo);
        assert!(!history.can_redo);
        assert_eq!(history.undo_label, None);
        assert_eq!(history.redo_label, None);
        assert_eq!(history.undo_count, 0);
        assert_eq!(history.redo_count, 0);

        let export: ExportJson = serde_json::from_str(&state.export_json()).unwrap();
        assert_eq!(export.state, "idle");
        assert_eq!(export.fraction, 0.0);
        assert_eq!(export.output, None);
        assert_eq!(export.error, None);

        let recent: Vec<serde_json::Value> = serde_json::from_str(&state.recent_json()).unwrap();
        assert!(recent.is_empty());
    }

    #[test]
    fn px_converts_ticks_to_pixels_exactly() {
        assert_eq!(px(Ticks(0), 80.0), 0.0);
        assert_eq!(px(Ticks(TPS), 80.0), 80.0);
        assert_eq!(px(Ticks(TPS / 2), 2.0), 1.0);
        assert_eq!(px(Ticks(TPS), 1.0), 1.0);
        assert_eq!(px(Ticks(3 * TPS), 250.0), 750.0);
    }

    proptest! {
        /// Anywhere in the documented zoom range, pixel geometry stays finite and on screen.
        #[test]
        fn px_is_finite_and_non_negative(t in 0i64..(1 << 40), pps in 1.0..=4000.0) {
            let value = px(Ticks(t), pps);
            prop_assert!(value.is_finite());
            prop_assert!(value >= 0.0);
        }
    }

    #[test]
    fn playhead_in_covers_the_clip_boundaries() {
        let mut state = EditorState::with_audio(silent_factory());
        run(
            &mut state,
            "add_text",
            json!({ "text": "one", "start": TPS, "duration": 3 * TPS }),
        );
        run(
            &mut state,
            "add_text",
            json!({ "text": "two", "start": 10 * TPS, "duration": 2 * TPS }),
        );
        let clips: Vec<Id> = state
            .project()
            .timeline
            .tracks()
            .flat_map(|(t, _)| t.clips.iter().map(|c| c.id))
            .collect();
        assert_eq!(clips.len(), 2);
        let first = clips[0];
        let mut at = |t: i64| {
            state.seek(Ticks(t)).expect("seek");
            let clip = state.project().timeline.clip(first).expect("clip");
            state.playhead_in(clip)
        };
        assert_eq!(at(0), None); // before the clip
        assert_eq!(at(TPS), Some(Ticks(0))); // exactly at the start
        assert_eq!(at(2 * TPS), Some(Ticks(TPS))); // inside
        assert_eq!(at(4 * TPS), Some(Ticks(3 * TPS))); // exactly at the end
        assert_eq!(at(6 * TPS), None); // after the clip
    }
}
