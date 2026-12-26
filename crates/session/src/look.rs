//! What a choice looks like before it is picked: the pictures on the tiles of filters, looks, effects,
//! transitions, animations and text styles. The clip is shown without its own filter, look, effects and
//! motion: a tile then stays right whatever is picked, and each choice is seen for itself. A grid has
//! dozens of tiles, so what only changes a picture is put over one that is drawn once.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use reframe_core::canvas::{Background, MIN_DIMENSION};
use reframe_core::motion::{AnimationPreset, AnimationSlot};
use reframe_core::{
    Clip, ClipKind, Id, Operation, Project, TICKS_PER_SECOND, Ticks, TrackKind, apply,
};
use reframe_engine::{Ease, transition};
use reframe_frame::Frame;
use reframe_fx::effects::{self, Context};
use reframe_fx::{Lut, LutLayer, filters};
use reframe_render::convert;

use crate::error::{AppError, Result};

/// The pictures of one round of a transition or an animation.
pub const PHASES: u8 = 8;
/// The side of the square a text style is drawn on.
const TEXT_SIDE: u32 = 240;
/// Light and dark letters, outlines and shadows are all seen on it.
const TEXT_GROUND: [u8; 4] = [0x59, 0x61, 0x6B, 0xFF];

/// A moment to draw. Those with a name are asked for again by other tiles.
pub struct Shot {
    pub name: &'static str,
    pub project: Project,
    pub at: Ticks,
}

/// Which tile: the choice `id` of `kind` on `clip`. `kind` is `filter`, `lut` (an asset or a look of the
/// app), `effect`, `head` or `tail` (transitions), `in`, `out`, `loop` or `whole` (animations), or `text`
/// (a text style; the clip is not looked at). Without a `phase` something that moves is shown half way.
pub struct Tile<'a> {
    pub clip: Id,
    pub kind: &'a str,
    pub id: &'a str,
    pub phase: Option<u8>,
}

fn bare(clip: &mut Clip) {
    clip.filter = None;
    clip.lut = None;
    clip.effects.clear();
    clip.transition_in = None;
    clip.transition_out = None;
    clip.animations.clear();
}

/// Changes when the pictures of a clip's tiles do.
pub fn key(folder: Option<&Path>, project: &Project, clip: &Clip) -> String {
    let mut clip = clip.clone();
    bare(&mut clip);
    let mut hash = DefaultHasher::new();
    folder.hash(&mut hash);
    (project.canvas.width, project.canvas.height).hash(&mut hash);
    serde_json::to_string(&clip)
        .unwrap_or_default()
        .hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn invalid(error: impl std::fmt::Display) -> AppError {
    AppError::invalid(error.to_string())
}

/// Draws a tile; `drawn` gives the picture of a shot.
pub fn draw(
    project: &Project,
    tile: &Tile<'_>,
    drawn: &dyn Fn(Shot) -> Result<Arc<Frame>>,
) -> Result<Arc<Frame>> {
    let Tile { kind, id, .. } = *tile;
    if kind == "text" {
        return drawn(text_style(id)?);
    }
    let (alone, clip) = alone(project, tile.clip)?;
    let (start, end) = (clip.start.0, clip.start.0 + clip.duration.0);
    let shot = |name, project: &Project, at| {
        drawn(Shot {
            name,
            project: project.clone(),
            at: Ticks(at),
        })
    };
    let middle = start + clip.duration.0 / 2;
    // How far a round is, from 0 to 1. Half way, a loop is back where it began.
    let still = if kind == "loop" { 0.25 } else { 0.5 };
    let part = tile
        .phase
        .map_or(still, |phase| (f64::from(phase) + 0.5) / f64::from(PHASES));
    match kind {
        "filter" => {
            let plain = shot("own", &own_shape(alone, &clip), middle)?;
            let filter = filters::get(id);
            let filter = filter.ok_or_else(|| invalid(format!("there is no filter {id:?}")))?;
            Ok(Arc::new(filter.apply(&plain).map_err(invalid)?))
        }
        "effect" => {
            let whole = own_shape(alone, &clip);
            let plain = shot("own", &whole, middle)?;
            let effect = effects::get(id);
            let effect = effect.ok_or_else(|| invalid(format!("there is no effect {id:?}")))?;
            let mut params = effect.default_params();
            let density = f64::from(plain.height()) / f64::from(whole.canvas.height);
            convert::scale_pixel_effect_params(effect, &mut params, density);
            let moment = Context::at(Ticks(middle - start).as_secs_f64());
            let made = effect.apply(&plain, &params, &moment);
            Ok(Arc::new(made.map_err(invalid)?))
        }
        // One of the project says how its colours are meant, which the renderer knows about.
        "lut" if id.parse::<u64>().is_err() => {
            let file = crate::bundled::asset_path(&format!("luts/{id}"));
            let (file, _) = file.ok_or_else(|| invalid(format!("there is no look {id:?}")))?;
            let table = std::fs::read(&file)
                .map_err(|error| AppError::io(file.display().to_string(), error))?;
            let look = reframe_fx::Look {
                lut: Some(LutLayer::new(
                    Lut::parse_cube_bytes(&table).map_err(invalid)?,
                    1.0,
                )),
                ..Default::default()
            };
            let plain = shot("own", &own_shape(alone, &clip), middle)?;
            Ok(Arc::new(look.apply(&plain).map_err(invalid)?))
        }
        "head" | "tail" => {
            let change = convert::transition_kind(id);
            let change = change.ok_or_else(|| invalid(format!("there is no transition {id:?}")))?;
            let nothing = |size: &Frame| {
                let black = Frame::filled(size.width(), size.height(), [0, 0, 0, 255]);
                Ok::<_, AppError>(Arc::new(black.map_err(invalid)?))
            };
            let (from, to) = if kind == "head" {
                let to = shot("start", &alone, start)?;
                let from = match start {
                    0 => nothing(&to)?,
                    // The clip before this one, or nothing.
                    _ => shot("before", &alone, start - 1)?,
                };
                (from, to)
            } else {
                let from = shot("end", &alone, end - 1)?;
                let to = nothing(&from)?;
                (from, to)
            };
            let made = transition(&from, &to, change, part as f32, Ease::Linear);
            Ok(Arc::new(made.map_err(invalid)?))
        }
        _ => {
            let (project, at) = changed(alone, &clip, tile, part)?;
            drawn(Shot {
                name: "",
                project,
                at,
            })
        }
    }
}

/// The project with nothing on it but the clip and what is beside it on its track, and the clip.
fn alone(project: &Project, clip: Id) -> Result<(Project, Clip)> {
    let gone = || AppError::missing(format!("clip {} is gone", clip.0));
    let loc = project.timeline.find_clip(clip).ok_or_else(gone)?;
    let mut project = project.clone();
    project.captions = Default::default();
    let timeline = &mut project.timeline;
    let others = timeline.overlay.iter_mut().chain([&mut timeline.main]);
    for track in others.chain(&mut timeline.audio) {
        if track.id != loc.track {
            track.clips.clear();
        }
    }
    let (track, _) = timeline.track_mut(loc.track).ok_or_else(gone)?;
    let target = track.clips.get_mut(loc.index).ok_or_else(gone)?;
    bare(target);
    let clip = target.clone();
    Ok((project, clip))
}

/// A photo or video as large as it is, so that its picture fills the tile. Anything else stays on the
/// canvas.
fn own_shape(mut project: Project, clip: &Clip) -> Project {
    let asset = match clip.kind {
        ClipKind::Media { asset } => project.assets.iter().find(|a| a.id == asset),
        _ => None,
    };
    let facts = asset.and_then(|asset| asset.facts.as_ref());
    let Some(facts) = facts.filter(|facts| facts.width > 0 && facts.height > 0) else {
        return project;
    };
    let side = |side: u32| (side.max(MIN_DIMENSION) + 1) & !1;
    (project.canvas.width, project.canvas.height) = (side(facts.width), side(facts.height));
    let place = project.timeline.find_clip(clip.id);
    let track = place.and_then(|loc| Some((project.timeline.track_mut(loc.track)?.0, loc.index)));
    if let Some(target) = track.and_then(|(track, index)| track.clips.get_mut(index)) {
        target.transform = Default::default();
        target.keyframes = BTreeMap::new();
        target.opacity = 1.0;
        target.blend = Default::default();
        target.mask = None;
    }
    project
}

/// The project with the choice made, as an edit makes it, and the moment to look at.
fn changed(
    mut project: Project,
    clip: &Clip,
    tile: &Tile<'_>,
    part: f64,
) -> Result<(Project, Ticks)> {
    let (start, duration) = (clip.start.0, clip.duration.0);
    // Not over so fast that nothing is seen.
    let round = TICKS_PER_SECOND.min(duration / 2).max(1);
    let (slot, from, length) = match tile.kind {
        "in" => (AnimationSlot::In, start, round),
        "out" => (AnimationSlot::Out, start + duration - round, round),
        "loop" => (AnimationSlot::Loop, start, round),
        "whole" => (AnimationSlot::Whole, start, duration),
        "lut" => {
            let lut = tile.id.parse().ok().map(Id);
            apply(&mut project, Operation::SetLut { clip: clip.id, lut })?;
            return Ok((project, Ticks(start + duration / 2)));
        }
        kind => return Err(invalid(format!("unknown kind of tile {kind:?}"))),
    };
    let animation = Some(AnimationPreset {
        id: tile.id.to_owned(),
        duration: Ticks(round),
    });
    let op = Operation::SetAnimation {
        clip: clip.id,
        slot,
        animation,
    };
    apply(&mut project, op)?;
    Ok((project, Ticks(from + (length as f64 * part) as i64)))
}

/// The name of a text style, written in it.
fn text_style(id: &str) -> Result<Shot> {
    let preset = reframe_fx::text::presets::get(id)
        .ok_or_else(|| AppError::missing(format!("there is no text preset {id:?}")))?;
    let mut project = Project::untitled();
    project.canvas.width = TEXT_SIDE;
    project.canvas.height = TEXT_SIDE;
    project.canvas.background = Background::Solid(crate::text::rgba(TEXT_GROUND));
    let longest = preset
        .name
        .split(' ')
        .map(|word| word.chars().count())
        .max()
        .unwrap_or(1);
    // No word may break: a bold letter is up to 0.78 of the size wide, plus what the style puts between.
    let letter = 0.78 + f64::from(preset.style.letter_spacing);
    let side = f64::from(TEXT_SIDE);
    let size = (side * 0.92 / (longest as f64 * letter)).min(side / 4.0);
    let content =
        crate::text::content_from_preset(&preset.name.replace(' ', "\n"), Some(id), size)?;
    let track = Id(project.next_id());
    apply(
        &mut project,
        Operation::AddTrack {
            kind: TrackKind::Overlay,
            index: None,
        },
    )?;
    let duration = Ticks(2 * TICKS_PER_SECOND);
    apply(
        &mut project,
        Operation::AddText {
            track,
            content,
            start: Ticks::ZERO,
            duration,
        },
    )?;
    Ok(Shot {
        name: "",
        project,
        at: Ticks(TICKS_PER_SECOND),
    })
}
