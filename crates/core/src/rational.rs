//! Exact rational numbers for speed rates and curve tangents.
//!
//! A [`Rational`] is always reduced with a positive denominator, so equal values compare and
//! serialize identically. Arithmetic widens to `i128` and reports overflow instead of wrapping.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::time::{Ticks, TimeError};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RationalError {
    #[error("denominator must be non-zero")]
    ZeroDenominator,
    #[error("rational out of range")]
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(try_from = "RawRational", into = "RawRational")]
pub struct Rational {
    num: i64,
    den: i64,
}

#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct RawRational {
    num: i64,
    den: i64,
}

impl TryFrom<RawRational> for Rational {
    type Error = RationalError;
    fn try_from(raw: RawRational) -> Result<Self, RationalError> {
        Rational::new(raw.num, raw.den)
    }
}

impl From<Rational> for RawRational {
    fn from(r: Rational) -> Self {
        RawRational {
            num: r.num,
            den: r.den,
        }
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rational {
    pub const ZERO: Rational = Rational { num: 0, den: 1 };
    pub const ONE: Rational = Rational { num: 1, den: 1 };

    pub fn new(num: i64, den: i64) -> Result<Rational, RationalError> {
        Rational::from_i128(i128::from(num), i128::from(den))
    }

    pub fn from_int(value: i64) -> Rational {
        Rational { num: value, den: 1 }
    }

    pub fn from_i128(num: i128, den: i128) -> Result<Rational, RationalError> {
        if den == 0 {
            return Err(RationalError::ZeroDenominator);
        }
        let sign = if (num < 0) != (den < 0) { -1 } else { 1 };
        let (n, d) = (num.unsigned_abs(), den.unsigned_abs());
        let g = gcd(n, d).max(1);
        let n = i64::try_from(n / g).map_err(|_| RationalError::Overflow)?;
        let d = i64::try_from(d / g).map_err(|_| RationalError::Overflow)?;
        Ok(Rational {
            num: sign * n,
            den: d,
        })
    }

    pub fn num(self) -> i64 {
        self.num
    }

    pub fn den(self) -> i64 {
        self.den
    }

    pub fn is_positive(self) -> bool {
        self.num > 0
    }

    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub fn recip(self) -> Result<Rational, RationalError> {
        Rational::from_i128(i128::from(self.den), i128::from(self.num))
    }

    pub fn checked_add(self, other: Rational) -> Result<Rational, RationalError> {
        let num = i128::from(self.num) * i128::from(other.den)
            + i128::from(other.num) * i128::from(self.den);
        Rational::from_i128(num, i128::from(self.den) * i128::from(other.den))
    }

    pub fn checked_sub(self, other: Rational) -> Result<Rational, RationalError> {
        self.checked_add(Rational {
            num: other.num.checked_neg().ok_or(RationalError::Overflow)?,
            den: other.den,
        })
    }

    pub fn checked_mul(self, other: Rational) -> Result<Rational, RationalError> {
        Rational::from_i128(
            i128::from(self.num) * i128::from(other.num),
            i128::from(self.den) * i128::from(other.den),
        )
    }

    /// `floor(self * ticks)`, exact.
    pub fn mul_ticks_floor(self, ticks: Ticks) -> Result<Ticks, TimeError> {
        let product = i128::from(self.num) * i128::from(ticks.0);
        let floored = product.div_euclid(i128::from(self.den));
        i64::try_from(floored)
            .map(Ticks)
            .map_err(|_| TimeError::Overflow)
    }

    /// `round_half_up(ticks / self)`, exact; `self` must be positive.
    pub fn div_ticks_round(self, ticks: Ticks) -> Result<Ticks, TimeError> {
        if self.num <= 0 {
            return Err(TimeError::Overflow);
        }
        let numerator = i128::from(ticks.0) * i128::from(self.den);
        let denominator = i128::from(self.num);
        let rounded = (numerator * 2 + denominator).div_euclid(denominator * 2);
        i64::try_from(rounded)
            .map(Ticks)
            .map_err(|_| TimeError::Overflow)
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        (i128::from(self.num) * i128::from(other.den))
            .cmp(&(i128::from(other.num) * i128::from(self.den)))
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn reduces_and_normalizes_sign() {
        let r = Rational::new(6, -4).unwrap();
        assert_eq!((r.num(), r.den()), (-3, 2));
        assert_eq!(Rational::new(0, -5).unwrap(), Rational::ZERO);
        assert_eq!(Rational::new(1, 0), Err(RationalError::ZeroDenominator));
        assert_eq!(
            Rational::from_i128(1, 0),
            Err(RationalError::ZeroDenominator)
        );
        assert_eq!(
            Rational::new(i64::MIN, 1).map(|r| r.num()),
            Err(RationalError::Overflow)
        );
        assert_eq!(
            Rational::from_i128(i128::MAX, 1),
            Err(RationalError::Overflow)
        );
        assert_eq!(Rational::from_int(7).to_string(), "7/1");
    }

    #[test]
    fn arithmetic_is_exact() {
        let a = Rational::new(1, 3).unwrap();
        let b = Rational::new(1, 6).unwrap();
        assert_eq!(a.checked_add(b).unwrap(), Rational::new(1, 2).unwrap());
        assert_eq!(a.checked_sub(b).unwrap(), b);
        assert_eq!(a.checked_mul(b).unwrap(), Rational::new(1, 18).unwrap());
        assert_eq!(a.recip().unwrap(), Rational::from_int(3));
        assert_eq!(Rational::ZERO.recip(), Err(RationalError::ZeroDenominator));
        assert!(a > b && b < a && a.cmp(&a) == Ordering::Equal);
        assert!((a.to_f64() - 1.0 / 3.0).abs() < 1e-15);
        assert!(a.is_positive() && !Rational::ZERO.is_positive());
        let min = Rational {
            num: i64::MIN,
            den: 1,
        };
        assert_eq!(Rational::ONE.checked_sub(min), Err(RationalError::Overflow));
    }

    #[test]
    fn ticks_scaling_floors_and_rounds() {
        let two = Rational::from_int(2);
        assert_eq!(two.mul_ticks_floor(Ticks(5)).unwrap(), Ticks(10));
        let third = Rational::new(1, 3).unwrap();
        assert_eq!(third.mul_ticks_floor(Ticks(10)).unwrap(), Ticks(3));
        assert_eq!(third.mul_ticks_floor(Ticks(-10)).unwrap(), Ticks(-4));
        assert_eq!(two.div_ticks_round(Ticks(5)).unwrap(), Ticks(3));
        assert_eq!(two.div_ticks_round(Ticks(4)).unwrap(), Ticks(2));
        assert!(Rational::ZERO.div_ticks_round(Ticks(1)).is_err());
        let huge = Rational::from_int(i64::MAX);
        assert_eq!(
            huge.mul_ticks_floor(Ticks(i64::MAX)),
            Err(TimeError::Overflow)
        );
        assert_eq!(
            Rational::new(1, i64::MAX)
                .unwrap()
                .div_ticks_round(Ticks(i64::MAX)),
            Err(TimeError::Overflow)
        );
    }

    #[test]
    fn serde_validates() {
        let r: Rational = serde_json::from_str(r#"{"num":4,"den":2}"#).unwrap();
        assert_eq!(serde_json::to_string(&r).unwrap(), r#"{"num":2,"den":1}"#);
        assert!(serde_json::from_str::<Rational>(r#"{"num":1,"den":0}"#).is_err());
        assert!(serde_json::from_str::<Rational>(r#"{"num":1,"den":1,"x":1}"#).is_err());
    }

    proptest! {
        #[test]
        fn add_then_sub_round_trips(an in -1000i64..1000, ad in 1i64..1000, bn in -1000i64..1000, bd in 1i64..1000) {
            let a = Rational::new(an, ad).unwrap();
            let b = Rational::new(bn, bd).unwrap();
            prop_assert_eq!(a.checked_add(b).unwrap().checked_sub(b).unwrap(), a);
        }

        #[test]
        fn floor_is_within_one(n in 1i64..1000, d in 1i64..1000, t in 0i64..1_000_000_000) {
            let got = Rational::new(n, d).unwrap().mul_ticks_floor(Ticks(t)).unwrap().0;
            // In whole numbers: a float cannot tell results this large apart.
            let (exact, floor) = (n * t, got * d);
            prop_assert!(floor <= exact && exact - floor < d);
        }
    }
}
