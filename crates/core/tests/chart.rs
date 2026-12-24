//! Charts: where things are is compared with places worked out by hand.
#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use reframe_core::graphic::chart::{Chart, ChartKind, NumberFormat, Series, State};
use reframe_core::graphic::{Graphic, Hold, Node, NodeKind, Paint};
use reframe_core::text::TextContent;
use reframe_core::{Canvas, Operation, Project, apply};
use reframe_core::{Rgba, clip::ClipKind, project::TrackKind, time::FrameRate, time::Ticks};

const KINDS: [ChartKind; 9] = [
    ChartKind::Bar,
    ChartKind::Line,
    ChartKind::Area,
    ChartKind::Donut,
    ChartKind::Progress,
    ChartKind::Number,
    ChartKind::Table,
    ChartKind::Scatter,
    ChartKind::Race,
];

/// Letters that are half as wide as high, on lines of 1.2 times their size.
fn measure(text: &TextContent, scale: f64, wrap: f64) -> [f64; 2] {
    let size = text.size * scale;
    let fits = ((wrap / (size * 0.5)).floor() as usize).max(1);
    let (mut lines, mut widest, mut now) = (1, 0, 0);
    for word in text.text.split(' ') {
        let long = word.chars().count();
        if now > 0 && now + 1 + long > fits {
            lines += 1;
            now = 0;
        }
        now += long + usize::from(now > 0);
        widest = widest.max(now);
    }
    [widest as f64 * size * 0.5, f64::from(lines) * size * 1.2]
}

fn series(name: &str, values: &[f64]) -> Series {
    Series {
        values: values.iter().map(|v| Some(*v)).collect(),
        ..Series::new(name)
    }
}

fn chart(kind: ChartKind, labels: &[&str], all: Vec<Series>) -> Chart {
    let labels = labels.iter().map(|text| (*text).to_owned()).collect();
    let mut chart = Chart::new(kind, labels, all);
    chart.style.size = 20.0;
    chart
}

fn drawn(chart: &Chart, state: f64, grown: f64) -> Vec<Node> {
    chart.nodes([400.0, 300.0], state, grown, &measure)
}

fn color(node: &Node) -> Option<Rgba> {
    match node.fill.as_ref()? {
        Paint::Solid { color } => Some(*color),
        _ => None,
    }
}

/// Rectangles in the colour of a series: left, top, width and height.
fn bars(chart: &Chart, nodes: &[Node], series: usize) -> Vec<[f64; 4]> {
    let own = chart.series[series].color.unwrap();
    nodes
        .iter()
        .filter(|node| matches!(node.kind, NodeKind::Rectangle { .. }))
        .filter(|node| color(node) == Some(own))
        .map(|node| [node.x, node.y, node.width.unwrap(), node.height.unwrap()])
        .collect()
}

fn texts(nodes: &[Node]) -> Vec<&str> {
    let texts = nodes.iter().filter_map(|node| match &node.kind {
        NodeKind::Text { content, .. } => Some(content.text.as_str()),
        _ => None,
    });
    texts.collect()
}

/// Left, top, right and bottom of a text.
fn place(node: &Node) -> Option<(String, [f64; 4])> {
    let NodeKind::Text { content, .. } = &node.kind else {
        return None;
    };
    let wide = node.width.unwrap();
    let high = measure(content, 1.0, wide)[1];
    let top = match node.pin.y {
        Hold::Center => node.y - high / 2.0,
        Hold::End => node.y - high,
        _ => node.y,
    };
    let box_of = [node.x, top, node.x + wide, top + high];
    Some((content.text.clone(), box_of))
}

fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 0.01, "{got} instead of {want}");
}

fn red(mut series: Series) -> Series {
    series.color = Some(Rgba::new(200, 0, 0, 255));
    series
}

#[test]
fn bars_stand_where_the_numbers_say() {
    let own = red(series("A", &[50.0, 100.0, 0.0, -25.0]));
    let chart = chart(ChartKind::Bar, &["a", "b", "c", "d"], vec![own]);
    let nodes = drawn(&chart, 0.0, 1.0);
    // Marks from -25 to 100 in steps of 25. The widest has 3 letters of 7.5 and there are 10 beside it; the
    // labels take a line of 18 and 8 above it, the first mark 10 at the top.
    assert_eq!(texts(&nodes)[..3], ["a", "b", "c"]);
    for mark in ["\u{2212}25", "0", "75", "100"] {
        assert!(texts(&nodes).contains(&mark), "{mark}");
    }
    let (left, top, high) = (32.5, 10.0, 300.0 - 26.0 - 10.0);
    let slot = (400.0 - left) / 4.0;
    let y = |v: f64| top + high * (100.0 - v) / 125.0;
    let bars = bars(&chart, &nodes, 0);
    assert_eq!(bars.len(), 3, "nothing for a zero");
    for (bar, (i, v)) in bars.iter().zip([(0.0, 50.0), (1.0, 100.0), (3.0, -25.0)]) {
        near(bar[0], left + slot * (i + 0.14));
        near(bar[2], slot * 0.72);
        near(bar[1], y(f64::max(v, 0.0)));
        near(bar[3], high * v.abs() / 125.0);
    }
    // Half grown, the first bar has come further than the last, and all begin at zero.
    let half = drawn(&chart, 0.0, 0.5);
    let half = self::bars(&chart, &half, 0);
    near(half[0][1] + half[0][3], y(0.0));
    near(half[0][3], high * 50.0 / 125.0 * 0.75);
    assert!(self::bars(&chart, &drawn(&chart, 0.0, 0.0), 0).is_empty());
}

#[test]
fn stacked_bars_add_up_and_grouped_ones_stand_beside_each_other() {
    let two = vec![red(series("A", &[30.0])), series("B", &[50.0])];
    let mut chart = chart(ChartKind::Bar, &["a"], two);
    chart.series[1].color = Some(Rgba::new(0, 0, 200, 255));
    chart.values = true;
    let grouped = drawn(&chart, 0.0, 1.0);
    let legend = 1;
    let [a, b] = [0, 1].map(|s| bars(&chart, &grouped, s)[legend]);
    near(a[3] / b[3], 0.6);
    near(a[1] + a[3], b[1] + b[3]);
    assert!(a[0] + a[2] < b[0]);
    chart.stacked = true;
    let stacked = drawn(&chart, 0.0, 1.0);
    let [a, b] = [0, 1].map(|s| bars(&chart, &stacked, s)[legend]);
    near(a[0], b[0]);
    near(b[1] + b[3], a[1]);
    near(a[3] / b[3], 0.6);
    assert!(texts(&stacked).contains(&"80") && !texts(&stacked).contains(&"30"));
}

#[test]
fn bars_are_honest_about_where_they_begin() {
    let mut chart = chart(
        ChartKind::Bar,
        &["a", "b"],
        vec![series("A", &[96.0, 99.0])],
    );
    let paths = |chart: &Chart| {
        let nodes = drawn(chart, 0.0, 1.0);
        let paths = nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Path { .. }));
        paths.count()
    };
    assert!(texts(&drawn(&chart, 0.0, 1.0)).contains(&"0"));
    assert_eq!(paths(&chart), 0);
    for horizontal in [false, true] {
        chart.horizontal = horizontal;
        chart.range = Some([90.0, 100.0]);
        assert_eq!(paths(&chart), 1, "the axis is marked as cut");
        chart.range = Some([0.0, 100.0]);
        assert_eq!(paths(&chart), 0);
    }
}

#[test]
fn a_line_is_one_path_and_breaks_where_a_value_is_missing() {
    let mut own = red(series("A", &[1.0, 2.0, 3.0, 2.0, 1.0]));
    let whole = chart(
        ChartKind::Line,
        &["a", "b", "c", "d", "e"],
        vec![own.clone()],
    );
    let lines = |chart: &Chart| -> Vec<(String, f64)> {
        let nodes = drawn(chart, 0.0, 0.4);
        let paths = nodes.into_iter().filter_map(|node| match node.kind {
            NodeKind::Path { data, .. } => Some((data, node.stroke?.trim_end)),
            _ => None,
        });
        paths.collect()
    };
    let one = lines(&whole);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].0.matches('L').count(), 4);
    near(one[0].1, 0.4);
    own.values[2] = None;
    let broken = Chart {
        series: vec![own],
        ..whole
    };
    assert_eq!(lines(&broken).len(), 2);
}

#[test]
fn shares_of_a_donut_add_up_to_a_hundred() {
    let chart = chart(
        ChartKind::Donut,
        &["a", "b", "c"],
        vec![series("A", &[1.0, 1.0, 1.0])],
    );
    let nodes = drawn(&chart, 0.0, 1.0);
    let shares: Vec<&str> = texts(&nodes)
        .into_iter()
        .filter(|t| t.ends_with('%'))
        .collect();
    assert_eq!(shares, ["34 %", "33 %", "33 %"]);
    let rings = nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Path { .. }));
    assert_eq!(rings.count(), 3);
}

#[test]
fn a_big_number_says_how_it_changed() {
    let mut chart = chart(
        ChartKind::Number,
        &["May", "June"],
        vec![series("A", &[2000.0, 2500.0])],
    );
    chart.number = NumberFormat {
        prefix: "$".into(),
        ..NumberFormat::default()
    };
    let nodes = drawn(&chart, 0.0, 1.0);
    assert_eq!(texts(&nodes), ["$2,500", "25 % since May"]);
    assert!(texts(&drawn(&chart, 0.0, 0.5)).contains(&"$1,250"));
}

#[test]
fn it_moves_smoothly_from_one_set_of_numbers_to_another() {
    let own = red(series("A", &[10.0, 40.0]));
    let mut chart = chart(ChartKind::Bar, &["a", "b"], vec![own]);
    chart.states = vec![State {
        name: "Later".into(),
        values: vec![vec![Some(90.0), Some(20.0)]],
    }];
    let at = |state: f64| bars(&chart, &drawn(&chart, state, 1.0), 0);
    let mut last = at(0.0);
    for step in 1..=200 {
        let now = at(f64::from(step) / 200.0);
        assert_eq!(now.len(), last.len());
        for (a, b) in now.iter().zip(&last) {
            for (a, b) in a.iter().zip(b) {
                assert!((a - b).abs() < 6.0, "step {step}: {a} {b}");
            }
        }
        last = now;
    }
    // The same as if the new numbers had been there from the start, but for the name of the state.
    near(last[0][3] / last[1][3], 4.5);
}

#[test]
fn bars_overtake_each_other_in_a_race() {
    let mut chart = chart(
        ChartKind::Race,
        &["a", "b", "c"],
        vec![series("A", &[30.0, 20.0, 10.0])],
    );
    chart.states = vec![State {
        name: "2026".into(),
        values: vec![vec![Some(5.0), Some(20.0), Some(60.0)]],
    }];
    let order = |state: f64| {
        let nodes = drawn(&chart, state, 1.0);
        let mut places: Vec<(String, [f64; 4])> = nodes.iter().filter_map(place).collect();
        places.retain(|(text, _)| ["a", "b", "c"].contains(&text.as_str()));
        places.sort_by(|a, b| a.1[1].total_cmp(&b.1[1]));
        places.into_iter().map(|(text, _)| text).collect::<String>()
    };
    assert_eq!((order(0.0), order(1.0)), ("abc".into(), "cba".into()));
    assert!(texts(&drawn(&chart, 1.0, 1.0)).contains(&"2026"));
}

fn meets(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] + 0.01 < b[2] && b[0] + 0.01 < a[2] && a[1] + 0.01 < b[3] && b[1] + 0.01 < a[3]
}

#[test]
fn labels_below_never_meet() {
    let long = "A rather long label";
    for count in [1, 2, 5, 12, 60, 200] {
        for text in ["x", "Label", long, "Unbreakablelabelthatislong"] {
            let labels: Vec<String> = (0..count).map(|i| format!("{text} {i}")).collect();
            let values = vec![Some(5.0); count];
            let own = Series {
                values,
                ..Series::new("A")
            };
            for kind in [ChartKind::Bar, ChartKind::Line] {
                let mut chart = Chart::new(kind, labels.clone(), vec![own.clone()]);
                chart.style.size = 20.0;
                let nodes = drawn(&chart, 0.0, 1.0);
                let places: Vec<_> = nodes.iter().filter_map(place).collect();
                let below: Vec<_> = places
                    .iter()
                    .filter(|(t, _)| t.starts_with(&text[..1]))
                    .collect();
                assert!(!below.is_empty());
                for (i, a) in below.iter().enumerate() {
                    for b in &below[i + 1..] {
                        assert!(!meets(&a.1, &b.1), "{count} {text}: {a:?} {b:?}");
                    }
                }
            }
        }
    }
}

fn project_with(chart: Chart) -> Result<Project, String> {
    let canvas = Canvas::new(1920, 1080, FrameRate::new(30, 1).unwrap());
    let mut p = Project::new("Chart", canvas).unwrap();
    let kind = TrackKind::Overlay;
    let track = apply(&mut p, Operation::AddTrack { kind, index: None });
    let node = Node::new(NodeKind::Chart {
        chart: Box::new(chart),
    });
    let graphic = Graphic {
        nodes: vec![node.at(0.0, 0.0, 400.0, 300.0)],
        ..Graphic::new(400.0, 300.0)
    };
    let add = Operation::AddClip {
        track: track.unwrap().created[0],
        kind: ClipKind::Graphic(Box::new(graphic)),
        start: Ticks::ZERO,
        duration: Ticks(705_600_000),
        trim_in: Ticks::ZERO,
    };
    apply(&mut p, add).map_err(|e| e.to_string())?;
    Ok(p)
}

#[test]
fn a_chart_keeps_its_data_in_the_file() {
    let mut own = chart(ChartKind::Bar, &["a", "b"], vec![series("A", &[1.5, -2.0])]);
    own.series[0].values[1] = None;
    let p = project_with(own).unwrap();
    let text = serde_json::to_string(&p).unwrap();
    assert!(text.contains(r#""type":"chart""#) && text.contains("[1.5,null]"));
    let read: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(read, p);
}

#[test]
fn charts_that_make_no_sense_are_refused() {
    let good = || chart(ChartKind::Bar, &["a", "b"], vec![series("A", &[1.0, 2.0])]);
    project_with(good()).unwrap();
    let bad: [fn(&mut Chart); 11] = [
        |c| c.series.clear(),
        |c| c.series[0].values.push(Some(1.0)),
        |c| c.series[0].values[0] = Some(f64::NAN),
        |c| c.series[0].values[0] = Some(1e300),
        |c| c.labels = vec!["x".into(); 5_000],
        |c| c.range = Some([5.0, 5.0]),
        |c| c.state = -1.0,
        |c| {
            c.states = vec![State {
                name: String::new(),
                values: vec![],
            }]
        },
        |c| c.style.size = f64::INFINITY,
        |c| c.number.prefix = "x".repeat(1_000),
        |c| {
            c.kind = ChartKind::Donut;
            c.series[0].values[0] = Some(-1.0);
        },
    ];
    for (i, change) in bad.iter().enumerate() {
        let mut chart = good();
        change(&mut chart);
        assert!(project_with(chart).is_err(), "{i}");
    }
}

fn any_chart() -> impl Strategy<Value = Chart> {
    let value = prop_oneof![
        3 => (-1e3..1e3f64).prop_map(Some),
        1 => Just(None),
        1 => Just(Some(0.0)),
        1 => (-1e15..1e15f64).prop_map(Some),
    ];
    let numbers = move |rows: usize, columns: usize| {
        let column = prop::collection::vec(value.clone(), rows);
        prop::collection::vec(column, columns)
    };
    (0..KINDS.len(), 1..30usize, 1..4usize, any::<[bool; 4]>())
        .prop_flat_map(move |(kind, rows, columns, flags)| {
            (
                Just((kind, rows, flags)),
                numbers(rows, columns),
                numbers(rows, columns),
            )
        })
        .prop_map(|((kind, rows, flags), first, second)| {
            let kind = KINDS[kind];
            let whole = matches!(kind, ChartKind::Donut | ChartKind::Progress);
            let tidy = |values: Vec<Option<f64>>| -> Vec<Option<f64>> {
                let abs = |v: f64| if whole { v.abs() } else { v };
                values.into_iter().map(|v| v.map(abs)).collect()
            };
            let labels = (0..rows).map(|i| format!("Label {i}")).collect();
            let all = first.into_iter().enumerate().map(|(i, values)| Series {
                values: tidy(values),
                ..Series::new(format!("Series {i}"))
            });
            let mut chart = Chart::new(kind, labels, all.collect());
            chart.states = vec![State {
                name: "Next".into(),
                values: second.into_iter().map(tidy).collect(),
            }];
            [chart.horizontal, chart.stacked, chart.values, _] = flags;
            chart.highlight = flags[3].then_some(1);
            chart.title = "Title".into();
            chart.source = "Source".into();
            chart
        })
}

/// Numbers that are longer than the chart is wide.
#[test]
fn long_numbers_beside_an_axis_leave_room_for_the_chart() {
    for kind in [ChartKind::Scatter, ChartKind::Line, ChartKind::Bar] {
        let own = Series {
            values: vec![Some(0.0), Some(-833_052_261_477_353.8)],
            ..Series::new("A")
        };
        let chart = Chart::new(kind, vec!["a".into(), "b".into()], vec![own]);
        for node in chart.nodes([210.0, 1160.0], 0.0, 1.0, &measure) {
            let wide = node.width.unwrap_or(0.0);
            let shape = !matches!(node.kind, NodeKind::Text { .. });
            assert!(!shape || node.x + wide <= 212.0, "{kind:?}: {node:?}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    /// Whatever the numbers, the box and the moment: all that is drawn could be a graphic of its
    /// own, and is not far outside of the box.
    #[test]
    fn everything_drawn_is_valid(
        chart in any_chart(),
        size in (1.0..2000.0f64, 1.0..2000.0f64),
        state in 0.0..1.0f64,
        grown in 0.0..1.0f64,
    ) {
        project_with(chart.clone()).unwrap();
        for grown in [0.0, grown, 1.0] {
            let nodes = chart.nodes([size.0, size.1], state, grown, &measure);
            for node in &nodes {
                let [w, h] = [node.width, node.height].map(|v| v.unwrap_or(0.0));
                for v in [node.x, node.y, w, h] {
                    prop_assert!(v.is_finite() && v.abs() < 10_000.0, "{node:?}");
                }
                prop_assert!(w >= 0.0 && h >= 0.0);
                if let NodeKind::Rectangle { .. } = node.kind {
                    let inside = node.x >= -10.0 && node.x + w <= size.0 * 1.05 + 10.0;
                    prop_assert!(inside, "{size:?} {:?}: {node:?}", chart.kind);
                }
                if let NodeKind::Path { data, .. } = &node.kind {
                    prop_assert!(!data.contains("NaN") && !data.contains("inf"));
                }
            }
        }
    }
}
