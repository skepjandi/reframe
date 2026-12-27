//! Parts of a project this build cannot draw or play: an effect, transition or animation from a
//! newer version or from somewhere else. They stay in the project untouched, and rendering goes on
//! without them.

use reframe_core::effects::EffectInstance;
use reframe_core::graphic::NodeKind;
use reframe_core::motion;
use reframe_core::text::TextContent;
use reframe_core::{Clip, ClipKind, Id, Project, Timeline};
use reframe_fx::effects::{self, EffectDef};
use reframe_fx::filters;

use crate::{audio, convert, text};

/// The newest meaning of an effect's settings this build knows ([`EffectInstance::version`]).
const EFFECT_VERSION: u32 = 1;

/// One part that is skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable {
    /// The clip on the timeline, or the compound clip that holds the part somewhere inside.
    pub clip: Id,
    /// `"effect"`, `"filter"`, `"transition"`, `"animation"`, `"text animation"`, `"font"`, `"voice"`,
    /// `"page"`, or `"sign"`: one that a page shows and no font has.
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
    for animation in &clip.animations {
        let known = motion::is_known(animation.slot, &animation.preset);
        missing("animation", &animation.preset, known);
    }
    if let Some(voice) = &clip.audio.voice_effect {
        missing("voice", voice, audio::voice(voice).is_some());
    }
    match &clip.kind {
        ClipKind::Text(content) => of_text(content, &mut missing),
        ClipKind::Compound { timeline } => of_timeline(timeline, shown, found),
        ClipKind::Page(page) => {
            if let Some(why) = page.problem() {
                missing("page", &why, false);
            }
            // Installed fonts do not count: the page would look different on another device.
            if let Ok(page) = page.checked() {
                for family in &page.fonts {
                    missing("font", family, reframe_fx::text::has_own_family(family));
                }
                for sign in reframe_fx::text::not_in_own_fonts(page.signs.iter().copied()) {
                    missing("sign", &sign.to_string(), false);
                }
            }
        }
        ClipKind::Graphic(graphic) => graphic.visit(&mut |node| match &node.kind {
            NodeKind::Text { content, .. } => of_text(content, &mut missing),
            NodeKind::Chart { chart } => of_text(&chart.style, &mut missing),
            _ => {}
        }),
        _ => {}
    }
}

fn of_text(content: &TextContent, missing: &mut dyn FnMut(&'static str, &str, bool)) {
    if let Some(animation) = &content.char_animation {
        let known = text::parse_animation(&animation.id).is_some();
        missing("text animation", &animation.id, known);
    }
    for family in text::families(content) {
        missing("font", family, text::has_font(family));
    }
}
