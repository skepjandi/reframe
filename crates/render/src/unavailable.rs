//! Parts of a project this build cannot draw or play: an effect, transition or animation from a
//! newer version or from somewhere else. They stay in the project untouched, and rendering goes on
//! without them.

use reframe_core::effects::EffectInstance;
use reframe_core::graphic::NodeKind;
use reframe_core::{Clip, ClipKind, Id, Project, Timeline};
use reframe_fx::effects::{self, EffectDef};
use reframe_fx::filters;

use crate::anim::{self, Slot};
use crate::{audio, convert, text};

/// The newest meaning of an effect's settings this build knows ([`EffectInstance::version`]).
const EFFECT_VERSION: u32 = 1;

/// One part that is skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable {
    /// The clip on the timeline, or the compound clip that holds the part somewhere inside.
    pub clip: Id,
    /// `"effect"`, `"filter"`, `"transition"`, `"animation"`, `"text animation"` or `"voice"`.
    pub what: &'static str,
    pub id: String,
}

/// The definition of an effect on a clip, when this build has it in that version.
pub fn effect(instance: &EffectInstance) -> Option<&'static EffectDef> {
    effects::get(&instance.id).filter(|_| instance.version <= EFFECT_VERSION)
}

/// Everything in `project` that rendering leaves out, in timeline order.
pub fn unavailable(project: &Project) -> Vec<Unavailable> {
    let mut found = Vec::new();
    for (track, _) in project.timeline.tracks() {
        for clip in &track.clips {
            of_clip(clip, clip.id, &mut found);
        }
    }
    found
}

fn of_timeline(timeline: &Timeline, shown: Id, found: &mut Vec<Unavailable>) {
    for (track, _) in timeline.tracks() {
        for clip in &track.clips {
            of_clip(clip, shown, found);
        }
    }
}

fn of_clip(clip: &Clip, shown: Id, found: &mut Vec<Unavailable>) {
    let mut missing = |what, id: &str, known: bool| {
        if !known {
            found.push(Unavailable {
                clip: shown,
                what,
                id: id.to_owned(),
            });
        }
    };
    for instance in &clip.effects {
        missing("effect", &instance.id, effect(instance).is_some());
    }
    if let Some(filter) = &clip.filter {
        missing("filter", &filter.id, filters::get(&filter.id).is_some());
    }
    for cut in [&clip.transition_in, &clip.transition_out]
        .into_iter()
        .flatten()
    {
        missing(
            "transition",
            &cut.kind,
            convert::transition_kind(&cut.kind).is_some(),
        );
    }
    for (slot, animation) in [
        (Slot::In, &clip.animation_in),
        (Slot::Out, &clip.animation_out),
        (Slot::Loop, &clip.animation_loop),
    ] {
        if let Some(animation) = animation {
            missing(
                "animation",
                &animation.id,
                anim::is_known(slot, &animation.id),
            );
        }
    }
    if let Some(voice) = &clip.audio.voice_effect {
        missing("voice", voice, audio::voice(voice).is_some());
    }
    match &clip.kind {
        ClipKind::Text(content) => {
            if let Some(animation) = &content.char_animation {
                let known = text::parse_animation(&animation.id).is_some();
                missing("text animation", &animation.id, known);
            }
        }
        ClipKind::Compound { timeline } => of_timeline(timeline, shown, found),
        ClipKind::Graphic(graphic) => graphic.visit(&mut |node| {
            if let NodeKind::Text { content, .. } = &node.kind
                && let Some(animation) = &content.char_animation
            {
                let known = text::parse_animation(&animation.id).is_some();
                missing("text animation", &animation.id, known);
            }
        }),
        _ => {}
    }
}
