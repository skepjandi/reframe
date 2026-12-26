//! Combined shapes against what they are by definition, point for point.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, Instant};

use proptest::prelude::*;
use reframe_core::graphic::FillRule;
use reframe_core::graphic::combine::{Area, Combine, filled, merged, outline, path};
use reframe_core::graphic::path::{Path, Point};
use reframe_core::graphic::points::Points;

fn area(data: &str, rule: FillRule) -> Area {
    filled(&Points::of(&Path::parse(data).unwrap()), rule, 0.01)
}

fn turns(area: &Area, p: Point) -> i32 {
    let mut turns = 0;
    for line in area {
        for (i, a) in line.iter().enumerate() {
            let b = line[(i + 1) % line.len()];
            if (a[1] <= p[1]) == (b[1] <= p[1]) {
                continue;
            }
            if a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) > p[0] {
                turns += if b[1] > a[1] { 1 } else { -1 };
            }
        }
    }
    turns
}

fn holds(area: &Area, p: Point) -> bool {
    turns(area, p) != 0
}

fn expected(how: Combine, parts: &[Area], p: Point) -> bool {
    let mut on = parts.iter().map(|area| holds(area, p));
    match how {
        Combine::Unite => on.any(|on| on),
        Combine::Subtract => on.next().unwrap() && !on.any(|on| on),
        Combine::Intersect => on.all(|on| on),
        Combine::Exclude => on.fold(false, |a, b| a != b),
    }
}

/// Near a line both answers are right.
fn on_a_line(areas: &[Area], p: Point) -> bool {
    areas.iter().flatten().any(|line| {
        line.iter().enumerate().any(|(i, a)| {
            let b = line[(i + 1) % line.len()];
            let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
            let long = d[0] * d[0] + d[1] * d[1];
            let t = ((q[0] * d[0] + q[1] * d[1]) / long.max(1e-12)).clamp(0.0, 1.0);
            (q[0] - d[0] * t).hypot(q[1] - d[1] * t) < 0.05
        })
    })
}

fn check(parts: &[Area]) {
    for how in Combine::ALL {
        let whole = merged(parts.to_vec(), how);
        for x in 0..40 {
            for y in 0..40 {
                let p = [f64::from(x) * 5.0 + 1.3, f64::from(y) * 5.0 + 2.1];
                if !on_a_line(parts, p) {
                    let is = holds(&whole, p);
                    assert_eq!(is, expected(how, parts, p), "{how:?} at {p:?}");
                }
            }
        }
    }
}

const ROUND: &str = "M100 20C144 20 180 56 180 100C180 144 144 180 100 180C56 180 20 144 20 100C20 56 56 20 100 20Z";

#[test]
fn all_four_with_holes_and_both_fill_rules() {
    let ring = "M0 0H120V120H0ZM30 30H90V90H30Z";
    let holed = area(ring, FillRule::EvenOdd);
    let solid = area(ring, FillRule::NonZero);
    assert!(!holds(&holed, [60.0, 60.0]) && holds(&solid, [60.0, 60.0]));
    let round = area(ROUND, FillRule::NonZero);
    check(&[holed.clone(), round.clone()]);
    check(&[solid, round.clone()]);
    let bar = area("M10 90L190 60L190 100L10 130Z", FillRule::NonZero);
    check(&[round, holed, bar]);
}

#[test]
fn shapes_that_touch_or_are_apart_or_the_same() {
    let square = |x: f64, y: f64| area(&format!("M{x} {y}h50v50h-50Z"), FillRule::NonZero);
    // A shared side, a shared corner, far apart, one in another, and itself.
    check(&[square(20.0, 20.0), square(70.0, 20.0)]);
    check(&[square(20.0, 20.0), square(70.0, 70.0)]);
    check(&[square(20.0, 20.0), square(140.0, 140.0)]);
    check(&[
        area("M0 0H190V190H0Z", FillRule::NonZero),
        square(50.0, 50.0),
    ]);
    let same = vec![square(20.0, 20.0), square(20.0, 20.0)];
    assert!(merged(same.clone(), Combine::Subtract).is_empty());
    assert!(merged(same.clone(), Combine::Exclude).is_empty());
    assert_eq!(merged(same, Combine::Intersect).len(), 1);
    // A side that is shared leaves no seam.
    let joined = merged(vec![square(20.0, 20.0), square(70.0, 20.0)], Combine::Unite);
    assert_eq!((joined.len(), joined[0].len()), (1, 4));
    assert!(merged(Vec::new(), Combine::Unite).is_empty());
}

#[test]
fn a_line_that_crosses_itself_is_an_area_like_any_other() {
    let star = "M100 10L150 180L10 70L190 70L50 180Z";
    let whole = area(star, FillRule::NonZero);
    let hollow = area(star, FillRule::EvenOdd);
    assert!(holds(&whole, [100.0, 100.0]) && !holds(&hollow, [100.0, 100.0]));
    check(&[whole, hollow, area(ROUND, FillRule::NonZero)]);
}

#[test]
fn flattened_it_has_curves_again_and_few_points() {
    let round = area(ROUND, FillRule::NonZero);
    let bite = area("M100 100H200V200H100Z", FillRule::NonZero);
    let cut = merged(vec![round, bite], Combine::Subtract);
    let flat = path(&cut, 0.05);
    assert!(flat.len() < 24, "{} of {}", flat.len(), cut[0].len());
    assert!(flat.all().any(|(_, anchor)| anchor.after.is_some()));
    for p in cut.iter().flatten() {
        assert!(flat.nearest(*p).unwrap().distance < 0.1);
    }
    assert!(outline(&cut).count() > flat.len());
}

fn hostile() -> impl Strategy<Value = Area> {
    let number = prop_oneof![
        -200.0..200.0f64,
        Just(0.0),
        Just(100.0),
        Just(1e6),
        Just(-1e6),
        Just(1e-9),
    ];
    let line = prop::collection::vec([number.clone(), number], 0..60);
    prop::collection::vec(line, 0..4)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    #[test]
    fn nothing_makes_it_panic_or_run_on(parts in prop::collection::vec(hostile(), 0..4)) {
        let started = Instant::now();
        for how in Combine::ALL {
            let whole = merged(parts.clone(), how);
            for p in whole.iter().flatten().flatten() {
                prop_assert!(p.is_finite());
            }
            path(&whole, 0.1);
        }
        prop_assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn random_shapes_are_right_everywhere(
        lines in prop::collection::vec(
            prop::collection::vec([0.0..200.0f64, 0.0..200.0f64], 3..9), 2..4),
        odd in any::<bool>(),
    ) {
        let rule = if odd { FillRule::EvenOdd } else { FillRule::NonZero };
        let parts: Vec<Area> = lines.iter().map(|line| {
            let mut data = String::new();
            for (i, p) in line.iter().enumerate() {
                data += &format!("{}{} {}", if i == 0 { "M" } else { "L" }, p[0], p[1]);
            }
            area(&(data + "Z"), rule)
        }).collect();
        check(&parts);
    }
}

#[test]
fn two_thousand_points_take_no_time() {
    let wave = |shift: f64| {
        let mut data = "M0 100".to_owned();
        for i in 1..1000 {
            let x = f64::from(i) / 5.0;
            data += &format!("L{x} {}", 60.0 + shift + 40.0 * (x * 1.7 + shift).sin());
        }
        area(&(data + "L200 200L0 200Z"), FillRule::NonZero)
    };
    let started = Instant::now();
    merged(vec![wave(0.0), wave(3.0)], Combine::Exclude);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
}
