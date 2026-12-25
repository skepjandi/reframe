//! How the parts of a graphic move: trying a preset, adding it, and changing it.

use std::sync::Arc;

use reframe_core::motion::{Animation, AnimationSlot, IN_OUT, IN_OUT_PARTS, LOOPS, ONCE, PATHS};
use reframe_core::project::Project;
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::{Id, Operation, Ticks};
use serde_json::{Map, Value};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

const USUAL: Ticks = Ticks(TICKS_PER_SECOND / 2);
const LOOP: Ticks = Ticks(2 * TICKS_PER_SECOND);

/// The project with a preset that is only being looked at, and the time shown of it.
pub(crate) struct Tried {
    preset: String,
    slot: AnimationSlot,
    revision: u64,
    span: [Ticks; 2],
    pub(crate) project: Arc<Project>,
    pub(crate) time: Ticks,
}

fn slot(name: &str) -> Result<AnimationSlot> {
    Ok(match name {
        "in" => AnimationSlot::In,
        "out" => AnimationSlot::Out,
        "loop" => AnimationSlot::Loop,
        "once" => AnimationSlot::Once,
        other => return Err(AppError::invalid(format!("there is no slot {other:?}"))),
    })
}

/// The presets that need nothing more than a node, by slot.
pub fn presets(slot: &str) -> Vec<&'static str> {
    let lists: &[&[&str]] = match slot {
        "in" | "out" => &[&IN_OUT, &IN_OUT_PARTS],
        "loop" => &[&LOOPS],
        "once" => &[&ONCE],
        _ => &[],
    };
    let all = lists.iter().flat_map(|list| list.iter().copied());
    all.filter(|preset| !PATHS.contains(preset)).collect()
}

impl EditorState {
    fn new_motion(&self, preset: &str, slot_name: &str) -> Result<Vec<Animation>> {
        let slot = slot(slot_name)?;
        if !presets(slot_name).contains(&preset) {
            return Err(AppError::invalid(format!(
                "there is no animation {preset:?} for {slot_name}"
            )));
        }
        let nodes = self.selected_nodes();
        if nodes.is_empty() {
            return Err(AppError::state("select something in the graphic first"));
        }
        let length = if slot == AnimationSlot::Loop {
            LOOP
        } else {
            USUAL
        };
        let clip = self.clip(self.open_clip()?)?;
        self.refuse_to_move_a_still(clip.id)?;
        let length = Ticks(length.0.min(clip.duration.0.max(1)));
        let of = |node: &Id| Animation {
            node: Some(*node),
            ..Animation::new(preset, slot, length)
        };
        Ok(nodes.iter().map(of).collect())
    }

    /// Shows the selection with a preset, `part` of the way through it, without changing anything.
    /// `None` shows the project as it is.
    pub fn try_motion(&mut self, tried: Option<(&str, &str, f64)>) {
        let shown = self.tried_motion.is_some();
        let Some((preset, slot_name, part)) = tried else {
            if shown {
                self.tried_motion = None;
                self.request_preview();
            }
            return;
        };
        let known = self.tried_motion.take().filter(|tried| {
            tried.preset == preset
                && slot(slot_name).is_ok_and(|slot| slot == tried.slot)
                && tried.revision == self.revision
        });
        let tried = known.or_else(|| self.with_motion(preset, slot_name));
        if let Some(mut tried) = tried {
            let [from, to] = tried.span;
            let long = (to.0 - from.0) as f64;
            tried.time = Ticks(from.0 + (long * part.clamp(0.0, 1.0)) as i64);
            self.tried_motion = Some(tried);
        }
        self.request_preview();
    }

    fn with_motion(&self, preset: &str, slot_name: &str) -> Option<Tried> {
        let clip = self.open_clip().ok()?;
        let animations = self.new_motion(preset, slot_name).ok()?;
        let slot = slot(slot_name).ok()?;
        let mut project = self.project().clone();
        let before = super::clip_in(&project, clip).ok()?.animations.iter();
        // In place of what is there for the same slot, as it would look alone.
        let nodes = self.selected_nodes();
        let same = before.filter(|a| a.slot == slot && a.node.is_some_and(|n| nodes.contains(&n)));
        let mut ops: Vec<Operation> = same
            .map(|a| Operation::RemoveAnimation {
                clip,
                animation: a.id,
            })
            .collect();
        ops.push(Operation::AddAnimations { clip, animations });
        reframe_core::apply(&mut project, Operation::Batch { ops }).ok()?;
        let shown = super::clip_in(&project, clip).ok()?;
        let (from, to) = shown.animation_times().last().copied()?;
        let span = [from, to].map(|time| Ticks(shown.start.0 + time.0));
        // A loop is as long as the clip; one round is enough to see it.
        let span = match slot {
            AnimationSlot::Loop => [span[0], Ticks(span[1].0.min(span[0].0 + LOOP.0))],
            _ => span,
        };
        Some(Tried {
            preset: preset.to_owned(),
            slot,
            revision: self.revision,
            span,
            project: Arc::new(project),
            time: Ticks::ZERO,
        })
    }

    pub fn add_motion(&mut self, preset: &str, slot: &str) -> Result<Outcome> {
        let animations = self.new_motion(preset, slot)?;
        let clip = self.open_clip()?;
        self.try_motion(None);
        self.batch(vec![Operation::AddAnimations { clip, animations }])
    }

    /// Changes fields of an animation, as the project file names them. `from` and `to` are its first
    /// and last moment in the clip instead, as dragged on the timeline.
    pub fn set_motion(&mut self, animation: Id, set: &Map<String, Value>) -> Result<Outcome> {
        let clip = self.open_clip()?;
        let found = self.clip(clip)?;
        let times = found.animation_times();
        let place = found.animations.iter().position(|a| a.id == animation);
        let place = place.ok_or_else(|| AppError::missing("the animation is gone"))?;
        let (own, (from, to)) = (&found.animations[place], times[place]);
        let mut changes = set.clone();
        let time = |value: Option<Value>, or: Ticks| -> Result<Ticks> {
            match value {
                None => Ok(or),
                Some(value) => {
                    let ticks = value.as_i64().or_else(|| value.as_str()?.parse().ok());
                    let ticks = ticks.ok_or_else(|| AppError::invalid("a time is in ticks"))?;
                    Ok(Ticks(ticks.clamp(0, found.duration.0)))
                }
            }
        };
        let (new_from, new_to) = (changes.remove("from"), changes.remove("to"));
        // A move of the camera is as long as the clip.
        let fixed = own.slot == AnimationSlot::Whole;
        if !fixed && (new_from.is_some() || new_to.is_some()) {
            let (new_from, new_to) = (time(new_from, from)?, time(new_to, to)?);
            // An exit is counted from the end.
            let later = match own.slot {
                AnimationSlot::Out => to.0 - new_to.0,
                _ => new_from.0 - from.0,
            };
            let least = if own.after.is_some() { i64::MIN } else { 0 };
            changes.insert("delay".into(), (own.delay.0 + later).max(least).into());
            if own.slot != AnimationSlot::Loop {
                let longer = (new_to.0 - new_from.0) - (to.0 - from.0);
                changes.insert("duration".into(), (own.duration.0 + longer).max(1).into());
            }
        }
        if changes.is_empty() {
            return Ok(Outcome::none());
        }
        self.batch(vec![Operation::UpdateAnimation {
            clip,
            animation,
            changes,
        }])
    }

    pub fn remove_motion(&mut self, animation: Id) -> Result<Outcome> {
        let clip = self.open_clip()?;
        self.batch(vec![Operation::RemoveAnimation { clip, animation }])
    }
}
