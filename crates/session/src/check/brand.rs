//! Titles and captions that do not go with the brand kit. A note and no more: it may be wanted.

use std::collections::BTreeSet;

use reframe_core::brand::Brand;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::color::Role;
use reframe_core::graphic::{Graphic, NodeKind, Paint};
use reframe_core::{Id, Rgba};

use super::picture::{end, visible};
use super::{Bench, Code};

fn in_kit(color: Rgba, kit: &Brand) -> bool {
    let same = |own: Rgba| (own.r, own.g, own.b) == (color.r, color.g, color.b);
    // Black and white go with everything, and nobody sees a clear colour.
    color.a == 0
        || [Rgba::BLACK, Rgba::WHITE].into_iter().any(same)
        || Role::ALL.iter().any(|role| same(kit.colors.get(*role)))
}

fn colors(clip: &Clip) -> Vec<Rgba> {
    match &clip.kind {
        ClipKind::Text(text) => {
            let spans = text.spans.iter().filter_map(|span| span.color);
            let behind = text.background.map(|behind| behind.color);
            std::iter::once(text.color)
                .chain(spans)
                .chain(behind)
                .collect()
        }
        _ => Vec::new(),
    }
}

fn differs(color: Rgba, font: &str, kit: &Brand) -> Option<String> {
    if !in_kit(color, kit) {
        return Some(format!("the colour {color}"));
    }
    let fonts = [&kit.heading.family, &kit.body.family];
    (!fonts.iter().any(|own| *own == font)).then(|| format!("the font {font}"))
}

/// Texts and shapes of a still.
pub fn of_nodes(bench: &mut Bench, graphic: &Graphic) {
    let Some(kit) = &bench.project.brand else {
        return;
    };
    let mut found = Vec::new();
    graphic.visit(&mut |node| {
        let odd = match (&node.kind, &node.fill) {
            (NodeKind::Text { content, .. }, _) => {
                differs(content.color, &content.font_family, kit)
            }
            (_, Some(Paint::Solid { color })) if !in_kit(*color, kit) => {
                Some(format!("the colour {color}"))
            }
            _ => None,
        };
        if let Some(odd) = odd {
            let message = format!(
                "{:?}: {odd} is not in the brand kit \"{}\"",
                node.name, kit.name
            );
            found.push((node.id, message));
        }
    });
    for (node, message) in found {
        bench.about(Code::OutsideBrand, &[node], message);
    }
}

pub fn compare(bench: &mut Bench) {
    let project = bench.project;
    let Some(kit) = &project.brand else {
        return;
    };
    for clip in visible(project) {
        let ClipKind::Text(text) = &clip.kind else {
            continue;
        };
        let mut odd = colors(clip).into_iter();
        let odd = odd.find_map(|color| differs(color, &text.font_family, kit));
        if let Some(odd) = odd {
            let span = (clip.start, end(clip));
            let message = format!("{odd} is not in the brand kit \"{}\"", kit.name);
            bench.add(Code::OutsideBrand, span, &[clip.id], message);
        }
    }
    // Captions share a style, so one finding says it for all.
    let cues = project.placed_cues();
    let odd: BTreeSet<String> = cues
        .iter()
        .filter_map(|placed| placed.cue.style.as_ref())
        .filter_map(|style| differs(style.color, &style.font_family, kit))
        .collect();
    let none: &[Id] = &[];
    for odd in odd {
        let message = format!("captions: {odd} is not in the brand kit \"{}\"", kit.name);
        bench.add(Code::OutsideBrand, bench.whole(), none, message);
    }
}
