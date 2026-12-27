//! Whose work a file is, and what has to be said about it when a video is published.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::canvas::Background;
use crate::clip::ClipKind;
use crate::project::{Asset, Id, Project, Timeline, Track, TrackKind};
use crate::visual::{FieldResult, check};

const MAX_LETTERS: usize = 300;

/// What the user, or whoever brought the file, said about it. Nobody checked it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Credit {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Its name or short form: `CC BY 4.0`, `Bought at …`, `My own`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub licence: String,
    /// Where it comes from, an address for example. Shown and never opened by itself.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}

/// What a licence asks for, as far as its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Terms {
    /// Nothing is known.
    Unknown,
    /// Not for work that earns money.
    NonCommercial,
    /// Not to be changed, which cutting may be.
    NoChanges,
    /// The author has to be named.
    Attribution,
    /// Nothing to do.
    Free,
}

impl Credit {
    pub fn validate(&self) -> FieldResult {
        let fits = |text: &String| {
            text.chars().count() <= MAX_LETTERS && !text.chars().any(char::is_control)
        };
        check(fits(&self.title), "credit.title")?;
        check(fits(&self.author), "credit.author")?;
        check(fits(&self.licence), "credit.licence")?;
        check(fits(&self.source), "credit.source")
    }

    pub fn is_empty(&self) -> bool {
        *self == Credit::default()
    }

    pub fn terms(&self) -> Terms {
        let licence = self.licence.to_lowercase();
        let words: BTreeSet<&str> = licence
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let has = |any: &[&str]| any.iter().any(|word| words.contains(word));
        if words.is_empty() {
            Terms::Unknown
        } else if has(&["nc", "noncommercial"]) || licence.contains("non-commercial") {
            Terms::NonCommercial
        } else if has(&["nd", "noderivatives", "noderivs"]) {
            Terms::NoChanges
        } else if has(&["by", "attribution"]) {
            Terms::Attribution
        } else {
            Terms::Free
        }
    }

    /// One line for a list of credits. `name` is that of the file.
    fn line(&self, name: &str) -> String {
        let title = if self.title.is_empty() {
            name
        } else {
            &self.title
        };
        let mut line = title.to_owned();
        let more = [
            (" by ", &self.author),
            (", ", &self.licence),
            (", ", &self.source),
        ];
        for (before, part) in more.into_iter().filter(|(_, part)| !part.is_empty()) {
            line.push_str(before);
            line.push_str(part);
        }
        line
    }
}

/// A file that the video uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub asset: Id,
    pub name: String,
    pub credit: Credit,
    pub terms: Terms,
}

fn collect(timeline: &Timeline, found: &mut BTreeSet<Id>) {
    // What is neither seen nor heard is not in the video.
    let silent = |(track, kind): &(&Track, TrackKind)| {
        track.muted && (track.hidden || *kind == TrackKind::Audio)
    };
    for (track, _) in timeline.tracks().filter(|track| !silent(track)) {
        for clip in &track.clips {
            found.extend(clip.asset());
            found.extend(clip.lut);
            match &clip.kind {
                ClipKind::Compound { timeline } => collect(timeline, found),
                ClipKind::Page(page) => found.extend(page.assets()),
                ClipKind::Graphic(graphic) => {
                    found.extend(graphic.assets());
                    found.extend(graphic.luts());
                }
                _ => {}
            }
        }
    }
}

/// The files the video uses, by name. One that is only in the project is left out, and so are fonts:
/// a video may show text in any font that may be in the project.
pub fn used(project: &Project) -> Vec<Used> {
    let mut ids = BTreeSet::new();
    collect(&project.timeline, &mut ids);
    if let Background::Image { asset, .. } = project.canvas.background {
        ids.insert(asset);
    }
    let assets = project
        .assets
        .iter()
        .filter(|asset| ids.contains(&asset.id));
    let mut used: Vec<Used> = assets
        .map(|asset| {
            let credit = asset.credit.clone().unwrap_or_default();
            Used {
                asset: asset.id,
                name: name(asset).to_owned(),
                terms: credit.terms(),
                credit,
            }
        })
        .collect();
    used.sort_by(|a, b| (&a.name, a.asset).cmp(&(&b.name, b.asset)));
    used
}

fn name(asset: &Asset) -> &str {
    asset.path.rsplit('/').next().unwrap_or(&asset.path)
}

/// The text that goes beside a video. `None`: nothing in it has a credit.
pub fn text(project: &Project) -> Option<String> {
    let used = used(project);
    let named: BTreeSet<String> = used
        .iter()
        .filter(|used| !used.credit.is_empty())
        .map(|used| used.credit.line(&used.name))
        .collect();
    if named.is_empty() {
        return None;
    }
    let mut text = format!("{}\n\nMade with:\n", project.name);
    for line in named {
        // Writing to a string cannot fail.
        let _ = writeln!(text, "- {line}");
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Clip;
    use crate::project::AssetKind;
    use crate::time::Ticks;

    #[test]
    fn terms_are_read_from_the_usual_names() {
        let terms = |licence: &str| {
            let licence = licence.to_owned();
            Credit {
                licence,
                ..Credit::default()
            }
            .terms()
        };
        for (licence, wanted) in [
            ("", Terms::Unknown),
            ("CC0", Terms::Free),
            ("Public domain", Terms::Free),
            ("CC BY 4.0", Terms::Attribution),
            ("cc-by-sa-3.0", Terms::Attribution),
            ("CC BY-NC 4.0", Terms::NonCommercial),
            (
                "Creative Commons Attribution-NonCommercial",
                Terms::NonCommercial,
            ),
            ("Non-commercial use only", Terms::NonCommercial),
            ("CC-BY-ND", Terms::NoChanges),
        ] {
            assert_eq!(terms(licence), wanted, "{licence}");
        }
    }

    #[test]
    fn the_list_names_what_the_video_uses_and_nothing_else() {
        let mut project = Project::untitled();
        for (n, name) in ["song", "photo", "unused", "muted", "inside"]
            .iter()
            .enumerate()
        {
            let id = Id(100 + n as u64);
            let mut asset = Asset::new(id, AssetKind::Audio, format!("media/{name}.wav"));
            asset.credit = Some(Credit {
                author: format!("{name} author"),
                licence: "CC BY 4.0".into(),
                ..Credit::default()
            });
            project.assets.push(asset);
        }
        let clip = |asset: u64| {
            Clip::media(
                Id(asset + 100),
                Id(asset),
                Ticks::ZERO,
                Ticks(1000),
                Ticks::ZERO,
            )
        };
        project.timeline.main.clips.push(clip(101));
        let mut nested = Timeline::new(Id(300));
        nested.main.clips.push(clip(104));
        let timeline = Box::new(nested);
        let mut compound = clip(101);
        compound.kind = ClipKind::Compound { timeline };
        let mut overlay = Track::new(Id(301));
        overlay.clips.push(compound);
        project.timeline.overlay.push(overlay);
        for (asset, muted) in [(100, false), (103, true)] {
            let mut track = Track::new(Id(400 + asset));
            track.muted = muted;
            track.clips.push(clip(asset));
            project.timeline.audio.push(track);
        }
        project.assets[1].credit = None;
        let names: Vec<String> = used(&project).into_iter().map(|used| used.name).collect();
        assert_eq!(names, ["inside.wav", "photo.wav", "song.wav"]);
        assert_eq!(used(&project)[1].terms, Terms::Unknown);
        assert_eq!(
            text(&project).unwrap(),
            "Untitled\n\nMade with:\n- inside.wav by inside author, CC BY 4.0\n- song.wav by song author, CC BY 4.0\n"
        );
    }
}
