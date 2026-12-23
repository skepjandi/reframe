//! Per-clip audio properties.

use serde::{Deserialize, Serialize};

use crate::effects::valid_identifier;
use crate::project::Id;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check, in_range, is_default};

pub const MIN_GAIN_DB: f64 = -60.0;
pub const MAX_GAIN_DB: f64 = 24.0;
/// Attenuation depth of [`AudioProps::duck`], in dB.
pub const MIN_DUCK_DB: f64 = 1.0;
/// Attenuation depth of [`AudioProps::duck`], in dB.
pub const MAX_DUCK_DB: f64 = 60.0;
/// Longest fade of a [`Duck`] (its attack or release).
pub const MAX_DUCK_FADE: Ticks = Ticks(60 * TICKS_PER_SECOND);

/// Classical center-channel vocal processing: mid/side extraction, **not** a learned
/// source separator. It assumes the vocals sit in the middle of a stereo mix; anything
/// panned off-center is treated as an instrument and survives both modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum VocalIsolation {
    #[default]
    Off,
    /// Keep the center (the vocals, on a typical mix) and drop the sides.
    Isolate,
    /// Drop the center and keep the sides.
    Remove,
}

impl VocalIsolation {
    pub fn from_name(name: &str) -> Option<VocalIsolation> {
        match name {
            "off" => Some(VocalIsolation::Off),
            "isolate" => Some(VocalIsolation::Isolate),
            "remove" => Some(VocalIsolation::Remove),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            VocalIsolation::Off => "off",
            VocalIsolation::Isolate => "isolate",
            VocalIsolation::Remove => "remove",
        }
    }
}
/// Auto-ducking: while other clips of the same timeline carry speech (the energy-based
/// voice-activity detector of `reframe-ai`), this clip is attenuated by `amount_db`,
/// fading down over `attack` and back up over `release`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Duck {
    /// Attenuation while speech is present, in dB (positive depth).
    pub amount_db: f64,
    /// Time to fade from full level down to the ducked level after speech starts.
    pub attack: Ticks,
    /// Time to fade back to full level after speech ends.
    pub release: Ticks,
}

impl Default for Duck {
    fn default() -> Self {
        Duck {
            amount_db: 12.0,
            attack: Ticks(TICKS_PER_SECOND / 50),
            release: Ticks(TICKS_PER_SECOND * 2 / 5),
        }
    }
}

impl Duck {
    pub fn validate(&self) -> FieldResult {
        check(
            in_range(self.amount_db, MIN_DUCK_DB, MAX_DUCK_DB),
            "audio.duck.amount_db",
        )?;
        check(
            self.attack >= Ticks::ZERO && self.attack <= MAX_DUCK_FADE,
            "audio.duck.attack",
        )?;
        check(
            self.release >= Ticks::ZERO && self.release <= MAX_DUCK_FADE,
            "audio.duck.release",
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    pub vocal_isolation: VocalIsolation,
    pub loudness_normalize: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_effect: Option<String>,
    /// Auto-ducking under speech on other clips; absent means no ducking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duck: Option<Duck>,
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
            vocal_isolation: VocalIsolation::Off,
            loudness_normalize: false,
            voice_effect: None,
            duck: None,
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
        if let Some(duck) = &self.duck {
            duck.validate()?;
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
        assert!(!json.contains("duck"), "{json}");
        assert!(json.contains(r#""vocal_isolation":"off""#));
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

    #[test]
    fn duck_bounds_and_json() {
        let with = |duck: Duck| {
            AudioProps {
                duck: Some(duck),
                ..AudioProps::default()
            }
            .validate(Ticks(100))
        };
        assert_eq!(with(Duck::default()), Ok(()));
        assert_eq!(
            with(Duck {
                amount_db: 0.0,
                ..Duck::default()
            }),
            Err("audio.duck.amount_db")
        );
        assert_eq!(
            with(Duck {
                amount_db: 60.5,
                ..Duck::default()
            }),
            Err("audio.duck.amount_db")
        );
        assert_eq!(
            with(Duck {
                attack: Ticks(-1),
                ..Duck::default()
            }),
            Err("audio.duck.attack")
        );
        assert_eq!(
            with(Duck {
                release: Ticks(MAX_DUCK_FADE.0 + 1),
                ..Duck::default()
            }),
            Err("audio.duck.release")
        );
        let a = AudioProps {
            duck: Some(Duck::default()),
            ..AudioProps::default()
        };
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(
            json,
            r#"{"gain_db":0.0,"pan":0.0,"mute":false,"fade_in":0,"fade_out":0,"noise_reduction":false,"enhance_voice":false,"hum_removal":false,"vocal_isolation":"off","loudness_normalize":false,"duck":{"amount_db":12.0,"attack":14112000,"release":282240000}}"#
        );
        assert_eq!(serde_json::from_str::<AudioProps>(&json).unwrap(), a);
    }

    #[test]
    fn vocal_isolation_names() {
        assert_eq!(
            VocalIsolation::from_name("isolate"),
            Some(VocalIsolation::Isolate)
        );
        assert_eq!(
            VocalIsolation::from_name("remove").map(VocalIsolation::name),
            Some("remove")
        );
        assert_eq!(VocalIsolation::from_name("karaoke"), None);
        assert_eq!(
            serde_json::to_string(&VocalIsolation::Remove).unwrap(),
            r#""remove""#
        );
        assert_eq!(
            serde_json::from_str::<VocalIsolation>(r#""isolate""#).unwrap(),
            VocalIsolation::Isolate
        );
    }
}
