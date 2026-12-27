//! Finds keyframes for a movement that was only looked at, moment by moment: as few as can be, with
//! the curves of the page.

use reframe_core::keyframe::Interpolation;
use reframe_core::{TICKS_PER_SECOND, Ticks};

/// The engine works out its curves only to about this time.
const LATE: i64 = TICKS_PER_SECOND * 6 / 1_000;

/// The curves a page can name, and those it writes out itself.
pub fn curves(html: &str) -> Vec<Interpolation> {
    let cubic = |[x1, y1, x2, y2]: [f64; 4]| Interpolation::Cubic { x1, y1, x2, y2 };
    let mut found = vec![
        Interpolation::Linear,
        // `ease`, which is what a page has without a word about it.
        cubic([0.25, 0.1, 0.25, 1.0]),
        Interpolation::EaseOut,
        Interpolation::EaseIn,
        Interpolation::EaseInOut,
    ];
    for rest in html.split("cubic-bezier(").skip(1).take(100) {
        let inside = rest.split(')').next().unwrap_or_default();
        let numbers = inside.split(',').map(|part| part.trim().parse().ok());
        let numbers: Option<Vec<f64>> = numbers.collect();
        let Some(Ok(numbers)) = numbers.map(<[f64; 4]>::try_from) else {
            continue;
        };
        let curve = cubic(numbers);
        if curve.validate().is_ok() && !found.contains(&curve) {
            found.push(curve);
        }
    }
    found
}

/// The shares of a round at which the page gives values, with 0 and 1.
pub fn offsets(html: &str) -> Vec<f64> {
    let mut found = vec![0.0, 1.0];
    for rest in html.split("@keyframes").skip(1).take(200) {
        let mut depth = 0;
        let mut head = String::new();
        for sign in rest.chars() {
            match sign {
                '{' => {
                    let shares = head
                        .split(',')
                        .filter_map(|part| part.trim().strip_suffix('%'));
                    found.extend(
                        shares.filter_map(|share| Some(share.parse::<f64>().ok()? / 100.0)),
                    );
                    depth += 1;
                    head.clear();
                }
                '}' => {
                    depth -= 1;
                    head.clear();
                    if depth <= 0 {
                        break;
                    }
                }
                _ => head.push(sign),
            }
        }
    }
    found.retain(|share| (0.0..=1.0).contains(share));
    found.sort_by(f64::total_cmp);
    found.dedup();
    found
}

/// Which moments need a key, each with the way to the next one. Empty when nothing moves.
///
/// `slack` is how far off a value may be, in its own unit.
pub fn keys<const N: usize>(
    times: &[Ticks],
    values: &[[f64; N]],
    slack: f64,
    curves: &[Interpolation],
) -> Vec<(usize, Interpolation)> {
    let Some(first) = values.first() else {
        return Vec::new();
    };
    let near = |a: &[f64; N], b: &[f64; N]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= slack);
    if values.iter().all(|value| near(value, first)) {
        return Vec::new();
    }
    let last = values.len() - 1;
    let mut found = Vec::new();
    let mut at = 0;
    while at < last {
        // It stands still for a while.
        let rest = values[at..]
            .iter()
            .take_while(|value| near(value, &values[at]))
            .count();
        if rest > 2 {
            found.push((at, Interpolation::Linear));
            at += rest - 1;
            continue;
        }
        let (to, curve) = longest(times, values, at, slack, curves);
        found.push((at, curve));
        at = to;
    }
    found.push((last, Interpolation::Linear));
    found
}

/// The longest way from `from` that one curve can go.
fn longest<const N: usize>(
    times: &[Ticks],
    values: &[[f64; N]],
    from: usize,
    slack: f64,
    curves: &[Interpolation],
) -> (usize, Interpolation) {
    let mut best = (from + 1, Interpolation::Linear);
    let start = &values[from];
    for curve in curves {
        // A curve only fits when its end is the right one, so every end is tried, the farthest first.
        let ends = (best.0 + 1..values.len()).rev();
        for end in ends {
            let goal = &values[end];
            let fits = |index: usize| {
                let whole = (times[end].0 - times[from].0).max(1);
                let share = (times[index].0 - times[from].0) as f64 / whole as f64;
                let late = LATE as f64 / whole as f64;
                let done = [share - late, share + late].map(|share| curve.progress(share));
                let mut pairs = start.iter().zip(goal).zip(&values[index]);
                pairs.all(|((a, b), value)| {
                    let [one, other] = done.map(|done| a + (b - a) * done);
                    (one.min(other) - slack..=one.max(other) + slack).contains(value)
                })
            };
            // The middle tells most of the wrong ones apart at once.
            if fits(usize::midpoint(from, end)) && (from + 1..end).all(fits) {
                best = (end, *curve);
                break;
            }
        }
    }
    best
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn even(count: usize) -> Vec<Ticks> {
        (0..count as i64)
            .map(|at| Ticks(at * TICKS_PER_SECOND / 120))
            .collect()
    }

    #[test]
    fn a_page_tells_where_its_values_are() {
        let page = "p { width: 40% } @keyframes a { 0%, 30% { opacity: 0 } 70.5%{opacity:1} } @keyframes b { from { width: 10% } to { width: 20% } }";
        assert_eq!(offsets(page), [0.0, 0.3, 0.705, 1.0]);
    }

    fn eased(from: f64, to: f64, steps: usize, curve: Interpolation) -> Vec<[f64; 1]> {
        let at = |step: usize| from + (to - from) * curve.progress(step as f64 / steps as f64);
        (0..=steps).map(|step| [at(step)]).collect()
    }

    #[test]
    fn a_movement_gets_back_its_own_keys() {
        let page = "a { animation: b 1s cubic-bezier(0.2, 0.9, 0.3, 1) }";
        let curves = curves(page);
        let own = *curves.last().unwrap();
        assert_eq!(
            own,
            Interpolation::Cubic {
                x1: 0.2,
                y1: 0.9,
                x2: 0.3,
                y2: 1.0
            }
        );
        let mut values = vec![[40.0]; 24];
        values.extend(eased(40.0, 0.0, 72, own));
        values.extend(vec![[0.0]; 60]);
        let keys = keys(&even(values.len()), &values, 0.05, &curves);
        let times: Vec<usize> = keys.iter().map(|(at, _)| *at).collect();
        assert_eq!(times.len(), 4, "{keys:?}");
        assert!(
            times[1].abs_diff(24) <= 1 && times[2].abs_diff(96) <= 8,
            "{keys:?}"
        );
        assert_eq!(keys[1].1, own);
    }

    #[test]
    fn what_stands_still_has_no_keys() {
        assert!(keys(&even(50), &[[1.0, 2.0]; 50], 0.01, &curves("")).is_empty());
        assert!(keys::<2>(&[], &[], 0.01, &curves("")).is_empty());
    }

    #[test]
    fn a_movement_of_no_known_kind_stays_close() {
        let values: Vec<[f64; 1]> = (0..200)
            .map(|step| [(f64::from(step) / 9.0).sin() * 50.0])
            .collect();
        let keys = keys(&even(values.len()), &values, 0.2, &curves(""));
        for (index, value) in values.iter().enumerate() {
            let next = keys.iter().position(|(at, _)| *at >= index).unwrap().max(1);
            let ((from, curve), (to, _)) = (keys[next - 1], keys[next]);
            let share = (index - from) as f64 / (to - from) as f64;
            let is = values[from][0] + (values[to][0] - values[from][0]) * curve.progress(share);
            assert!((is - value[0]).abs() <= 5.0, "{index}");
        }
        assert!(keys.len() < 60, "{}", keys.len());
    }
}
