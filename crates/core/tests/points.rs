//! The points of a path: what is changed changes, and the rest of the line stays.
#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use reframe_core::graphic::path::{Path, Point};
use reframe_core::graphic::points::{Contour, Kind, Points, Side};
use reframe_core::graphic::trace;
use reframe_core::graphic::{Node, NodeKind};

fn points(data: &str) -> Points {
    Points::of(&Path::parse(data).unwrap())
}

/// Points on the drawn line, close together.
fn drawn(points: &Points) -> Vec<Point> {
    let path = Path::parse(&points.data()).unwrap();
    let lines = trace::flatten(path.segments().iter().copied());
    let walk = |line: &trace::Line| {
        let count = line.points.len();
        let sides = if line.closed { count } else { count - 1 };
        let sides = (0..sides).map(move |i| (line.points[i], line.points[(i + 1) % count]));
        let on = sides.flat_map(|(a, b)| {
            (0..8).map(move |i| {
                let part = f64::from(i) / 8.0;
                [0, 1].map(|j| a[j] + (b[j] - a[j]) * part)
            })
        });
        on.collect::<Vec<_>>()
    };
    lines.iter().flat_map(walk).collect()
}

/// The furthest any part of one line is from the other, both ways.
fn apart(a: &Points, b: &Points) -> f64 {
    let far = |from: &Points, to: &Points| {
        let off = |p: &Point| to.nearest(*p).unwrap().distance;
        drawn(from).iter().map(off).fold(0.0, f64::max)
    };
    far(a, b).max(far(b, a))
}

const LEAF: &str = "M10 50C10 20 40 10 60 10C90 10 100 40 90 70L50 95Q20 90 10 50Z";

#[test]
fn reading_and_writing_gives_the_same_line() {
    for data in [
        LEAF,
        "M0 0L10 0L10 10",
        "M0 0H50V50H0ZM10 10V40H40V10Z",
        "M10 80A45 45 0 0 0 125 125",
    ] {
        let read = points(data);
        let again = points(&read.data());
        assert_eq!(again.len(), read.len(), "{data}");
        // What is drawn here are short straight pieces.
        assert!(apart(&read, &again) < 0.2, "{data}");
    }
    let holed = points("M0 0H50V50H0ZM10 10V40H40V10Z");
    assert_eq!(holed.contours.len(), 2);
    assert!(
        holed
            .contours
            .iter()
            .all(|c| c.closed && c.anchors.len() == 4)
    );
}

#[test]
fn what_a_point_is_comes_from_its_handles() {
    let mut leaf = points(LEAF);
    let kind = |points: &Points, i| points.get([0, i]).unwrap().kind();
    assert_eq!(kind(&leaf, 1), Kind::Smooth);
    assert_eq!(kind(&leaf, 2), Kind::Corner);
    leaf.set_kind(&[[0, 1]], Kind::Symmetric);
    assert_eq!(kind(&leaf, 1), Kind::Symmetric);
    // Pulled at one side, the other goes along.
    let at = leaf.get([0, 1]).unwrap().at;
    let anchor = leaf.get_mut([0, 1]).unwrap();
    anchor.pull(Side::After, [at[0] + 20.0, at[1] + 5.0], false);
    assert_eq!(anchor.before, Some([at[0] - 20.0, at[1] - 5.0]));
    anchor.pull(Side::After, [at[0], at[1] + 5.0], true);
    assert_eq!(anchor.before, Some([at[0] - 20.0, at[1] - 5.0]));
    assert_eq!(anchor.kind(), Kind::Corner);
    leaf.set_kind(&[[0, 1]], Kind::Corner);
    assert_eq!(leaf.get([0, 1]).unwrap().before, None);
    leaf.set_kind(&[[0, 1]], Kind::Smooth);
    assert_eq!(kind(&leaf, 1), Kind::Smooth);
}

#[test]
fn lines_are_cut_joined_and_turned_round() {
    let mut square = points("M0 0H10V10H0Z");
    let ends = square.cut([0, 2]).unwrap();
    assert_eq!(square.contours[0].anchors.len(), 5);
    assert!(!square.contours[0].closed);
    assert_eq!(square.get(ends[0]).unwrap().at, [10.0, 10.0]);
    let two = square.cut([0, 2]).unwrap();
    assert_eq!((square.contours.len(), two), (2, [[0, 2], [1, 0]]));
    assert!(square.join([0, 2], [1, 0]));
    assert!(square.join([0, 0], [0, 4]));
    let Contour { anchors, closed } = &square.contours[0];
    assert!(*closed && anchors.len() == 4);
    assert!(apart(&square, &points("M0 0H10V10H0Z")) < 1e-9);
    assert!(!square.join([0, 0], [0, 1]), "a closed line has no ends");

    // Ends that lie the wrong way round, and apart.
    let mut two = points("M0 0L10 0M10 10L20 10");
    assert!(two.join([0, 0], [1, 1]));
    let at: Vec<Point> = two.contours[0].anchors.iter().map(|a| a.at).collect();
    assert_eq!(at, [[10.0, 0.0], [0.0, 0.0], [20.0, 10.0], [10.0, 10.0]]);
    two.reverse(0);
    assert_eq!(two.contours[0].anchors[0].at, [10.0, 10.0]);
}

#[test]
fn shapes_become_paths_that_look_the_same() {
    let shapes = [
        (NodeKind::Rectangle { corner_radius: 0.0 }, 4, 0.0),
        (NodeKind::Rectangle { corner_radius: 8.0 }, 8, 8.0),
        (NodeKind::Ellipse {}, 4, 0.0),
        (
            NodeKind::Polygon {
                points: 5,
                inner_ratio: Some(0.5),
            },
            10,
            0.0,
        ),
    ];
    for (kind, count, radius) in shapes {
        let made = Points::of_shape(&Node::new(kind), [100.0, 60.0], radius).unwrap();
        assert_eq!(made.len(), count);
        let bounds = Path::parse(&made.data()).unwrap().bounds().unwrap();
        assert!(bounds.x >= -1e-9 && bounds.x + bounds.width <= 100.0 + 1e-9);
    }
    let round = Points::of_shape(&Node::new(NodeKind::Ellipse {}), [100.0, 100.0], 0.0).unwrap();
    for p in drawn(&round) {
        assert!(((p[0] - 50.0).hypot(p[1] - 50.0) - 50.0).abs() < 0.3);
    }
}

#[test]
fn a_line_by_hand_gets_fewer_points() {
    // A wave of 400 short pieces with a corner in the middle.
    let mut data = "M0 50".to_owned();
    for i in 1..=400 {
        let x = f64::from(i);
        let y = 50.0 + 30.0 * (x / 40.0).sin().abs().mul_add(1.0, 0.0);
        data += &format!("L{x} {y:.3}");
    }
    let long = points(&data);
    let mut short = long.clone();
    short.simplify(0.5);
    assert!(short.len() < 40, "{}", short.len());
    assert!(apart(&long, &short) < 0.8, "{}", apart(&long, &short));
    // Corners stay, and what is simple already is left alone.
    let mut square = points("M0 0H10V10H0Z");
    square.simplify(1.0);
    assert_eq!(square, points("M0 0H10V10H0Z"));
}

fn any_point() -> impl Strategy<Value = Point> {
    [-200.0..200.0f64, -200.0..200.0f64]
}

fn any_path() -> impl Strategy<Value = Points> {
    let step = (any_point(), any_point(), any_point(), any::<bool>());
    let line = (
        any_point(),
        prop::collection::vec(step, 2..8),
        any::<bool>(),
    );
    prop::collection::vec(line, 1..3).prop_map(|lines| {
        let mut data = String::new();
        for (start, steps, closed) in lines {
            data += &format!("M{} {}", start[0], start[1]);
            for (a, b, p, straight) in steps {
                data += &match straight {
                    true => format!("L{} {}", p[0], p[1]),
                    false => format!("C{} {} {} {} {} {}", a[0], a[1], b[0], b[1], p[0], p[1]),
                };
            }
            if closed {
                data.push('Z');
            }
        }
        points(&data)
    })
}

proptest! {
    #[test]
    fn a_new_point_changes_nothing_that_is_seen(
        path in any_path(), line in 0usize..3, from in 0usize..8, part in 0.0..1.0f64,
    ) {
        let mut more = path.clone();
        let Some(made) = more.insert([line, from], part) else { return Ok(()) };
        prop_assert_eq!(more.len(), path.len() + 1);
        let on = path.nearest(more.get(made).unwrap().at).unwrap();
        prop_assert!(on.distance < 0.01);
        // At the same places of the two halves.
        for i in 0..=20 {
            let t = f64::from(i) / 20.0;
            let whole = at(&path, [line, from], t);
            let half = match t <= part {
                true => at(&more, [line, from], if part > 0.0 { t / part } else { 0.0 }),
                false => at(&more, made, (t - part) / (1.0 - part)),
            };
            prop_assert!((whole[0] - half[0]).hypot(whole[1] - half[1]) < 0.01);
        }
    }

    #[test]
    fn a_point_that_was_put_in_is_taken_out_again(path in any_path(), part in 0.2..0.8f64) {
        let mut same = path.clone();
        let made = same.insert([0, 0], part).unwrap();
        same.remove(&[made]);
        prop_assert_eq!(same.len(), path.len());
        let size = drawn(&path).iter().flatten().fold(1.0f64, |a, b| a.max(b.abs()));
        for i in 0..=20 {
            let t = f64::from(i) / 20.0;
            let off = same.nearest(at(&path, [0, 0], t)).unwrap().distance;
            prop_assert!(off < size * 0.05, "{} of {}", off, size);
        }
    }

    #[test]
    fn nothing_that_is_done_panics(
        path in any_path(), line in 0usize..3, point in 0usize..9, other in 0usize..9,
    ) {
        let mut path = path;
        let which = [line, point];
        path.set_kind(&[which, [line, other]], Kind::Smooth);
        path.cut(which);
        path.join([0, 0], [line, other]);
        path.reverse(line);
        path.simplify(1.0);
        path.remove(&[which, [0, 0]]);
        if !path.is_empty() {
            Path::parse(&path.data()).unwrap();
        }
    }
}

/// A place on the piece of the line that begins at a point.
fn at(points: &Points, [line, from]: [usize; 2], t: f64) -> Point {
    let contour = &points.contours[line];
    let a = &contour.anchors[from];
    let b = &contour.anchors[(from + 1) % contour.anchors.len()];
    if a.after.is_none() && b.before.is_none() {
        return [0, 1].map(|i| a.at[i] + (b.at[i] - a.at[i]) * t);
    }
    let (c, d) = (a.after.unwrap_or(a.at), b.before.unwrap_or(b.at));
    let u = 1.0 - t;
    [0, 1].map(|i| {
        u * u * u * a.at[i] + 3.0 * u * u * t * c[i] + 3.0 * u * t * t * d[i] + t * t * t * b.at[i]
    })
}
