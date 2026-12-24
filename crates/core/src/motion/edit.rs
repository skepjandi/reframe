//! The operations on the animations of a clip.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{Animation, AnimationPreset, AnimationSlot, Cut, laid_out};
use crate::clip::Clip;
use crate::op::OpError;
use crate::project::Id;
use crate::time::Ticks;

/// Puts one preset in place of what the whole clip has in this slot. Another length for the same
/// preset leaves the rest of it as it is.
pub(crate) fn set(
    clip: &mut Clip,
    slot: AnimationSlot,
    preset: Option<&AnimationPreset>,
    alloc: &mut dyn FnMut() -> Id,
) {
    let current = clip.animation(slot).cloned();
    let keeps = match (&current, preset) {
        (Some(current), Some(_)) => Some(current.id),
        _ => None,
    };
    retain(clip, |animation| {
        animation.slot != slot || animation.node.is_some() || Some(animation.id) == keeps
    });
    let Some(preset) = preset else {
        return;
    };
    settle(clip, slot);
    let fresh = Animation::new(&preset.id, slot, preset.duration);
    let held = keeps.and_then(|id| clip.animations.iter_mut().find(|a| a.id == id));
    match held {
        Some(held) if held.preset == preset.id => held.duration = preset.duration,
        Some(held) => {
            *held = Animation {
                id: held.id,
                ..fresh
            }
        }
        None => clip.animations.push(Animation {
            id: alloc(),
            ..fresh
        }),
    }
}

pub(crate) fn add(
    clip: &mut Clip,
    added: &[Animation],
    alloc: &mut dyn FnMut() -> Id,
) -> Result<(), OpError> {
    let mut renames = BTreeMap::new();
    for animation in added {
        let mut animation = animation.clone();
        let given = std::mem::replace(&mut animation.id, alloc());
        if let Some(after) = &mut animation.after {
            let id = &mut after.animation;
            *id = renames.get(id).copied().unwrap_or(*id);
        }
        if given.0 != 0 && renames.insert(given, animation.id).is_some() {
            return Err(OpError::BadAnimation(format!("two have the id {given}")));
        }
        settle(clip, animation.slot);
        clip.animations.push(animation);
    }
    Ok(())
}

/// Makes an edge that a split left a true one before something new holds on to it. What is over by
/// then goes, the rest keeps its time as well as it can.
fn settle(clip: &mut Clip, slot: AnimationSlot) {
    let leaves = |slot| slot == AnimationSlot::Out;
    let cut = match leaves(slot) {
        true => &mut clip.animation_cut.tail,
        false => &mut clip.animation_cut.head,
    };
    let cut = std::mem::take(cut);
    if cut == Ticks::ZERO {
        return;
    }
    let ends: BTreeMap<Id, i64> = clip
        .animations
        .iter()
        .zip(laid_out(clip))
        .map(|(animation, span)| (animation.id, span.end()))
        .collect();
    retain(clip, |animation| {
        leaves(animation.slot) != leaves(slot)
            || matches!(animation.slot, AnimationSlot::Loop | AnimationSlot::Whole)
            || ends.get(&animation.id).is_none_or(|end| *end > cut.0)
    });
    for animation in &mut clip.animations {
        if leaves(animation.slot) == leaves(slot) && animation.after.is_none() {
            animation.delay = Ticks((animation.delay.0 - cut.0).max(0));
        }
    }
}

fn index(clip: &Clip, id: Id) -> Result<usize, OpError> {
    let found = clip.animations.iter().position(|a| a.id == id);
    found.ok_or(OpError::MissingAnimation {
        clip: clip.id,
        animation: id,
    })
}

pub(crate) fn update(clip: &mut Clip, id: Id, changes: &Map<String, Value>) -> Result<(), OpError> {
    let at = index(clip, id)?;
    if changes.contains_key("id") {
        return Err(OpError::BadAnimation("an animation keeps its id".into()));
    }
    let bad = |e: serde_json::Error| OpError::BadAnimation(e.to_string());
    let mut value = serde_json::to_value(&clip.animations[at]).map_err(bad)?;
    if let (Some(value), true) = (value.as_object_mut(), changes.contains_key("ease")) {
        value.remove("ease");
    }
    crate::graphic::edit::merge(&mut value, &Value::Object(changes.clone()));
    clip.animations[at] = serde_json::from_value(value).map_err(bad)?;
    Ok(())
}

pub(crate) fn remove(clip: &mut Clip, id: Id) -> Result<(), OpError> {
    index(clip, id)?;
    retain(clip, |animation| animation.id != id);
    Ok(())
}

/// Takes out the animations that `keep` does not want. What was counted from one of them keeps its
/// time.
pub(crate) fn retain(clip: &mut Clip, keep: impl Fn(&Animation) -> bool) {
    let spans = laid_out(clip);
    let gone: Vec<Id> = clip
        .animations
        .iter()
        .filter(|animation| !keep(animation))
        .map(|animation| animation.id)
        .collect();
    if gone.is_empty() {
        return;
    }
    let mut spans = spans.into_iter();
    clip.animations.retain_mut(|animation| {
        let from = spans.next().map_or(0, |span| span.from);
        if animation
            .after
            .is_some_and(|after| gone.contains(&after.animation))
        {
            (animation.after, animation.delay) = (None, Ticks(from));
        }
        !gone.contains(&animation.id)
    });
    if clip.animations.is_empty() {
        clip.animation_cut = Cut::default();
    }
}

/// Forgets the animations of nodes that are gone or have become something they do not work on.
pub(crate) fn tidy(clip: &mut Clip) {
    let kinds = super::Kinds::of(clip);
    let gone: Vec<Id> = clip
        .animations
        .iter()
        .filter(|animation| kinds.fits(animation).is_err())
        .map(|animation| animation.id)
        .collect();
    retain(clip, |animation| !gone.contains(&animation.id));
}
