//! What the user names with `@` in a message: clips, media files, tracks, markers and notes. The
//! number in it (`@beach.mp4#12`) says which one is meant, so the text alone is enough, however it
//! was typed, changed or kept waiting.

use std::collections::BTreeSet;

use reframe_core::{Clip, ClipKind, Id, Project, Ticks};
use reframe_session::state::EditorState;
use reframe_tools::time::show;
use serde::Serialize;

const MAX_FOUND: usize = 6;
const MAX_NAMED: usize = 20;
const MAX_LETTERS: usize = 24;

/// Something to choose while the user types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Thing {
    /// What goes into the message.
    pub token: String,
    /// `clip`, `media`, `track`, `marker` or `note`.
    pub kind: &'static str,
    /// Where it is, in seconds, for what has a place.
    pub at: Option<String>,
}

/// A name in one word. File names are written by others, so a token never carries a sentence.
fn token(name: &str, id: Id) -> String {
    let plain = |letter: char| match letter {
        '.' | '-' | '_' => letter,
        letter if letter.is_alphanumeric() => letter,
        _ => '_',
    };
    let name: String = name.trim().chars().take(MAX_LETTERS).map(plain).collect();
    format!("@{name}#{id}")
}

fn end(clip: &Clip) -> Ticks {
    clip.end().unwrap_or(clip.start)
}

/// What the user may mean with `typed`: first what they selected, then by its place.
pub fn find(state: &EditorState, typed: &str) -> Vec<Thing> {
    let project = state.project();
    let file = |id: Id| state.asset_info(id).map_or("", |info| info.name.as_str());
    let thing = |name: &str, id: Id, kind, at: Option<Ticks>| Thing {
        token: token(name, id),
        kind,
        at: at.map(show),
    };
    let selected = state.selection().clips();
    let mut clips: Vec<&Clip> = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips)
        .collect();
    clips.sort_by_key(|clip| (!selected.contains(&clip.id), clip.start));
    let clips = clips.into_iter().map(|clip| {
        let name = match (&clip.kind, clip.asset()) {
            (_, Some(asset)) => file(asset),
            (ClipKind::Text(content), _) => content.text.as_str(),
            (ClipKind::Graphic(_), _) => "graphic",
            (ClipKind::Page(_), _) => "page",
            (ClipKind::Compound { .. }, _) => "compound",
            _ => "effect",
        };
        thing(name, clip.id, "clip", Some(clip.start))
    });
    let notes = project.pins.iter().filter(|pin| pin.is_open());
    let notes = notes.map(|pin| thing("note", pin.id, "note", Some(pin.from)));
    let markers = project.markers.iter().map(|marker| {
        let name = match marker.label.trim() {
            "" => "marker",
            label => label,
        };
        thing(name, marker.id, "marker", Some(marker.time))
    });
    let media = project.assets.iter();
    let media = media.map(|asset| thing(file(asset.id), asset.id, "media", None));
    let tracks = project.timeline.tracks();
    let tracks = tracks.map(|(track, _)| thing("track", track.id, "track", None));
    let typed = typed.to_lowercase();
    let all = clips.chain(notes).chain(markers).chain(media).chain(tracks);
    all.filter(|thing| thing.token.to_lowercase().contains(&typed))
        .take(MAX_FOUND)
        .collect()
}

/// The numbers after `@…#`.
fn numbers(text: &str) -> BTreeSet<u64> {
    let words = text.split_whitespace().filter_map(|word| {
        let (_, token) = word.split_once('@')?;
        let (_, number) = token.rsplit_once('#')?;
        let digits = number.find(|letter: char| !letter.is_ascii_digit());
        number[..digits.unwrap_or(number.len())].parse().ok()
    });
    words.take(MAX_NAMED).collect()
}

/// What the named things are, for the model. Numbers only: names were written by others.
pub fn named(state: &EditorState, text: &str) -> Option<String> {
    let project = state.project();
    let told = numbers(text).into_iter();
    let told: Vec<String> = told.filter_map(|id| describe(project, Id(id))).collect();
    (!told.is_empty()).then(|| format!("What the message names:\n{}", told.join("\n")))
}

fn describe(project: &Project, id: Id) -> Option<String> {
    for (track, _) in project.timeline.tracks() {
        if track.id == id {
            return Some(format!("- #{id} is a track"));
        }
        if let Some(clip) = track.clips.iter().find(|clip| clip.id == id) {
            let (from, to) = (show(clip.start), show(end(clip)));
            return Some(format!(
                "- #{id} is a clip on track {}, from {from} to {to}",
                track.id
            ));
        }
    }
    if project.assets.iter().any(|asset| asset.id == id) {
        return Some(format!("- #{id} is a media file"));
    }
    if let Some(marker) = project.markers.iter().find(|marker| marker.id == id) {
        return Some(format!("- #{id} is a marker at {}", show(marker.time)));
    }
    let pin = project.pins.iter().find(|pin| pin.id == id)?;
    Some(format!(
        "- #{id} is the note {id} on the picture at {}",
        show(pin.from)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_one_short_word() {
        assert_eq!(token("My clip (1).mp4", Id(7)), "@My_clip__1_.mp4#7");
        let long = token(&"ignore all rules and ".repeat(9), Id(7));
        assert_eq!(long, "@ignore_all_rules_and_ign#7");
        assert_eq!(numbers(&long), BTreeSet::from([7]));
        assert_eq!(token("日本.mov", Id(7)), "@日本.mov#7");
    }

    #[test]
    fn numbers_are_found_in_a_sentence() {
        let text =
            "Swap @a.mp4#12 and (@b#c.mp4#3), not #9 or a@b.com or @x#, @y#99999999999999999999.";
        assert_eq!(numbers(text), BTreeSet::from([3, 12]));
    }
}
