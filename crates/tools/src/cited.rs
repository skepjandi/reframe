//! What a helper says about the footage, held against the footage: a time that does not exist must
//! not reach the edit.

use std::collections::BTreeMap;

use reframe_core::{AssetKind, FrameRate, Ticks};
use reframe_session::state::EditorState;
use serde_json::Value;

use crate::time::{Time, show};

/// How long the media files of a project are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Footage {
    rate: FrameRate,
    /// How long the edit is.
    timeline: Ticks,
    /// Without a length: a still image, or a file that cannot be read.
    files: BTreeMap<u64, Option<Ticks>>,
}

impl Footage {
    pub(crate) fn of(state: &EditorState) -> Footage {
        let project = state.project();
        let assets = project.assets.iter();
        let files = assets
            .filter(|asset| asset.kind != AssetKind::Lut)
            .map(|asset| {
                let length = state.asset_info(asset.id).map(|info| info.duration);
                (asset.id.0, length.filter(|length| *length > Ticks::ZERO))
            });
        Footage {
            rate: project.canvas.frame_rate,
            timeline: project.duration(),
            files: files.collect(),
        }
    }

    /// All of it together, in seconds.
    pub fn seconds(&self) -> f64 {
        self.files
            .values()
            .flatten()
            .map(|length| length.as_secs_f64())
            .sum()
    }

    /// Checks every `media` in `value`, and the `from` and `to` beside it, and those in every
    /// `timeline`.
    ///
    /// # Errors
    /// Names the first one that does not exist, in words for a model.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        match value {
            Value::Array(items) => items.iter().try_for_each(|item| self.check(item)),
            Value::Object(fields) => {
                if let Some(media) = fields.get("media") {
                    let number = media.as_u64().or_else(|| media.as_str()?.parse().ok());
                    let length = number.and_then(|number| self.files.get(&number));
                    let length = length.ok_or_else(|| {
                        let known = self.files.keys().take(50).map(u64::to_string);
                        let known: Vec<String> = known.collect();
                        format!("there is no media {media}; there are: {}", known.join(", "))
                    })?;
                    self.range(&format!("media {media}"), *length, fields)?;
                }
                if let Some(Value::Object(place)) = fields.get("timeline") {
                    self.range("the timeline", Some(self.timeline), place)?;
                }
                fields.values().try_for_each(|field| self.check(field))
            }
            _ => Ok(()),
        }
    }

    /// Checks `from` and `to` in `fields` against the length of `what`.
    fn range(
        &self,
        what: &str,
        length: Option<Ticks>,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let time = |value: Option<&Value>| match value {
            None => Ok(None),
            Some(value) => {
                let time: Time = serde_json::from_value(value.clone())
                    .map_err(|_| format!("{value} is not a time"))?;
                time.ticks(self.rate)
                    .map(Some)
                    .map_err(|error| error.message)
            }
        };
        let (from, to) = (time(fields.get("from"))?, time(fields.get("to"))?);
        if let (Some(from), Some(to)) = (from, to)
            && from >= to
        {
            let (from, to) = (show(from), show(to));
            return Err(format!("in {what}, {from} is not before {to}"));
        }
        // The end of a file rarely falls on a frame of the project.
        let frame = self.rate.ticks_per_frame();
        let last = from
            .max(to)
            .filter(|last| length.is_some_and(|length| last.0 > length.0 + frame.0));
        match (last, length) {
            (Some(last), Some(length)) => {
                let (last, length) = (show(last), show(length));
                Err(format!(
                    "{what} is only {length} long, so {last} is not in it"
                ))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use reframe_core::TICKS_PER_SECOND;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_range_has_to_be_in_its_file() {
        let footage = Footage {
            rate: FrameRate::FPS_30,
            timeline: Ticks(4 * TICKS_PER_SECOND),
            files: [(1, Some(Ticks(10 * TICKS_PER_SECOND))), (2, None)].into(),
        };
        assert_eq!(footage.seconds(), 10.0);
        let found = |media: Value, from: &str, to: &str| {
            footage.check(
                &json!({ "a": [{ "moments": [{ "media": media, "from": from, "to": to }] }] }),
            )
        };
        for (media, from, to) in [
            (json!(1), "0", "10"),
            (json!("1"), "0:01", "10.02"),
            (json!(1), "30f", "9.5"),
            (json!(2), "0", "500"),
        ] {
            assert_eq!(found(media, from, to), Ok(()), "{from} {to}");
        }
        for (media, from, to, reason) in [
            (json!(3), "0", "1", "there is no media 3; there are: 1, 2"),
            (json!(null), "0", "1", "there is no media null"),
            (json!(1), "4", "4", "4 is not before 4"),
            (json!(1), "8", "10.5", "only 10 long, so 10.5"),
            (json!(1), "soon", "9", "\"soon\" is not a time"),
            (json!(1), "-1", "9", "not a time"),
        ] {
            let error = found(media, from, to).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
        let one = |value: Value| footage.check(&value);
        assert!(one(json!({ "media": 1, "from": "11" })).is_err());
        assert_eq!(one(json!({ "media": 1, "note": "from 0 to 99" })), Ok(()));
        assert_eq!(one(json!({ "from": "99", "to": "1" })), Ok(()));
        let note = |from: &str, to: &str| {
            one(json!({ "notes": [{ "timeline": { "from": from, "to": to } }] }))
        };
        assert_eq!(note("1", "4"), Ok(()));
        let error = note("3", "5").unwrap_err();
        assert!(
            error.contains("the timeline is only 4 long, so 5"),
            "{error}"
        );
        assert!(note("3", "2").is_err());
    }
}
