//! How long the animations of a page take.

use std::collections::HashMap;

use crate::style::{Part, What};

/// The smallest and the largest that something can be, and whether it is a time. Both are needed:
/// `calc(1s - var(--i) * .1s)` is longest with the smallest `--i`.
pub type Span = (f64, f64, bool);

/// What each custom property can be, wherever it is set.
pub type Numbers = HashMap<String, Span>;

/// The seconds or the number that a part can be. `None` when it cannot be told.
pub fn span(part: &Part, numbers: &Numbers) -> Option<Span> {
    match &part.what {
        What::Number(number) => Some((*number, *number, false)),
        What::Size(number, unit) => {
            let seconds = match unit.as_str() {
                "s" => *number,
                "ms" => number / 1000.0,
                _ => return None,
            };
            Some((seconds, seconds, true))
        }
        What::Function(name, inside) if name == "var" => {
            let inside: Vec<_> = inside
                .iter()
                .filter(|part| part.what != What::Space)
                .collect();
            let What::Ident(name) = &inside.first()?.what else {
                return None;
            };
            let known = numbers.get(name).copied();
            // `var(--i, 0)`
            let instead = inside.get(2).and_then(|part| span(part, numbers));
            match (known, instead) {
                (Some(a), Some(b)) if a.2 == b.2 => Some((a.0.min(b.0), a.1.max(b.1), a.2)),
                (Some(_), Some(_)) => None,
                (one, other) => one.or(other),
            }
        }
        What::Function(name, inside) if name == "calc" => sum(inside, numbers),
        What::Round(inside) => sum(inside, numbers),
        _ => None,
    }
}

/// `a + b * c - d`
fn sum(parts: &[Part], numbers: &Numbers) -> Option<Span> {
    let parts: Vec<_> = parts
        .iter()
        .filter(|part| part.what != What::Space)
        .collect();
    let mut all: Option<(Span, char)> = None;
    let mut product: Option<Span> = None;
    let mut sign = '+';
    let mut waiting = Some('*');
    for part in parts {
        if let What::Sign(found) = part.what {
            if waiting.is_some() {
                return None;
            }
            waiting = Some(found);
            if matches!(found, '+' | '-') {
                all = Some((join(all, sign, product.take()?)?, sign));
                sign = found;
            }
            continue;
        }
        let next = span(part, numbers)?;
        product = Some(match (product, waiting.take()?) {
            (None, _) => next,
            (Some(before), '*') => times(before, next)?,
            (Some(before), '/') if !next.2 && next.0 == next.1 && next.0 != 0.0 => {
                times(before, (1.0 / next.0, 1.0 / next.0, false))?
            }
            _ => return None,
        });
    }
    join(all, sign, product?)
}

fn join(all: Option<(Span, char)>, sign: char, (from, to, is_time): Span) -> Option<Span> {
    let (from, to) = match sign {
        '-' => (-to, -from),
        _ => (from, to),
    };
    match all {
        None => Some((from, to, is_time)),
        Some((before, _)) if before.2 == is_time => Some((before.0 + from, before.1 + to, is_time)),
        Some(_) => None,
    }
}

fn times(a: Span, b: Span) -> Option<Span> {
    if a.2 && b.2 {
        return None;
    }
    let all = [a.0 * b.0, a.0 * b.1, a.1 * b.0, a.1 * b.1];
    let least = all.into_iter().fold(f64::INFINITY, f64::min);
    let most = all.into_iter().fold(f64::NEG_INFINITY, f64::max);
    Some((least, most, a.2 || b.2))
}
