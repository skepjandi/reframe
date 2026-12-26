//! Times as an agent writes them. They become ticks with whole-number arithmetic and always fall on
//! a frame of the project, so no rounded float ever reaches it.

use reframe_core::{FrameRate, TICKS_PER_SECOND, Ticks};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::error::{Result, ToolError};

/// Past this no project goes, and all sums below stay far from overflow.
const MAX_SECONDS: i64 = 1_000_000;
const TPS: i64 = TICKS_PER_SECOND;

/// `12.5` (seconds), `1:02.5` (minutes and seconds), `375f` (frames), `00:01:02:15` (timecode).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct Time(pub String);

/// Models write 12.5 as often as "12.5".
#[derive(Deserialize)]
#[serde(
    untagged,
    expecting = "expected a time: seconds (12.5), \"1:02.5\", frames (\"375f\") or timecode (\"00:01:02:15\")"
)]
enum Written {
    Text(String),
    Number(serde_json::Number),
}

impl From<Written> for Time {
    fn from(written: Written) -> Time {
        Time(match written {
            Written::Text(text) => text,
            Written::Number(number) => number.to_string(),
        })
    }
}

impl JsonSchema for Time {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Time".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string" })
    }
}

impl Time {
    /// The moment on the frame it is closest to.
    pub fn ticks(&self, rate: FrameRate) -> Result<Ticks> {
        let signed = self.signed(rate)?;
        if signed < Ticks::ZERO {
            return Err(self.wrong());
        }
        Ok(signed)
    }

    /// The same for a distance, which may be negative.
    pub fn signed(&self, rate: FrameRate) -> Result<Ticks> {
        let text = self.0.trim();
        let (text, negative) = match text.strip_prefix('-') {
            Some(rest) => (rest, true),
            None => (text, false),
        };
        let ticks = parse(text, rate).ok_or_else(|| self.wrong())?;
        Ok(Ticks(if negative { -ticks } else { ticks }))
    }

    fn wrong(&self) -> ToolError {
        let given: String = self.0.chars().take(40).collect();
        ToolError::invalid(format!(
            "{given:?} is not a time; write seconds (\"12.5\"), \"1:02.5\", frames (\"375f\") or timecode (\"00:01:02:15\")"
        ))
    }
}

fn parse(text: &str, rate: FrameRate) -> Option<i64> {
    let frame = rate.ticks_per_frame().0;
    if let Some(frames) = text.strip_suffix('f') {
        let ticks = whole(frames)?.checked_mul(frame)?;
        return (ticks <= MAX_SECONDS * TPS).then_some(ticks);
    }
    let text = text.strip_suffix('s').unwrap_or(text);
    let parts: Vec<&str> = text.split(':').collect();
    let (clock, frames) = match parts.as_slice() {
        [clock @ .., frames] if clock.len() == 3 => (clock, whole(frames)?),
        clock if clock.len() <= 3 => (clock, 0),
        _ => return None,
    };
    let (seconds, before) = clock.split_last()?;
    let mut minutes = 0;
    for part in before {
        minutes = whole(part)?.checked_add(minutes * 60)?;
    }
    let ticks = decimal(seconds)?.checked_add(minutes.checked_mul(60 * TPS)?)?;
    let on_frame = (ticks + frame / 2) / frame + frames;
    let ticks = on_frame.checked_mul(frame)?;
    (ticks <= MAX_SECONDS * TPS).then_some(ticks)
}

fn whole(text: &str) -> Option<i64> {
    let digits = !text.is_empty() && text.len() <= 9 && text.bytes().all(|b| b.is_ascii_digit());
    if digits { text.parse().ok() } else { None }
}

/// Seconds with up to nine places, in ticks. More places say nothing a frame could show.
fn decimal(text: &str) -> Option<i64> {
    let (seconds, places) = text.split_once('.').unwrap_or((text, "0"));
    if !places.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let places = &places[..places.len().min(9)];
    let scale = 10_i64.pow(u32::try_from(places.len()).ok()?);
    let part = i128::from(whole(places)?) * i128::from(TPS) / i128::from(scale);
    whole(seconds)?
        .checked_mul(TPS)?
        .checked_add(i64::try_from(part).ok()?)
}

/// A time as every tool writes it: seconds with three places, enough to name one frame.
pub fn show(ticks: Ticks) -> String {
    let milliseconds = (ticks.0.abs() + TPS / 2000) / (TPS / 1000);
    let sign = if ticks.0 < 0 && milliseconds > 0 {
        "-"
    } else {
        ""
    };
    let text = format!("{sign}{}.{:03}", milliseconds / 1000, milliseconds % 1000);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn at(text: &str, rate: FrameRate) -> Option<i64> {
        Time(text.to_owned()).ticks(rate).ok().map(|ticks| ticks.0)
    }

    #[test]
    fn every_form_names_the_same_frame() {
        let rate = FrameRate::FPS_30;
        let expected = Some(62 * TPS + TPS / 2);
        for text in [
            "62.5",
            "62.5s",
            "1:02.5",
            "0:01:02.5",
            "1875f",
            "00:01:02:15",
            " 62.500 ",
        ] {
            assert_eq!(at(text, rate), expected, "{text}");
        }
        assert_eq!(at("0", rate), Some(0));
        // Not on a frame: the closest one.
        assert_eq!(at("0.35", rate), Some(TPS * 11 / 30));
    }

    #[test]
    fn what_is_not_a_time_is_refused() {
        for text in [
            "",
            "-1",
            "abc",
            "1e9",
            "NaN",
            "inf",
            "1:2:3:4:5",
            ":",
            "1:",
            "1..2",
            "٣",
            "+1",
            "99999999999999999999",
            "1.5f",
            "999999999:0",
            "0x10",
            "f",
            "s",
            "--1",
        ] {
            assert_eq!(at(text, FrameRate::FPS_30), None, "{text:?}");
        }
        let back = Time("-1.5".to_owned()).signed(FrameRate::FPS_30);
        assert_eq!(back.unwrap(), Ticks(-TPS * 3 / 2));
    }

    #[test]
    fn a_number_is_read_like_its_text() {
        let time: Time = serde_json::from_str("12.5").unwrap();
        assert_eq!(time, Time("12.5".to_owned()));
    }

    proptest! {
        #[test]
        fn a_time_that_was_shown_names_the_same_frame(frame in 0_i64..5_000_000, rate in 0..4_usize) {
            let rate = [FrameRate::FPS_24, FrameRate::FPS_30, FrameRate::FPS_60, FrameRate::new(30000, 1001).unwrap()][rate];
            let ticks = Ticks(frame * rate.ticks_per_frame().0);
            prop_assert_eq!(at(&show(ticks), rate), Some(ticks.0));
        }

        #[test]
        fn no_text_breaks_it(text in ".{0,40}") {
            let _ = at(&text, FrameRate::FPS_30);
        }
    }
}
