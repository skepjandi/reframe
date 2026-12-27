//! A scene that is a page: HTML with CSS animations, kept as text in the clip.
//!
//! The text is the only truth. What can be changed by name is found in it and changed in it, so a
//! page is always plain HTML that can be read, copied and written by anyone.
//!
//! A page has a time of its own, like a compound clip: `trim_in` and the speed of the clip say which
//! moment of it is shown. After its last animation it stands still.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use reframe_html::{Problem, ValueKind, check as check_html, escaped};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::brand::Brand;
use crate::clip::{Clip, ClipKind};
use crate::color::Rgba;
use crate::graphic::control::{Control, ControlKind};
use crate::graphic::{Fit, Graphic, Source};
use crate::op::OpError;
use crate::project::{Id, Timeline};
use crate::speed::Speed;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check, is_default};

/// The most bytes of the text of a page.
pub const MAX_PAGE_BYTES: usize = reframe_html::MAX_BYTES;

/// What the checker found in a text.
pub type Checked = Result<reframe_html::Page, Vec<Problem>>;

/// The result of checking the text beside it. It says nothing of its own, so all are the same.
#[derive(Debug, Clone, Default)]
struct Known(OnceLock<Arc<Checked>>);

impl PartialEq for Known {
    fn eq(&self, _: &Known) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// The whole page, with its CSS. Pictures are `media:<id>` of the project's media.
    html: String,
    /// `canvas` lays it out again for the shape of the canvas, `own` keeps its shape, like a sticker.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fit: Fit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(skip)]
    known: Known,
}

/// Seconds of a page in ticks. The only place where they are changed into each other.
fn ticks(seconds: f64) -> Ticks {
    // A cast of a float stays within the numbers of the target.
    Ticks((seconds * TICKS_PER_SECOND as f64).round() as i64)
}

/// Changes the page of a clip.
pub(crate) fn change(
    clip: &mut Clip,
    how: impl FnOnce(&Page) -> Result<Page, OpError>,
) -> Result<(), OpError> {
    let ClipKind::Page(page) = &mut clip.kind else {
        return Err(OpError::NotAPage(clip.id));
    };
    let new = how(page)?;
    **page = new;
    Ok(())
}

/// Puts a graphic in its place. Its own time begins with the clip.
pub(crate) fn to_graphic(clip: &mut Clip, graphic: Box<Graphic>) -> Result<(), OpError> {
    if !matches!(clip.kind, ClipKind::Page(_)) {
        return Err(OpError::NotAPage(clip.id));
    }
    clip.kind = ClipKind::Graphic(graphic);
    clip.trim_in = Ticks::ZERO;
    clip.speed = Speed::default();
    Ok(())
}

fn told(problems: &[Problem]) -> String {
    let first = problems.iter().take(5);
    let lines: Vec<String> = first.map(Problem::to_string).collect();
    lines.join("; ")
}

impl Page {
    /// Takes any text; [`Page::checked`] says whether it can be shown.
    pub fn new(html: impl Into<String>) -> Page {
        Page {
            html: html.into(),
            fit: Fit::default(),
            source: None,
            known: Known::default(),
        }
    }

    pub fn html(&self) -> &str {
        &self.html
    }

    /// What is in the page, or why it is not shown.
    pub fn checked(&self) -> &Checked {
        self.known
            .0
            .get_or_init(|| Arc::new(check_html(&self.html)))
    }

    fn found(&self) -> Result<&reframe_html::Page, OpError> {
        let checked = self.checked().as_ref();
        checked.map_err(|problems| OpError::BadPage(told(problems)))
    }

    /// Why the page is not shown.
    pub fn problem(&self) -> Option<String> {
        self.checked().as_ref().err().map(|problems| told(problems))
    }

    /// The size it was written for.
    pub fn size(&self) -> Option<[u32; 2]> {
        let page = self.checked().as_ref().ok()?;
        Some([page.width, page.height])
    }

    /// When its last animation ends. A page that does not move has none.
    pub fn length(&self) -> Option<Ticks> {
        let page = self.checked().as_ref().ok()?;
        Some(ticks(page.seconds)).filter(|length| *length > Ticks::ZERO)
    }

    /// The first words in it that can be changed.
    pub fn first_words(&self) -> Option<&str> {
        let page = self.checked().as_ref().ok()?;
        let mut words = page.texts.iter().map(|text| text.words.trim());
        words.find(|words| !words.is_empty())
    }

    /// The media it shows, each once. Of a page that is not shown, all that its text mentions: it
    /// may be shown again, by a newer version or once it is put right.
    pub fn assets(&self) -> Vec<Id> {
        let mut assets: Vec<Id> = match self.checked() {
            Ok(page) => page.pictures.iter().map(|one| Id(one.media)).collect(),
            Err(_) => {
                let mentioned = self.html.split("media:").skip(1).filter_map(|rest| {
                    let end = rest.find(|c: char| !c.is_ascii_digit());
                    rest[..end.unwrap_or(rest.len())].parse().ok()
                });
                mentioned.map(Id).collect()
            }
        };
        assets.sort_unstable();
        assets.dedup();
        assets
    }

    /// Whether a page of `timeline`, or of a compound clip in it, needs this file.
    pub(crate) fn needed(timeline: &Timeline, asset: Id) -> bool {
        let mut clips = timeline.tracks().flat_map(|(track, _)| &track.clips);
        clips.any(|clip| match &clip.kind {
            ClipKind::Page(page) => page.assets().contains(&asset),
            ClipKind::Compound { timeline } => Page::needed(timeline, asset),
            _ => false,
        })
    }

    fn replaced(&self, places: Vec<(Range<usize>, String)>) -> Result<Page, OpError> {
        self.rewritten(self.edited(places)?)
    }

    /// The text with something else in some places, which do not overlap.
    fn edited(&self, mut places: Vec<(Range<usize>, String)>) -> Result<String, OpError> {
        places.sort_by_key(|(at, _)| at.start);
        let mut html = String::with_capacity(self.html.len());
        let mut done = 0;
        for (at, new) in places {
            let before = self.html.get(done..at.start);
            html.push_str(before.ok_or(OpError::Invalid("page"))?);
            html.push_str(&new);
            done = at.end;
        }
        html.push_str(self.html.get(done..).ok_or(OpError::Invalid("page"))?);
        Ok(html)
    }

    fn rewritten(&self, html: String) -> Result<Page, OpError> {
        let page = Page {
            html,
            fit: self.fit,
            source: self.source.clone(),
            known: Known::default(),
        };
        page.accept()?;
        Ok(page)
    }

    /// The page with another text.
    pub fn with_html(&self, html: &str) -> Result<Page, OpError> {
        self.rewritten(html.to_owned())
    }

    /// The page with another element in the place of the one with this id. An empty text takes it
    /// away.
    pub fn with_element(&self, id: &str, html: &str) -> Result<Page, OpError> {
        let page = self.found()?;
        let element = page.elements.iter().find(|element| element.id == id);
        let element = element.ok_or_else(|| OpError::MissingElement(id.to_owned()))?;
        self.replaced(vec![(element.at.clone(), html.to_owned())])
    }

    /// The page with another picture wherever it shows `old`.
    pub fn with_picture(&self, old: Id, new: Id) -> Result<Page, OpError> {
        if !self.found()?.pictures.iter().any(|one| one.media == old.0) {
            return Err(OpError::MissingAsset(old));
        }
        self.rewritten(self.with_addresses(&mut |media| {
            let media = if media == old { new } else { media };
            format!("media:{media}")
        })?)
    }

    /// The text with other addresses for its pictures, for example to go on elsewhere.
    pub fn with_addresses(&self, address: &mut dyn FnMut(Id) -> String) -> Result<String, OpError> {
        let pictures = self.found()?.pictures.iter();
        let places = pictures.map(|picture| (picture.at.clone(), address(Id(picture.media))));
        self.edited(places.collect())
    }

    /// What can be changed by name, with what it stands at: the texts with `data-control`, the CSS
    /// variables of the page, and its pictures.
    pub fn controls(&self) -> Vec<(Control, Value)> {
        let Ok(page) = self.checked() else {
            return Vec::new();
        };
        let mut controls: Vec<(Control, Value)> = Vec::new();
        let mut listed = HashSet::new();
        for (name, place) in places(page) {
            if !listed.insert(name.clone()) {
                continue;
            }
            let text = ControlKind::Text {};
            let (kind, now) = match place {
                Place::Words(words) => (text, words.words.as_str().into()),
                Place::Picture(picture) => (ControlKind::Image {}, picture.media.into()),
                Place::Variable(variable) => {
                    let now = variable.value.trim();
                    match (variable.kind, now.parse::<f64>()) {
                        (ValueKind::Color, _) if now.parse::<Rgba>().is_ok() => {
                            (ControlKind::Color {}, now.into())
                        }
                        (ValueKind::Number, Ok(number)) => (ANY_NUMBER, number.into()),
                        _ => (text, now.into()),
                    }
                }
            };
            let control = Control {
                name,
                kind,
                targets: Vec::new(),
                fact: false,
            };
            controls.push((control, now));
        }
        controls
    }

    /// The page with another value for what has this name. A new value never brings in anything but
    /// itself: the page has the same parts as before.
    pub fn with_control(&self, name: &str, value: &Value) -> Result<Page, OpError> {
        let page = self.found()?;
        let refuse = || OpError::BadControl {
            name: name.to_owned(),
            why: format!("it does not take {value}"),
        };
        let mut changes = Vec::new();
        for (known, place) in places(page) {
            let raw = matches!(place, Place::Variable(variable) if variable.name == name);
            if known != name && !raw {
                continue;
            }
            changes.push(match (place, value) {
                (Place::Words(text), Value::String(words)) => (text.at.clone(), escaped(words)),
                (Place::Picture(picture), Value::Number(asset)) if asset.is_u64() => {
                    (picture.at.clone(), format!("media:{asset}"))
                }
                (Place::Variable(variable), Value::String(text)) => {
                    let color = text.parse::<Rgba>().ok();
                    let color = color.filter(|_| variable.kind == ValueKind::Color);
                    let plain = color.map(|color| Rgba {
                        role: None,
                        ..color
                    });
                    let new = plain.map_or_else(|| text.clone(), |color| color.to_string());
                    (variable.at.clone(), new)
                }
                (Place::Variable(variable), Value::Number(number))
                    if variable.kind == ValueKind::Number =>
                {
                    (variable.at.clone(), number.to_string())
                }
                _ => return Err(refuse()),
            });
        }
        if changes.is_empty() {
            return Err(OpError::MissingControl(name.to_owned()));
        }
        let changed = self.replaced(changes)?;
        let new = changed.found()?;
        let same = new.texts.len() == page.texts.len()
            && new.elements.len() == page.elements.len()
            && new.pictures.len() == page.pictures.len()
            && new.values.len() == page.values.len()
            && new
                .values
                .iter()
                .zip(&page.values)
                .all(|(new, old)| new.name == old.name && new.kind == old.kind);
        same.then_some(changed).ok_or_else(refuse)
    }

    /// What the brand kit says for the variables of the page with a name of [`Brand::variables`], or
    /// nothing when it says so already.
    pub(crate) fn branded(&self, brand: &Brand) -> Option<Page> {
        let page = self.checked().as_ref().ok()?;
        let known = brand.variables();
        let changes = page.values.iter().filter_map(|value| {
            let (_, new) = known.iter().find(|(name, _)| *name == value.name)?;
            (value.value.trim() != new).then(|| (value.at.clone(), new.clone()))
        });
        let changes: Vec<_> = changes.collect();
        (!changes.is_empty()).then(|| self.replaced(changes).ok())?
    }

    /// Whether an operation may bring it in: whole, and with nothing that is refused.
    pub(crate) fn accept(&self) -> Result<(), OpError> {
        self.validate().map_err(OpError::Invalid)?;
        self.found().map(drop)
    }

    /// What must hold for a project to open. A page that the checker refuses does not keep the
    /// project shut: it is not shown, and the clip says why.
    pub(crate) fn validate(&self) -> FieldResult {
        check(self.html.len() <= MAX_PAGE_BYTES, "page.html")?;
        check(!self.html.contains('\0'), "page.html")?;
        self.source.as_ref().map_or(Ok(()), Source::validate)
    }
}

/// Something in a page that can be changed by name.
enum Place<'a> {
    Words(&'a reframe_html::Text),
    Variable(&'a reframe_html::Value),
    Picture(&'a reframe_html::Picture),
}

/// All of them, in the order in which they are listed. Texts may share a name and change together;
/// everything else has one of its own.
fn places(page: &reframe_html::Page) -> Vec<(String, Place<'_>)> {
    let texts = page.texts.iter();
    let mut all: Vec<_> = texts
        .map(|text| (text.name.clone(), Place::Words(text)))
        .collect();
    let variables = page.values.iter();
    let variables = variables.map(|value| (label(&value.name), Place::Variable(value)));
    let pictures = page.pictures.iter().map(|picture| {
        let around = |element: &&reframe_html::Element| {
            element.at.start <= picture.at.start && picture.at.end <= element.at.end
        };
        let elements = page.elements.iter().filter(around);
        let nearest = elements.min_by_key(|element| element.at.len());
        let name = nearest.map_or_else(|| "Picture".to_owned(), |element| label(&element.id));
        (name, Place::Picture(picture))
    });
    let mut used: HashSet<String> = all.iter().map(|(name, _)| name.clone()).collect();
    for (base, place) in variables.chain(pictures) {
        let mut name = base.clone();
        let mut next = 2;
        while !used.insert(name.clone()) {
            name = format!("{base} {next}");
            next += 1;
        }
        all.push((name, place));
    }
    all
}

/// `--title-color` as it is read: "Title color".
fn label(name: &str) -> String {
    let words = name.trim_start_matches('-').replace(['-', '_'], " ");
    let mut letters = words.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

/// The checker takes no larger ones.
const ANY_NUMBER: ControlKind = ControlKind::Number {
    min: -20_000.0,
    max: 20_000.0,
};
