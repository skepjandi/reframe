//! Per-clip audio properties.

use serde::{Deserialize, Serialize};

use crate::effects::valid_identifier;
use crate::project::Id;
use crate::time::Ticks;
use crate::visual::{FieldResult, check, in_range, is_default};

pub const MIN_GAIN_DB: f64 = -60.0;
pub const MAX_GAIN_DB: f64 = 24.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioProps {
    pub gain_db: f64,
    /// -1 (left) to 1 (right).
    pub pan: f64,
    pub mute: bool,
    pub fade_in: Ticks,
    pub fade_out: Ticks,
    pub noise_reduction: bool,
    pub enhance_voice: bool,
    pub hum_removal: bool,
    pub vocal_isolation: bool,
    pub loudness_normalize: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_effect: Option<String>,
    /// The video clip this audio was extracted from, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extracted_from: Option<Id>,
}

impl Default for AudioProps {
    fn default() -> Self {
        AudioProps {
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            fade_in: Ticks::ZERO,
            fade_out: Ticks::ZERO,
            noise_reduction: false,
            enhance_voice: false,
            hum_removal: false,
            vocal_isolation: false,
            loudness_normalize: false,
            voice_effect: None,
            extracted_from: None,
        }
    }
}

impl AudioProps {
    pub fn is_default(&self) -> bool {
        is_default(self)
    }

    pub fn validate(&self, clip_duration: Ticks) -> FieldResult {
        check(
            in_range(self.gain_db, MIN_GAIN_DB, MAX_GAIN_DB),
            "audio.gain_db",
        )?;
        check(in_range(self.pan, -1.0, 1.0), "audio.pan")?;
        check(
            self.fade_in >= Ticks::ZERO && self.fade_out >= Ticks::ZERO,
            "audio.fade",
        )?;
        let total = self.fade_in.0.checked_add(self.fade_out.0);
        check(total.is_some_and(|t| t <= clip_duration.0), "audio.fade")?;
        if let Some(effect) = &self.voice_effect {
            check(valid_identifier(effect), "audio.voice_effect")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_compact() {
        let a = AudioProps::default();
        assert!(a.is_default());
        assert_eq!(a.validate(Ticks(1)), Ok(()));
        assert_eq!(a.validate(Ticks::ZERO), Ok(()));
        let json = serde_json::to_string(&a).unwrap();
        assert!(!json.contains("voice_effect") && !json.contains("extracted_from"));
        assert_eq!(serde_json::from_str::<AudioProps>("{}").unwrap(), a);
    }

    #[test]
    fn bounds() {
        let with = |f: &dyn Fn(&mut AudioProps)| {
            let mut a = AudioProps::default();
            f(&mut a);
            a.validate(Ticks(100))
        };
        assert_eq!(with(&|a| a.gain_db = 24.0), Ok(()));
        assert_eq!(with(&|a| a.gain_db = 24.1), Err("audio.gain_db"));
        assert_eq!(with(&|a| a.gain_db = -61.0), Err("audio.gain_db"));
        assert_eq!(with(&|a| a.gain_db = f64::NAN), Err("audio.gain_db"));
        assert_eq!(with(&|a| a.pan = 1.5), Err("audio.pan"));
        assert_eq!(with(&|a| a.fade_in = Ticks(-1)), Err("audio.fade"));
        assert_eq!(
            with(&|a| {
                a.fade_in = Ticks(60);
                a.fade_out = Ticks(40)
            }),
            Ok(())
        );
        assert_eq!(
            with(&|a| {
                a.fade_in = Ticks(60);
                a.fade_out = Ticks(41)
            }),
            Err("audio.fade")
        );
        assert_eq!(
            with(&|a| {
                a.fade_in = Ticks(i64::MAX);
                a.fade_out = Ticks(1)
            }),
            Err("audio.fade")
        );
        assert_eq!(with(&|a| a.voice_effect = Some("robot".into())), Ok(()));
        assert_eq!(
            with(&|a| a.voice_effect = Some("no way".into())),
            Err("audio.voice_effect")
        );
        assert_eq!(with(&|a| a.extracted_from = Some(Id(3))), Ok(()));
    }
}
