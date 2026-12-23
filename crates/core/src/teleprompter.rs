//! The teleprompter: the presenter's script and settings that scroll it, saved with the project.
//! Only the default settings are omitted from the file.
//!
//! Scroll math lives here so no front end repeats it: the script advances at `speed` hundredths
//! of a line per second, after `countdown` ticks of lead-in. The position is display geometry
//! (lines, not a timeline time), so `f64` is allowed here the way it is in pixel math.

use serde::{Deserialize, Serialize};

use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check, in_range};

/// A script is at most this many characters (about 200 KB of text).
pub const MAX_SCRIPT_CHARS: usize = 200_000;
/// Scroll rates are at most 20 lines per second.
pub const MAX_SPEED: u32 = 2_000;
/// The largest presentation font, in pixels on the canvas scale.
pub const MAX_FONT_SIZE: f64 = 512.0;
/// The countdown is at most one minute.
pub const MAX_COUNTDOWN: Ticks = Ticks(60 * TICKS_PER_SECOND);
/// The default countdown: three seconds of lead-in.
pub const DEFAULT_COUNTDOWN: Ticks = Ticks(3 * TICKS_PER_SECOND);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Teleprompter {
    pub script: String,
    /// Scroll rate in hundredths of a line per second; 0 holds the script still.
    pub speed: u32,
    /// Presentation font size in pixels at the canvas scale.
    pub font_size: f64,
    /// Mirrored horizontally, for a beam-splitter rig reading the script through the lens.
    pub mirror: bool,
    /// Lead-in before the scroll starts.
    pub countdown: Ticks,
}

impl Default for Teleprompter {
    fn default() -> Self {
        Teleprompter {
            script: String::new(),
            speed: 100,
            font_size: 64.0,
            mirror: false,
            countdown: DEFAULT_COUNTDOWN,
        }
    }
}

impl Teleprompter {
    /// The default settings are omitted from the project file.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn validate(&self) -> FieldResult {
        check(
            self.script.chars().count() <= MAX_SCRIPT_CHARS && !self.script.contains('\0'),
            "teleprompter.script",
        )?;
        check(self.speed <= MAX_SPEED, "teleprompter.speed")?;
        check(
            in_range(self.font_size, 8.0, MAX_FONT_SIZE),
            "teleprompter.font_size",
        )?;
        check(
            self.countdown >= Ticks::ZERO && self.countdown <= MAX_COUNTDOWN,
            "teleprompter.countdown",
        )
    }

    /// Lines of script there are to scroll.
    pub fn line_count(&self) -> u32 {
        if self.script.is_empty() {
            0
        } else {
            u32::try_from(self.script.lines().count()).unwrap_or(u32::MAX)
        }
    }

    /// How far the script has scrolled at `time`: the lead-in counts down first, then the lines
    /// advance at `speed` hundredths per second.
    pub fn scroll_lines(&self, time: Ticks) -> f64 {
        let after = time.0.saturating_sub(self.countdown.0).max(0);
        after as f64 / TICKS_PER_SECOND as f64 * f64::from(self.speed) / 100.0
    }

    /// Lead-in still to go at `time`.
    pub fn countdown_left(&self, time: Ticks) -> Ticks {
        Ticks(self.countdown.0.saturating_sub(time.0).max(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompter(script: &str, speed: u32, countdown: Ticks) -> Teleprompter {
        Teleprompter {
            script: script.to_owned(),
            speed,
            countdown,
            ..Default::default()
        }
    }

    #[test]
    fn defaults_are_valid_and_empty() {
        let default = Teleprompter::default();
        assert!(default.validate().is_ok());
        assert!(default.is_default());
        assert_eq!(default.speed, 100);
        assert_eq!(default.countdown, Ticks(3 * TICKS_PER_SECOND));
    }

    #[test]
    fn scroll_waits_out_the_countdown_then_advances_at_the_speed() {
        let prompter = prompter("one\ntwo\nthree", 250, Ticks(2 * TICKS_PER_SECOND));
        // during the lead-in the script has not moved
        assert_eq!(prompter.scroll_lines(Ticks::ZERO), 0.0);
        assert_eq!(prompter.scroll_lines(Ticks(TICKS_PER_SECOND)), 0.0);
        assert_eq!(prompter.scroll_lines(Ticks(2 * TICKS_PER_SECOND)), 0.0);
        // after it, 2.5 lines per second
        assert_eq!(prompter.scroll_lines(Ticks(3 * TICKS_PER_SECOND)), 2.5);
        assert_eq!(prompter.scroll_lines(Ticks(4 * TICKS_PER_SECOND)), 5.0);
        // and the lead-in ticks away from the other end
        assert_eq!(
            prompter.countdown_left(Ticks::ZERO),
            Ticks(2 * TICKS_PER_SECOND)
        );
        assert_eq!(
            prompter.countdown_left(Ticks(TICKS_PER_SECOND)),
            Ticks(TICKS_PER_SECOND)
        );
        assert_eq!(
            prompter.countdown_left(Ticks(9 * TICKS_PER_SECOND)),
            Ticks::ZERO
        );
    }

    #[test]
    fn a_still_prompter_never_moves() {
        let still = prompter("frozen", 0, Ticks::ZERO);
        assert_eq!(still.scroll_lines(Ticks(9 * TICKS_PER_SECOND)), 0.0);
        assert_eq!(still.countdown_left(Ticks::ZERO), Ticks::ZERO);
    }

    #[test]
    fn fractional_ticks_do_not_move_a_whole_line_early() {
        let prompter = prompter("x", 100, Ticks::ZERO);
        let half = Ticks(TICKS_PER_SECOND / 2);
        assert!(prompter.scroll_lines(half) > 0.4 && prompter.scroll_lines(half) < 0.6);
        assert_eq!(prompter.scroll_lines(Ticks(TICKS_PER_SECOND)), 1.0);
    }

    #[test]
    fn line_count_matches_the_script() {
        assert_eq!(prompter("", 100, Ticks::ZERO).line_count(), 0);
        assert_eq!(prompter("one", 100, Ticks::ZERO).line_count(), 1);
        assert_eq!(
            prompter("one\ntwo\nthree", 100, Ticks::ZERO).line_count(),
            3
        );
        // a trailing newline is not an extra line
        assert_eq!(prompter("one\ntwo\n", 100, Ticks::ZERO).line_count(), 2);
    }

    #[test]
    fn validation_rejects_out_of_range_settings() {
        let long = "x".repeat(MAX_SCRIPT_CHARS + 1);
        assert!(prompter(&long, 100, Ticks::ZERO).validate().is_err());
        assert!(prompter("a\0b", 100, Ticks::ZERO).validate().is_err());
        assert!(
            prompter("ok", MAX_SPEED + 1, Ticks::ZERO)
                .validate()
                .is_err()
        );
        let mut tiny = prompter("ok", 100, Ticks::ZERO);
        tiny.font_size = 7.0;
        assert!(tiny.validate().is_err());
        tiny.font_size = MAX_FONT_SIZE;
        assert!(tiny.validate().is_ok());
        tiny.font_size = f64::NAN;
        assert!(tiny.validate().is_err());
        assert!(
            prompter("ok", 100, Ticks(60 * TICKS_PER_SECOND + 1))
                .validate()
                .is_err()
        );
        let negative = prompter("ok", 100, Ticks(-1));
        assert!(negative.validate().is_err());
    }

    #[test]
    fn negative_time_is_clamped_not_panicked() {
        let prompter = prompter("x", 100, Ticks(TICKS_PER_SECOND));
        assert_eq!(prompter.scroll_lines(Ticks(-TICKS_PER_SECOND)), 0.0);
        assert_eq!(
            prompter.countdown_left(Ticks(-1)),
            Ticks(TICKS_PER_SECOND + 1)
        );
    }

    #[test]
    fn serializes_with_skipped_defaults_and_reads_back() {
        let json = serde_json::to_string(&Teleprompter::default()).unwrap();
        assert_eq!(
            json,
            "{\"script\":\"\",\"speed\":100,\"font_size\":64.0,\"mirror\":false,\"countdown\":2116800000}"
        );
        let back: Teleprompter = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Teleprompter::default());
        // unknown fields are refused
        assert!(
            serde_json::from_str::<Teleprompter>(
                r#"{"script":"x","speed":1,"font_size":8.0,"mirror":false,"countdown":0,"bogus":1}"#
            )
            .is_err()
        );
        let mut project = crate::project::Project::untitled();
        project.teleprompter.speed = 0;
        let project_json = serde_json::to_value(&project).unwrap();
        assert_eq!(project_json["teleprompter"]["speed"], 0);
    }

    #[test]
    fn settings_operation_is_undoable_and_restores_empty_state() {
        use crate::apply::apply;
        use crate::op::Operation;
        use crate::project::Project;

        let mut project = Project::untitled();
        let before = project.clone();
        let applied = apply(
            &mut project,
            Operation::SetTeleprompter {
                teleprompter: prompter("Read this", 200, Ticks::ZERO),
            },
        )
        .unwrap();
        assert_eq!(project.teleprompter.script, "Read this");
        apply(&mut project, applied.inverse).unwrap();
        assert_eq!(project, before);
    }
}
