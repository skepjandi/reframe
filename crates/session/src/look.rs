//! What a choice looks like before it is picked: the project of one tile in the grids of filters, looks,
//! effects, transitions, animations and text styles. The renderer makes the picture, so a tile shows what
//! the choice will do. The clip is shown without its own filter, look, effects and motion: one picture
//! then stays right whatever is picked, and each choice is seen for itself.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use reframe_core::canvas::Background;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{AnimationPreset, AnimationSlot};
use reframe_core::op::Edge;
use reframe_core::visual::{Filter, Transition};
use reframe_core::{Clip, Id, Operation, Project, TICKS_PER_SECOND, Ticks, TrackKind, apply};

use crate::error::{AppError, Result};

/// The pictures of one round of a transition or an animation.
pub const PHASES: u8 = 8;
/// The side of the square a text style is drawn on.
const TEXT_SIDE: u32 = 240;
/// Light and dark letters, outlines and shadows are all seen on it.
const TEXT_GROUND: [u8; 4] = [0x59, 0x61, 0x6B, 0xFF];

pub struct Sample {
    pub project: Project,
    pub at: Ticks,
    /// A look that comes with the app is no asset of the project, so it is put over the picture.
    pub included: Option<PathBuf>,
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

/// The clip with the choice `id` of `kind` applied, and the moment to show. `kind` is `filter`, `lut` (an
/// asset or a look of the app), `effect`, `head` or `tail` (transitions), `in`, `out`, `loop` or `whole`
/// (animations). Without a `phase` something that moves is shown half way.
pub fn sample(
    project: &Project,
    clip: Id,
    kind: &str,
    id: &str,
    phase: Option<u8>,
) -> Result<Sample> {
    let mut project = project.clone();
    let gone = || AppError::missing(format!("clip {} is gone", clip.0));
    let loc = project.timeline.find_clip(clip).ok_or_else(gone)?;
    project.captions = Default::default();
    let Project { timeline, .. } = &mut project;
    for track in timeline
        .overlay
        .iter_mut()
        .chain([&mut timeline.main])
        .chain(&mut timeline.audio)
    {
        if track.id != loc.track {
            track.clips.clear();
        }
    }
    let (track, _) = timeline.track_mut(loc.track).ok_or_else(gone)?;
    let target = track.clips.get_mut(loc.index).ok_or_else(gone)?;
    bare(target);
    let (start, duration) = (target.start.0, target.duration.0);

    // At the speed it has when it is picked, but not over so fast that nothing is seen.
    let round = TICKS_PER_SECOND.min(duration / 2).max(1);
    let animation = |slot| Operation::SetAnimation {
        clip,
        slot,
        animation: Some(AnimationPreset {
            id: id.to_owned(),
            duration: Ticks(round),
        }),
    };
    let transition = |edge| Operation::SetTransition {
        clip,
        edge,
        transition: Some(Transition {
            kind: id.to_owned(),
            duration: Ticks(round),
            ease: Interpolation::Linear,
        }),
    };
    let end = start + duration - round;
    let middle = (start + duration / 2, 0);
    let mut included = None;
    let (op, (from, length)) = match kind {
        "filter" => {
            let filter = Some(Filter {
                id: id.to_owned(),
                intensity: 1.0,
            });
            (Some(Operation::SetFilter { clip, filter }), middle)
        }
        "effect" => {
            let (id, params) = (id.to_owned(), BTreeMap::new());
            (
                Some(Operation::AddEffect {
                    clip,
                    id,
                    params,
                    index: None,
                }),
                middle,
            )
        }
        "lut" => match id.parse() {
            Ok(asset) => (
                Some(Operation::SetLut {
                    clip,
                    lut: Some(Id(asset)),
                }),
                middle,
            ),
            Err(_) => {
                let known = crate::bundled::asset_path(&format!("luts/{id}"));
                let none = || AppError::missing(format!("there is no look {id:?}"));
                included = Some(known.ok_or_else(none)?.0);
                (None, middle)
            }
        },
        "head" => (Some(transition(Edge::Head)), (start, round)),
        "tail" => (Some(transition(Edge::Tail)), (end, round)),
        "in" => (Some(animation(AnimationSlot::In)), (start, round)),
        "out" => (Some(animation(AnimationSlot::Out)), (end, round)),
        "loop" => (Some(animation(AnimationSlot::Loop)), (start, round)),
        "whole" => (Some(animation(AnimationSlot::Whole)), (start, duration)),
        _ => return Err(AppError::invalid(format!("unknown kind of tile {kind:?}"))),
    };
    if let Some(op) = op {
        apply(&mut project, op)?;
    }
    let at = match phase {
        Some(phase) => from + length * (2 * i64::from(phase) + 1) / (2 * i64::from(PHASES)),
        None => from + length / 2,
    };
    Ok(Sample {
        project,
        at: Ticks(at),
        included,
    })
}

/// The name of a text style, written in it.
pub fn text_style(id: &str) -> Result<Sample> {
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
    Ok(Sample {
        project,
        at: Ticks(TICKS_PER_SECOND),
        included: None,
    })
}
