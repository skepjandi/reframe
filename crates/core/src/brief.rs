//! What the video is for. People and agents read it; nothing is rendered from it.
//!
//! An agent fills in what it understood, and the user can correct everything. What the user set
//! stays: [`Brief::change`] refuses an agent that wants to replace it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::canvas::AspectPreset;
use crate::project::Id;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check};

pub const MAX_TEXT_CHARS: usize = 500;
pub const MAX_LIST: usize = 20;
/// A day.
pub const MAX_LENGTH: Ticks = Ticks(24 * 60 * 60 * TICKS_PER_SECOND);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BriefField {
    Purpose,
    Audience,
    Platform,
    Tone,
    Length,
    Aspect,
    MustInclude,
    MustAvoid,
    Reference,
    Notes,
}

impl BriefField {
    /// As the project file names it.
    pub fn name(self) -> &'static str {
        match self {
            BriefField::Purpose => "purpose",
            BriefField::Audience => "audience",
            BriefField::Platform => "platform",
            BriefField::Tone => "tone",
            BriefField::Length => "length",
            BriefField::Aspect => "aspect",
            BriefField::MustInclude => "must_include",
            BriefField::MustAvoid => "must_avoid",
            BriefField::Reference => "reference",
            BriefField::Notes => "notes",
        }
    }
}

/// Every part may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Brief {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub purpose: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub audience: String,
    /// Where it will be shown.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub platform: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tone: String,
    /// How long it should be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<Ticks>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect: Option<AspectPreset>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub must_include: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub must_avoid: Vec<String>,
    /// A video of the project that the user likes: an example of its pace, not footage. Without the
    /// file it counts as none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<Id>,
    /// Style notes for this project. Only the user adds one, or accepts one an agent proposes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// What the user set. An agent leaves it alone.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub by_user: BTreeSet<BriefField>,
}

/// New values. An empty text, an empty list and a length of zero clear a part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BriefChange {
    pub purpose: Option<String>,
    pub audience: Option<String>,
    pub platform: Option<String>,
    pub tone: Option<String>,
    pub length: Option<Ticks>,
    /// `Some(None)` clears it.
    pub aspect: Option<Option<AspectPreset>>,
    pub must_include: Option<Vec<String>>,
    pub must_avoid: Option<Vec<String>>,
    /// `Some(None)` clears it.
    pub reference: Option<Option<Id>>,
    pub notes: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    User,
    Agent,
}

fn text_fits(text: &str) -> bool {
    text.chars().count() <= MAX_TEXT_CHARS && !text.contains('\0')
}

fn list_fits(list: &[String]) -> bool {
    list.len() <= MAX_LIST
        && list
            .iter()
            .all(|text| !text.trim().is_empty() && text_fits(text))
}

impl Brief {
    pub fn is_empty(&self) -> bool {
        self == &Brief::default()
    }

    pub fn validate(&self) -> FieldResult {
        check(text_fits(&self.purpose), "brief.purpose")?;
        check(text_fits(&self.audience), "brief.audience")?;
        check(text_fits(&self.platform), "brief.platform")?;
        check(text_fits(&self.tone), "brief.tone")?;
        let length = |length| length > Ticks::ZERO && length <= MAX_LENGTH;
        check(self.length.is_none_or(length), "brief.length")?;
        let sides = |side| (1..=10_000).contains(&side);
        let ratio = self.aspect.map(AspectPreset::ratio);
        check(
            ratio.is_none_or(|(w, h)| sides(w) && sides(h)),
            "brief.aspect",
        )?;
        check(list_fits(&self.must_include), "brief.must_include")?;
        check(list_fits(&self.must_avoid), "brief.must_avoid")?;
        check(list_fits(&self.notes), "brief.notes")
    }

    /// The brief with new values. A part that is given again as it is changes nothing.
    ///
    /// # Errors
    /// An agent wants to replace what the user set, or to write notes.
    pub fn change(&self, change: BriefChange, who: Who) -> Result<Brief, BriefField> {
        let mut new = self.clone();
        let mut change_of = Changes {
            by_user: &mut new.by_user,
            who,
        };
        let trimmed = |text: Option<String>| text.map(|text| text.trim().to_owned());
        let texts = [
            (BriefField::Purpose, &mut new.purpose, change.purpose),
            (BriefField::Audience, &mut new.audience, change.audience),
            (BriefField::Platform, &mut new.platform, change.platform),
            (BriefField::Tone, &mut new.tone, change.tone),
        ];
        for (field, old, text) in texts {
            change_of.set(field, old, trimmed(text), String::is_empty)?;
        }
        let length = change
            .length
            .map(|length| Some(length).filter(|l| *l != Ticks::ZERO));
        change_of.set(BriefField::Length, &mut new.length, length, Option::is_none)?;
        change_of.set(
            BriefField::Aspect,
            &mut new.aspect,
            change.aspect,
            Option::is_none,
        )?;
        change_of.set(
            BriefField::Reference,
            &mut new.reference,
            change.reference,
            Option::is_none,
        )?;
        let lists = [
            (
                BriefField::MustInclude,
                &mut new.must_include,
                change.must_include,
            ),
            (
                BriefField::MustAvoid,
                &mut new.must_avoid,
                change.must_avoid,
            ),
            (BriefField::Notes, &mut new.notes, change.notes),
        ];
        for (field, old, list) in lists {
            change_of.set(field, old, list, Vec::is_empty)?;
        }
        Ok(new)
    }
}

struct Changes<'a> {
    by_user: &'a mut BTreeSet<BriefField>,
    who: Who,
}

impl Changes<'_> {
    fn set<T: PartialEq>(
        &mut self,
        field: BriefField,
        old: &mut T,
        new: Option<T>,
        is_empty: fn(&T) -> bool,
    ) -> Result<(), BriefField> {
        let Some(new) = new else {
            return Ok(());
        };
        match self.who {
            Who::Agent if new == *old => return Ok(()),
            Who::Agent if field == BriefField::Notes || self.by_user.contains(&field) => {
                return Err(field);
            }
            Who::Agent => {}
            // What the user clears is free again.
            Who::User if is_empty(&new) => {
                self.by_user.remove(&field);
            }
            Who::User => {
                self.by_user.insert(field);
            }
        }
        *old = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn purpose(text: &str) -> BriefChange {
        BriefChange {
            purpose: Some(text.to_owned()),
            ..BriefChange::default()
        }
    }

    #[test]
    fn an_agent_never_replaces_what_the_user_set() {
        let guess = Brief::default()
            .change(purpose(" Sell shoes "), Who::Agent)
            .unwrap();
        assert_eq!(
            (guess.purpose.as_str(), guess.by_user.len()),
            ("Sell shoes", 0)
        );
        let guess = guess.change(purpose("Sell boots"), Who::Agent).unwrap();
        let set = guess
            .change(purpose("Show the workshop"), Who::User)
            .unwrap();
        assert_eq!(
            set.change(purpose("Sell"), Who::Agent),
            Err(BriefField::Purpose)
        );
        assert_eq!(
            set.change(purpose(""), Who::Agent),
            Err(BriefField::Purpose)
        );
        assert_eq!(
            set.change(purpose("Show the workshop"), Who::Agent),
            Ok(set.clone())
        );
        // Confirming a guess makes it the user's.
        let confirmed = guess.change(purpose("Sell boots"), Who::User).unwrap();
        assert!(confirmed.change(purpose("x"), Who::Agent).is_err());
        let cleared = set.change(purpose(""), Who::User).unwrap();
        assert!(cleared.is_empty());
        assert!(cleared.change(purpose("Again"), Who::Agent).is_ok());
    }

    #[test]
    fn notes_belong_to_the_user() {
        let note = |text: &str| BriefChange {
            notes: Some(vec![text.to_owned()]),
            ..BriefChange::default()
        };
        assert_eq!(
            Brief::default().change(note("x"), Who::Agent),
            Err(BriefField::Notes)
        );
        let noted = Brief::default()
            .change(note("Yellow captions"), Who::User)
            .unwrap();
        assert_eq!(noted.notes, ["Yellow captions"]);
        let none = BriefChange {
            notes: Some(Vec::new()),
            ..BriefChange::default()
        };
        assert_eq!(noted.change(none, Who::Agent), Err(BriefField::Notes));
    }

    #[test]
    fn everything_has_a_limit() {
        let good = Brief {
            length: Some(Ticks(1)),
            aspect: Some(AspectPreset::Square1x1),
            must_include: vec!["a".into(); MAX_LIST],
            tone: "é".repeat(MAX_TEXT_CHARS),
            ..Brief::default()
        };
        assert_eq!(good.validate(), Ok(()));
        let zero = AspectPreset::Custom {
            width: 0,
            height: 9,
        };
        for (bad, field) in [
            (
                Brief {
                    purpose: "x".repeat(501),
                    ..good.clone()
                },
                "brief.purpose",
            ),
            (
                Brief {
                    tone: "\0".into(),
                    ..good.clone()
                },
                "brief.tone",
            ),
            (
                Brief {
                    length: Some(Ticks(0)),
                    ..good.clone()
                },
                "brief.length",
            ),
            (
                Brief {
                    length: Some(Ticks(i64::MAX)),
                    ..good.clone()
                },
                "brief.length",
            ),
            (
                Brief {
                    aspect: Some(zero),
                    ..good.clone()
                },
                "brief.aspect",
            ),
            (
                Brief {
                    must_avoid: vec![" ".into()],
                    ..good.clone()
                },
                "brief.must_avoid",
            ),
            (
                Brief {
                    notes: vec!["a".into(); 21],
                    ..good.clone()
                },
                "brief.notes",
            ),
        ] {
            assert_eq!(bad.validate(), Err(field));
        }
    }
}
