//! How numbers are written, and round numbers for an axis.

use serde::{Deserialize, Serialize};

use crate::visual::{FieldResult, check, is_default};

/// Marks on an axis, more or less.
const MARKS: f64 = 5.0;
const MAX_DECIMALS: u8 = 6;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct NumberFormat {
    /// Digits after the point. Absent: as many as the number needs, up to two.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    /// 1.2K, 3.4M and 5.6B instead of all digits.
    #[serde(skip_serializing_if = "is_default")]
    pub compact: bool,
    /// 1.234,5 instead of 1,234.5.
    #[serde(skip_serializing_if = "is_default")]
    pub decimal_comma: bool,
}

impl NumberFormat {
    pub(super) fn validate(&self) -> FieldResult {
        let short = |text: &str| text.chars().count() <= 12 && !text.contains('\0');
        check(short(&self.prefix) && short(&self.suffix), "chart.number")?;
        let decimals = self.decimals.is_none_or(|d| d <= MAX_DECIMALS);
        check(decimals, "chart.number")
    }

    pub fn write(&self, value: f64) -> String {
        self.with(value, self.decimals)
    }

    /// The marks of an axis have as many decimals as their distance needs.
    pub(super) fn mark(&self, value: f64, step: f64) -> String {
        let (part, _) = self.scaled(step.max(value.abs()));
        let needed = (0..=MAX_DECIMALS).find(|d| {
            let scaled = step / part * 10f64.powi(i32::from(*d));
            (scaled - scaled.round()).abs() < 1e-6 * scaled.max(1.0)
        });
        self.with(value, self.decimals.or(needed))
    }

    /// What the number is divided by, and the letter for that.
    fn scaled(&self, value: f64) -> (f64, &'static str) {
        if !self.compact {
            return (1.0, "");
        }
        let steps = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")];
        let mut steps = steps.into_iter();
        // What is written as 1000K is 1M.
        steps
            .find(|(part, _)| value.abs() >= part * 0.9995)
            .unwrap_or((1.0, ""))
    }

    fn with(&self, value: f64, decimals: Option<u8>) -> String {
        let (part, letter) = self.scaled(value);
        let value = value / part;
        let mut text = match decimals {
            Some(decimals) => format!("{:.*}", usize::from(decimals), value.abs()),
            None => {
                let digits = if part > 1.0 { 1 } else { 2 };
                let text = format!("{:.digits$}", value.abs());
                text.trim_end_matches('0').trim_end_matches('.').to_owned()
            }
        };
        let (group, point) = match self.decimal_comma {
            true => ('.', ','),
            false => (',', '.'),
        };
        let whole = text.find('.').unwrap_or(text.len());
        let after = text.split_off(whole).replace('.', &point.to_string());
        let mut out = String::new();
        // A zero has no sign.
        let zero =
            !text.contains(|c| c != '0') && !after.contains(|c: char| ('1'..='9').contains(&c));
        if value < 0.0 && !zero {
            out.push('\u{2212}');
        }
        out.push_str(&self.prefix);
        for (i, digit) in text.chars().enumerate() {
            if i > 0 && (text.len() - i).is_multiple_of(3) {
                out.push(group);
            }
            out.push(digit);
        }
        out + &after + letter + &self.suffix
    }
}

/// The range of an axis and where it is marked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Scale {
    pub low: f64,
    pub high: f64,
    pub step: f64,
}

impl Scale {
    /// Round numbers around `low` to `high`.
    pub fn around(low: f64, high: f64) -> Scale {
        let (mut low, mut high) = (low.min(high), low.max(high));
        if high - low < f64::EPSILON * high.abs().max(1.0) * 16.0 {
            let by = if high == 0.0 { 1.0 } else { high.abs() * 0.1 };
            (low, high) = (low - by, high + by);
        }
        let rough = (high - low) / MARKS;
        let power = 10f64.powf(rough.log10().floor());
        let round = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter();
        let step = round.map(|r| r * power).find(|step| *step >= rough * 0.999);
        let step = step.unwrap_or(rough);
        Scale {
            low: (low / step + 1e-9).floor() * step,
            high: (high / step - 1e-9).ceil() * step,
            step,
        }
    }

    pub fn marks(&self) -> impl Iterator<Item = f64> + use<> {
        let Scale { low, high, step } = *self;
        let count = ((high - low) / step + 1e-6).floor().clamp(0.0, 50.0) as u32;
        let first = (low / step - 1e-9).ceil();
        // Counted, so that no error adds up; a mark at zero is zero.
        (0..=count).map(move |i| (first + f64::from(i)) * step + 0.0)
    }

    /// Where a value is, 0 to 1 from the low end.
    pub fn part(&self, value: f64) -> f64 {
        ((value - self.low) / (self.high - self.low)).clamp(0.0, 1.0)
    }

    pub fn towards(self, other: Scale, by: f64) -> Scale {
        let mix = |a: f64, b: f64| a + (b - a) * by;
        Scale {
            low: mix(self.low, other.low),
            high: mix(self.high, other.high),
            step: if by < 0.5 { self.step } else { other.step },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_asked() {
        let plain = NumberFormat::default();
        for (value, text) in [
            (0.0, "0"),
            (-0.001, "0"),
            (1234.5, "1,234.5"),
            (-1234567.0, "\u{2212}1,234,567"),
            (0.126, "0.13"),
            (1e15, "1,000,000,000,000,000"),
        ] {
            assert_eq!(plain.write(value), text);
        }
        let money = NumberFormat {
            prefix: "$".into(),
            compact: true,
            ..NumberFormat::default()
        };
        for (value, text) in [
            (999.0, "$999"),
            (1200.0, "$1.2K"),
            (999_960.0, "$1M"),
            (-4_200_000.0, "\u{2212}$4.2M"),
        ] {
            assert_eq!(money.write(value), text);
        }
        let share = NumberFormat {
            decimals: Some(1),
            suffix: " %".into(),
            decimal_comma: true,
            ..NumberFormat::default()
        };
        assert_eq!(share.write(1234.56), "1.234,6 %");
        assert_eq!(plain.mark(0.5, 0.25), "0.50");
        assert_eq!(plain.mark(100.0, 50.0), "100");
        assert_eq!(money.mark(1500.0, 500.0), "$1.5K");
    }

    #[test]
    fn an_axis_has_round_marks_around_its_values() {
        let marks = |low, high| Scale::around(low, high).marks().collect::<Vec<_>>();
        assert_eq!(marks(0.0, 47.0), [0.0, 10.0, 20.0, 30.0, 40.0, 50.0]);
        assert_eq!(
            marks(-30.0, 70.0),
            [-40.0, -20.0, 0.0, 20.0, 40.0, 60.0, 80.0]
        );
        assert_eq!(marks(0.0, 100.0), [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        for (low, high) in [
            (0.0, 0.0),
            (5.0, 5.0),
            (-1e15, 1e15),
            (1e15 - 1.0, 1e15),
            (1e-9, 3e-9),
            (-3.0, -1.0),
        ] {
            let scale = Scale::around(low, high);
            assert!(scale.low <= low && scale.high >= high, "{low} {high}");
            assert!(scale.step > 0.0 && (2..20).contains(&scale.marks().count()));
        }
    }
}
