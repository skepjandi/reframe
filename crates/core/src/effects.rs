//! Effect instances on clips and the registry trait through which the engine and fx crates tell
//! core which effect ids exist and which parameter values they accept. Core itself only knows
//! id syntax; without a registry every syntactically valid id and finite parameter is accepted.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::project::Id;
use crate::visual::{FieldResult, check, in_range};

pub const MAX_EFFECTS_PER_CLIP: usize = 32;
pub const MAX_PARAMS: usize = 64;
const MAX_ID_LEN: usize = 96;
const MAX_TEXT_PARAM: usize = 1024;

/// An id for an effect, filter, transition, animation, voice effect or text preset: ASCII
/// alphanumerics plus `.`, `_`, `-`, `:` and `/`, starting with an alphanumeric, 1 to 96 bytes.
pub fn valid_identifier(id: &str) -> bool {
    let mut bytes = id.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    id.len() <= MAX_ID_LEN
        && first.is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'/'))
}

/// A parameter name: lowercase letter then lowercase letters, digits and `_`, up to 48 bytes.
pub fn valid_param_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    name.len() <= 48
        && first.is_ascii_lowercase()
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ParamValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    /// Straight RGBA components in 0..1.
    Color([f64; 4]),
    Text(String),
}

impl ParamValue {
    pub fn validate(&self) -> FieldResult {
        match self {
            ParamValue::Float(v) => check(v.is_finite(), "param"),
            ParamValue::Int(_) | ParamValue::Bool(_) => Ok(()),
            ParamValue::Color(c) => check(c.iter().all(|v| in_range(*v, 0.0, 1.0)), "param"),
            ParamValue::Text(t) => check(t.chars().count() <= MAX_TEXT_PARAM, "param"),
        }
    }

    /// The numeric value, if this parameter can be keyframed.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ParamValue::Float(v) => Some(*v),
            ParamValue::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct EffectInstance {
    /// Stable identity of this instance on the clip; keyframe paths refer to it.
    pub uid: Id,
    pub id: String,
    /// Which meaning of the settings `params` follow; raised when an effect changes them.
    #[serde(default = "first_version", skip_serializing_if = "is_first_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, ParamValue>,
    #[serde(default = "enabled", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

fn first_version() -> u32 {
    1
}

fn is_first_version(version: &u32) -> bool {
    *version == 1
}

fn enabled() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

impl EffectInstance {
    /// Syntax and finiteness checks; a registry adds range checks via [`check_against`].
    pub fn validate(&self) -> FieldResult {
        check(valid_identifier(&self.id), "effect.id")?;
        check(self.version >= 1, "effect.version")?;
        check(self.params.len() <= MAX_PARAMS, "effect.params")?;
        for (name, value) in &self.params {
            check(valid_param_name(name), "effect.param_name")?;
            value.validate()?;
        }
        Ok(())
    }

    pub fn check_against(&self, registry: &dyn EffectRegistry) -> FieldResult {
        match registry.lookup(&self.id) {
            Lookup::Unchecked => Ok(()),
            Lookup::Unknown => Err("effect.unknown"),
            Lookup::Known(spec) => {
                for (name, value) in &self.params {
                    let param = spec.params.get(name).ok_or("effect.param_unknown")?;
                    param.accepts(value)?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ParamSpec {
    Float { min: f64, max: f64, default: f64 },
    Int { min: i64, max: i64, default: i64 },
    Bool { default: bool },
    Color,
    Text,
    Choice { options: Vec<String> },
}

impl ParamSpec {
    pub fn accepts(&self, value: &ParamValue) -> FieldResult {
        value.validate()?;
        let ok = match (self, value) {
            (ParamSpec::Float { min, max, .. }, ParamValue::Float(v)) => v >= min && v <= max,
            (ParamSpec::Int { min, max, .. }, ParamValue::Int(v)) => v >= min && v <= max,
            (ParamSpec::Bool { .. }, ParamValue::Bool(_)) => true,
            (ParamSpec::Color, ParamValue::Color(_)) => true,
            (ParamSpec::Text, ParamValue::Text(_)) => true,
            (ParamSpec::Choice { options }, ParamValue::Text(t)) => options.contains(t),
            _ => return Err("param.type"),
        };
        check(ok, "param.range")
    }

    /// The `[min, max]` of a keyframeable parameter.
    pub fn numeric_range(&self) -> Option<(f64, f64)> {
        match self {
            ParamSpec::Float { min, max, .. } => Some((*min, *max)),
            ParamSpec::Int { min, max, .. } => Some((*min as f64, *max as f64)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EffectSpec {
    pub id: String,
    pub params: BTreeMap<String, ParamSpec>,
}

pub enum Lookup<'a> {
    /// The registry has no opinion on this id (syntax-only validation).
    Unchecked,
    Unknown,
    Known(&'a EffectSpec),
}

/// Implemented by the engine and effect crates; core defines no effects of its own.
pub trait EffectRegistry {
    fn lookup(&self, id: &str) -> Lookup<'_>;
}

/// Accepts every syntactically valid effect.
#[derive(Debug, Clone, Copy, Default)]
pub struct SyntaxOnly;

impl EffectRegistry for SyntaxOnly {
    fn lookup(&self, _id: &str) -> Lookup<'_> {
        Lookup::Unchecked
    }
}

/// A registry backed by a map; what tests and simple hosts use.
#[derive(Debug, Clone, Default)]
pub struct StaticRegistry {
    effects: BTreeMap<String, EffectSpec>,
}

impl StaticRegistry {
    pub fn new() -> StaticRegistry {
        StaticRegistry::default()
    }

    pub fn with(mut self, spec: EffectSpec) -> StaticRegistry {
        self.effects.insert(spec.id.clone(), spec);
        self
    }
}

impl EffectRegistry for StaticRegistry {
    fn lookup(&self, id: &str) -> Lookup<'_> {
        match self.effects.get(id) {
            Some(spec) => Lookup::Known(spec),
            None => Lookup::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(id: &str, params: &[(&str, ParamValue)]) -> EffectInstance {
        EffectInstance {
            uid: Id(5),
            version: 1,
            id: id.into(),
            params: params
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            enabled: true,
        }
    }

    fn blur_registry() -> StaticRegistry {
        StaticRegistry::new().with(EffectSpec {
            id: "blur".into(),
            params: BTreeMap::from([
                (
                    "radius".to_owned(),
                    ParamSpec::Float {
                        min: 0.0,
                        max: 100.0,
                        default: 5.0,
                    },
                ),
                (
                    "steps".to_owned(),
                    ParamSpec::Int {
                        min: 1,
                        max: 8,
                        default: 2,
                    },
                ),
                ("tint".to_owned(), ParamSpec::Color),
                (
                    "quality".to_owned(),
                    ParamSpec::Choice {
                        options: vec!["low".into(), "high".into()],
                    },
                ),
                ("label".to_owned(), ParamSpec::Text),
                ("alpha".to_owned(), ParamSpec::Bool { default: true }),
            ]),
        })
    }

    #[test]
    fn identifiers() {
        for ok in ["a", "blur", "film.warm-2", "pack:name/fx_1", "0abc"] {
            assert!(valid_identifier(ok), "{ok}");
        }
        for bad in ["", ".a", "-a", "a b", "a\n", "é", &"a".repeat(97), "a;b"] {
            assert!(!valid_identifier(bad), "{bad:?}");
        }
        assert!(valid_identifier(&"a".repeat(96)));
        for ok in ["radius", "a1_b"] {
            assert!(valid_param_name(ok));
        }
        for bad in ["", "Radius", "1a", "a-b", &"a".repeat(49)] {
            assert!(!valid_param_name(bad), "{bad}");
        }
    }

    #[test]
    fn syntax_validation() {
        assert_eq!(
            instance("blur", &[("radius", ParamValue::Float(2.0))]).validate(),
            Ok(())
        );
        assert_eq!(instance("Bad Id", &[]).validate(), Err("effect.id"));
        assert_eq!(
            instance("a", &[("Bad", ParamValue::Bool(true))]).validate(),
            Err("effect.param_name")
        );
        assert_eq!(
            instance("a", &[("x", ParamValue::Float(f64::NAN))]).validate(),
            Err("param")
        );
        assert_eq!(
            instance("a", &[("x", ParamValue::Color([0.0, 0.0, 0.0, 2.0]))]).validate(),
            Err("param")
        );
        assert_eq!(
            instance("a", &[("x", ParamValue::Text("é".repeat(1025)))]).validate(),
            Err("param")
        );
        let many: Vec<_> = (0..=MAX_PARAMS)
            .map(|i| (format!("p{i}"), ParamValue::Int(1)))
            .collect();
        let mut big = instance("a", &[]);
        big.params = many.into_iter().collect();
        assert_eq!(big.validate(), Err("effect.params"));
        assert_eq!(ParamValue::Int(3).validate(), Ok(()));
        assert_eq!(ParamValue::Bool(true).validate(), Ok(()));
    }

    #[test]
    fn registry_checks_ids_names_types_and_ranges() {
        let registry = blur_registry();
        let ok = instance(
            "blur",
            &[
                ("radius", ParamValue::Float(10.0)),
                ("steps", ParamValue::Int(3)),
                ("tint", ParamValue::Color([0.1, 0.2, 0.3, 1.0])),
                ("quality", ParamValue::Text("high".into())),
                ("label", ParamValue::Text("x".into())),
                ("alpha", ParamValue::Bool(false)),
            ],
        );
        assert_eq!(ok.check_against(&registry), Ok(()));
        assert_eq!(
            instance("nope", &[]).check_against(&registry),
            Err("effect.unknown")
        );
        assert_eq!(
            instance("blur", &[("zzz", ParamValue::Bool(true))]).check_against(&registry),
            Err("effect.param_unknown")
        );
        assert_eq!(
            instance("blur", &[("radius", ParamValue::Float(101.0))]).check_against(&registry),
            Err("param.range")
        );
        assert_eq!(
            instance("blur", &[("steps", ParamValue::Int(0))]).check_against(&registry),
            Err("param.range")
        );
        assert_eq!(
            instance("blur", &[("quality", ParamValue::Text("mid".into()))])
                .check_against(&registry),
            Err("param.range")
        );
        assert_eq!(
            instance("blur", &[("radius", ParamValue::Int(1))]).check_against(&registry),
            Err("param.type")
        );
        assert_eq!(
            instance("blur", &[("radius", ParamValue::Float(f64::INFINITY))])
                .check_against(&registry),
            Err("param")
        );
        assert_eq!(instance("anything", &[]).check_against(&SyntaxOnly), Ok(()));
    }

    #[test]
    fn numeric_helpers() {
        assert_eq!(ParamValue::Float(1.5).as_f64(), Some(1.5));
        assert_eq!(ParamValue::Int(2).as_f64(), Some(2.0));
        assert_eq!(ParamValue::Bool(true).as_f64(), None);
        assert_eq!(
            ParamSpec::Float {
                min: 0.0,
                max: 1.0,
                default: 0.5
            }
            .numeric_range(),
            Some((0.0, 1.0))
        );
        assert_eq!(
            ParamSpec::Int {
                min: 1,
                max: 4,
                default: 2
            }
            .numeric_range(),
            Some((1.0, 4.0))
        );
        assert_eq!(ParamSpec::Color.numeric_range(), None);
    }

    #[test]
    fn serde_round_trip() {
        let e = instance("blur", &[("radius", ParamValue::Float(2.0))]);
        let json = serde_json::to_string(&e).unwrap();
        assert!(!json.contains("enabled"));
        assert_eq!(serde_json::from_str::<EffectInstance>(&json).unwrap(), e);
        let off: EffectInstance =
            serde_json::from_str(r#"{"uid":1,"id":"a","enabled":false}"#).unwrap();
        assert!(!off.enabled);
    }
}
