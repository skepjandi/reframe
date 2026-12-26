//! Editing a graphic by hand: what is seen goes where it is put, and the rest stays.
#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::arrange::{Area, Arranger, Axis, Edge};
use reframe_core::graphic::layout::Moment;
use reframe_core::graphic::{Graphic, Hold, Node, NodeKind, Outline, Paint, Pin};
use reframe_core::keyframe::{Interpolation, KeyValue};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::text::TextContent;
use reframe_core::time::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_core::{Canvas, Operation, Project, Rgba, apply};

fn measure(text: &TextContent, scale: f64, wrap: f64) -> [f64; 2] {
    let size = text.size * scale;
    let fits = (wrap / (size * 0.5)).floor().max(1.0);
    let count = text.text.chars().count() as f64;
    let lines = (count / fits).ceil().max(1.0);
    [count.min(fits) * size * 0.5, lines * size * 1.2]
}

struct Bench {
    project: Project,
    clip: Id,
    time: Ticks,
}

impl Bench {
    fn new(canvas: [u32; 2], nodes: Vec<Node>) -> Bench {
        let canvas = Canvas::new(canvas[0], canvas[1], FrameRate::new(30, 1).unwrap());
        let mut project = Project::new("Hand", canvas).unwrap();
        let graphic = Graphic {
            nodes,
            ..Graphic::new(1000.0, 1000.0)
        };
        let add = Operation::AddClip {
            track: project.timeline.main.id,
            kind: ClipKind::Graphic(Box::new(graphic)),
            start: Ticks::ZERO,
            duration: Ticks(4 * TICKS_PER_SECOND),
            trim_in: Ticks::ZERO,
        };
        let clip = apply(&mut project, add).unwrap().created[0];
        Bench {
            project,
            clip,
            time: Ticks(TICKS_PER_SECOND),
        }
    }

    fn clip(&self) -> &Clip {
        self.project.timeline.clip(self.clip).unwrap()
    }

    fn with<T>(&self, f: impl FnOnce(&Arranger<'_>) -> T) -> T {
        let clip = self.clip();
        let silent = |_: &_, _| 0.0;
        let motions = clip.motions(self.time, &silent);
        let moment = Moment {
            keyframes: &clip.keyframes,
            time: self.time,
            motions: &motions,
        };
        let canvas = &self.project.canvas;
        let canvas = [canvas.width, canvas.height].map(f64::from);
        f(&Arranger::new(clip, canvas, moment, &measure).unwrap())
    }

    /// Applies what `f` gives as one step, and checks that one undo takes it back.
    fn edit(&mut self, f: impl FnOnce(&Arranger<'_>) -> Vec<Operation>) -> Vec<Id> {
        let ops = self.with(f);
        let before = self.project.clone();
        let applied = apply(&mut self.project, Operation::Batch { ops }).unwrap();
        let mut undone = self.project.clone();
        apply(&mut undone, applied.inverse).unwrap();
        assert_eq!(undone.timeline, before.timeline);
        applied.created
    }

    fn ids(&self) -> Vec<Id> {
        self.with(|arranger| arranger.spots.iter().map(|spot| spot.node.id).collect())
    }

    fn map(&self, id: Id) -> (Affine, [f64; 2]) {
        self.with(|arranger| {
            let spot = arranger.spot(id).unwrap();
            (spot.to_graphic, spot.size)
        })
    }

    fn corners(&self, id: Id) -> [[f64; 2]; 4] {
        let (map, [w, h]) = self.map(id);
        [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|corner| map.apply(corner))
    }

    fn area(&self, id: Id) -> Area {
        self.with(|arranger| arranger.spot(id).unwrap().area())
    }

    fn next(&self) -> Id {
        Id(self.project.next_id())
    }
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
}

fn same(a: [[f64; 2]; 4], b: [[f64; 2]; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| near(*a, b))
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Node {
    Node {
        fill: Some(Paint::solid(Rgba::WHITE)),
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(x, y, w, h)
    }
}

fn group(children: Vec<Node>) -> NodeKind {
    NodeKind::Group {
        combine: None,
        stack: None,
        clip: false,
        children,
    }
}

fn holds() -> impl Strategy<Value = Hold> {
    prop_oneof![
        Just(Hold::Start),
        Just(Hold::Center),
        Just(Hold::End),
        Just(Hold::Stretch),
        Just(Hold::Scale)
    ]
}

/// The sides and the corners.
fn handles() -> impl Strategy<Value = [i8; 2]> {
    let all = (-1..=1).flat_map(|x| (-1..=1).map(move |y| [x, y]));
    prop::sample::select(all.filter(|handle| *handle != [0, 0]).collect::<Vec<_>>())
}

fn canvases() -> impl Strategy<Value = [u32; 2]> {
    prop_oneof![Just([1000, 1000]), Just([1920, 1080]), Just([1080, 1920])]
}

prop_compose! {
    fn nodes()(
        x in 0.0..800.0, y in 0.0..800.0, w in 40.0..400.0, h in 40.0..400.0,
        turn in prop_oneof![Just(0.0), -170.0..170.0],
        scale in prop_oneof![Just(1.0), 0.5..2.0],
        pivot in (0.0..1.0, 0.0..1.0),
        pin in (holds(), holds()),
        text in any::<bool>(),
    ) -> Node {
        let mut node = rect(x, y, w, h);
        if text {
            node = Node::text(TextContent { size: 40.0, ..TextContent::new("Some words") });
            (node.x, node.y) = (x, y);
        }
        Node {
            rotation: turn, scale_x: scale, scale_y: scale,
            pivot_x: pivot.0, pivot_y: pivot.1,
            pin: Pin { x: pin.0, y: pin.1 },
            ..node
        }
    }
}

proptest! {
    #[test]
    fn moving_goes_as_far_as_the_pointer(
        canvas in canvases(), node in nodes(), by in (-300.0..300.0, -300.0..300.0), inner in any::<bool>(),
    ) {
        let node = match inner {
            true => Node { rotation: 30.0, scale_x: 1.5, scale_y: 0.8,
                           ..Node::new(group(vec![node])).at(100.0, 50.0, 600.0, 500.0) },
            false => node,
        };
        let mut bench = Bench::new(canvas, vec![node]);
        let id = *bench.ids().last().unwrap();
        let before = bench.corners(id);
        bench.edit(|arranger| arranger.move_by(&[id], [by.0, by.1]));
        let wanted = before.map(|p| [p[0] + by.0, p[1] + by.1]);
        prop_assert!(same(bench.corners(id), wanted), "{:?} {wanted:?}", bench.corners(id));
    }

    #[test]
    fn a_handle_leaves_the_opposite_side(
        canvas in canvases(), node in nodes(), handle in handles(),
        by in (-60.0..60.0, -60.0..60.0), uniform in any::<bool>(),
    ) {
        let mut bench = Bench::new(canvas, vec![node]);
        let id = bench.ids()[0];
        let part = handle.map(|side| (1.0 - f64::from(side)) / 2.0);
        let at = |bench: &Bench| {
            let (map, [w, h]) = bench.map(id);
            map.apply([part[0] * w, part[1] * h])
        };
        let before = at(&bench);
        bench.edit(|arranger| arranger.resize(id, handle, [by.0, by.1], uniform, false));
        prop_assert!(near(at(&bench), before), "{:?} {before:?}", at(&bench));
    }

    #[test]
    fn grouping_and_ungrouping_change_nothing_that_is_seen(
        canvas in canvases(), three in prop::collection::vec(nodes(), 3), turn in -90.0..90.0f64, zoom in 0.5..2.0f64,
    ) {
        let mut bench = Bench::new(canvas, three);
        let ids = bench.ids();
        let see = |bench: &Bench| -> Vec<_> { ids.iter().map(|id| bench.corners(*id)).collect() };
        let before = see(&bench);
        let fresh = bench.next();
        bench.edit(|arranger| arranger.group(&ids[..2], fresh));
        prop_assert_eq!(bench.ids().len(), 4);
        for (a, b) in before.iter().zip(see(&bench)) {
            prop_assert!(same(*a, b), "group: {a:?} {b:?}");
        }
        // The group can be turned and scaled before it is taken apart.
        bench.edit(|arranger| arranger.rotate(&[fresh], turn));
        bench.edit(|arranger| arranger.scale_all(&[fresh], zoom, [0.0, 0.0]));
        let before = see(&bench);
        bench.edit(|arranger| arranger.ungroup(&[fresh]).0);
        prop_assert_eq!(bench.ids().len(), 3);
        for (a, b) in before.iter().zip(see(&bench)) {
            prop_assert!(same(*a, b), "ungroup: {a:?} {b:?}");
        }
    }

    /// The group is as large as it was drawn, while the canvas is not: what stretches with one
    /// stretches otherwise with the other.
    #[test]
    fn taking_a_group_apart_changes_nothing_that_is_seen(
        canvas in canvases(), inner in prop::collection::vec(nodes(), 2), pin in (holds(), holds()),
        turn in -90.0..90.0f64, scale in 0.5..2.0f64, one in any::<bool>(),
    ) {
        let whole = Node {
            rotation: turn, scale_x: scale, scale_y: scale, pin: Pin { x: pin.0, y: pin.1 },
            ..Node::new(group(inner)).at(100.0, 50.0, 600.0, 500.0)
        };
        let mut bench = Bench::new(canvas, vec![whole]);
        let ids = bench.ids();
        let see = |bench: &Bench| [bench.corners(ids[1]), bench.corners(ids[2])];
        let before = see(&bench);
        bench.edit(|arranger| match one {
            true => arranger.move_to(ids[1], None, 1),
            false => arranger.ungroup(&[ids[0]]).0,
        });
        for (a, b) in before.iter().zip(see(&bench)) {
            prop_assert!(same(*a, b), "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_size_of_its_own_changes_nothing_that_is_seen(canvas in canvases(), node in nodes()) {
        let mut bench = Bench::new(canvas, vec![node]);
        let id = bench.ids()[0];
        let before = bench.corners(id);
        bench.edit(|arranger| arranger.keep_size(id));
        prop_assert!(same(bench.corners(id), before), "{before:?} {:?}", bench.corners(id));
    }

    #[test]
    fn a_new_pivot_moves_nothing(canvas in canvases(), node in nodes(), to in (0.0..1000.0, 0.0..1000.0)) {
        let mut bench = Bench::new(canvas, vec![node]);
        let id = bench.ids()[0];
        let before = bench.corners(id);
        bench.edit(|arranger| arranger.set_pivot(id, [to.0, to.1]));
        prop_assert!(same(bench.corners(id), before));
    }
}

#[test]
fn a_dragged_node_with_keys_gets_a_key_and_others_do_not() {
    let mut bench = Bench::new([1000, 1000], vec![rect(100.0, 100.0, 50.0, 50.0)]);
    let node = bench.ids()[0];
    let path = PropertyPath::Node {
        node,
        property: reframe_core::graphic::NodeProperty::Position,
    };
    bench.edit(|arranger| arranger.move_by(&[node], [10.0, 0.0]));
    assert!(bench.clip().keyframes.is_empty());
    let key = Operation::SetKeyframe {
        clip: bench.clip,
        path: path.clone(),
        time: Ticks::ZERO,
        value: KeyValue::Point {
            point: [110.0, 100.0],
        },
        interpolation: Interpolation::Linear,
    };
    apply(&mut bench.project, key).unwrap();
    bench.edit(|arranger| arranger.move_by(&[node], [0.0, 40.0]));
    let track = &bench.clip().keyframes[&path];
    assert_eq!(track.len(), 2);
    assert_eq!(
        track.keys()[0].value,
        KeyValue::Point {
            point: [110.0, 100.0]
        }
    );
    assert_eq!(bench.area(node).from, [110.0, 140.0]);
}

#[test]
fn lining_up_and_spreading() {
    let nodes = vec![
        rect(10.0, 0.0, 100.0, 20.0),
        rect(300.0, 100.0, 50.0, 20.0),
        rect(500.0, 50.0, 200.0, 20.0),
    ];
    let mut bench = Bench::new([1000, 1000], nodes);
    let ids = bench.ids();
    bench.edit(|arranger| arranger.distribute(&ids, Axis::Across));
    let x = |bench: &Bench, i: usize| bench.area(ids[i]).from[0];
    assert_eq!(
        [x(&bench, 0), x(&bench, 1), x(&bench, 2)],
        [10.0, 280.0, 500.0]
    );
    bench.edit(|arranger| arranger.align(&ids, Edge::Bottom));
    assert!(ids.iter().all(|id| bench.area(*id).to[1] == 120.0));
    bench.edit(|arranger| arranger.align(&ids[..1], Edge::Center));
    assert_eq!(
        bench.area(ids[0]).middle()[0],
        500.0,
        "one goes by the picture"
    );
    assert!(
        bench
            .with(|arranger| arranger.distribute(&ids[..2], Axis::Down))
            .is_empty()
    );
}

#[test]
fn nodes_go_up_and_down_without_passing_each_other() {
    let nodes = (0..5).map(|i| rect(f64::from(i), 0.0, 10.0, 10.0));
    let mut bench = Bench::new([1000, 1000], nodes.collect());
    let ids = bench.ids();
    let order = |bench: &Bench| -> Vec<usize> {
        let now = bench.ids();
        now.iter()
            .map(|id| ids.iter().position(|other| other == id).unwrap())
            .collect()
    };
    bench.edit(|arranger| arranger.raise(&[ids[0], ids[1]], 1));
    assert_eq!(order(&bench), [2, 0, 1, 3, 4]);
    bench.edit(|arranger| arranger.raise(&[ids[0], ids[2]], i32::MAX));
    assert_eq!(order(&bench), [1, 3, 4, 2, 0]);
    bench.edit(|arranger| arranger.raise(&[ids[4], ids[0]], i32::MIN));
    assert_eq!(order(&bench), [4, 0, 1, 3, 2]);
}

#[test]
fn the_pointer_finds_what_is_seen() {
    let line = Outline::new(Rgba::WHITE, 10.0);
    let frame = Node {
        fill: None,
        stroke: Some(line.clone()),
        ..rect(100.0, 100.0, 400.0, 400.0)
    };
    let path = NodeKind::Path {
        data: "M0 0 L100 100".into(),
        view: Some([100.0, 100.0]),
        rule: Default::default(),
    };
    let diagonal = Node {
        stroke: Some(line),
        ..Node::new(path).at(600.0, 0.0, 200.0, 200.0)
    };
    let locked = Node {
        locked: true,
        ..rect(0.0, 0.0, 1000.0, 1000.0)
    };
    let hidden = Node {
        hidden: true,
        ..rect(200.0, 200.0, 50.0, 50.0)
    };
    let inner = Node::new(group(vec![
        rect(0.0, 0.0, 50.0, 50.0),
        rect(60.0, 0.0, 50.0, 50.0),
    ]));
    let nodes = vec![
        locked,
        rect(150.0, 150.0, 100.0, 100.0),
        frame,
        hidden,
        diagonal,
        inner.at(700.0, 700.0, 110.0, 50.0),
    ];
    let bench = Bench::new([1000, 1000], nodes);
    let ids = bench.ids();
    let [_, below, frame, diagonal, whole, first, second] = ids[..] else {
        panic!("{ids:?}");
    };
    let pick = |at: [f64; 2], group| bench.with(|arranger| arranger.pick(at, group, 4.0));
    assert_eq!(
        pick([210.0, 210.0], None),
        Some(below),
        "through the empty frame"
    );
    assert_eq!(pick([102.0, 300.0], None), Some(frame), "on its line");
    assert_eq!(
        pick([400.0, 400.0], None),
        Some(frame),
        "nothing else is there"
    );
    assert_eq!(pick([700.0, 100.0], None), Some(diagonal));
    assert_eq!(pick([5.0, 5.0], None), None, "locked");
    assert_eq!(pick([710.0, 710.0], None), Some(whole));
    assert_eq!(pick([710.0, 710.0], Some(whole)), Some(first));
    assert_eq!(pick([770.0, 710.0], Some(whole)), Some(second));
    assert_eq!(
        pick([210.0, 210.0], Some(whole)),
        None,
        "outside of the group"
    );
    let area = Area {
        from: [0.0, 0.0],
        to: [160.0, 160.0],
    };
    assert_eq!(
        bench.with(|arranger| arranger.pick_area(area, None)),
        [below, frame]
    );
}

#[test]
fn dragging_catches_on_edges_middles_and_gaps() {
    let nodes = vec![
        rect(130.0, 100.0, 100.0, 100.0),
        rect(280.0, 100.0, 100.0, 100.0),
        rect(426.0, 103.0, 100.0, 100.0),
    ];
    let bench = Bench::new([1000, 1000], nodes);
    let id = bench.ids()[2];
    let all = [[true; 3]; 2];
    let area = bench.area(id);
    let (by, guides) = bench.with(|arranger| arranger.snap(area, all, &[id], 6.0));
    assert_eq!(by, [4.0, -3.0], "the gap of 50 again, and the row");
    assert_eq!(guides.len(), 3);
    assert_eq!(
        bench
            .with(|arranger| arranger.snap(area, all, &[id], 2.0))
            .0,
        [0.0, 0.0]
    );
    let centre = Area {
        from: [448.0, 446.0],
        to: [548.0, 546.0],
    };
    assert_eq!(
        bench
            .with(|arranger| arranger.snap(centre, all, &[id], 5.0))
            .0,
        [2.0, 4.0]
    );
    let edge = [[false, false, true], [false; 3]];
    let (by, _) = bench.with(|arranger| arranger.snap(centre, edge, &[id], 5.0));
    assert_eq!(by, [0.0, 0.0], "only the side that is dragged");
}

#[test]
fn copies_keep_their_motion_and_leave_the_original_alone() {
    let inner = Node::new(group(vec![rect(10.0, 10.0, 50.0, 50.0)])).at(200.0, 200.0, 100.0, 100.0);
    let mut bench = Bench::new([1920, 1080], vec![rect(0.0, 0.0, 20.0, 20.0), inner]);
    let [_, whole, child] = bench.ids()[..] else {
        panic!("three nodes");
    };
    let clip = bench.clip;
    let animation = |node| Animation {
        node: Some(node),
        ..Animation::new("fade", AnimationSlot::In, Ticks(1000))
    };
    let animations = vec![animation(whole), animation(child)];
    apply(
        &mut bench.project,
        Operation::AddAnimations { clip, animations },
    )
    .unwrap();
    let before = bench.corners(whole);
    let copied = bench.with(|arranger| arranger.copy(&[whole, child]));
    assert_eq!((copied.nodes.len(), copied.animations.len()), (1, 2));
    let fresh = bench.next();
    let made = bench.with(|arranger| arranger.paste(&copied, [20.0, 20.0], fresh).1);
    bench.edit(|arranger| arranger.paste(&copied, [20.0, 20.0], fresh).0);
    let [copy] = made[..] else {
        panic!("one copy");
    };
    assert_eq!(bench.corners(whole), before);
    let shifted = before.map(|p| [p[0] + 20.0, p[1] + 20.0]);
    assert!(same(bench.corners(copy), shifted));
    let moved: Vec<_> = bench.clip().animations.iter().map(|a| a.node).collect();
    assert_eq!(
        moved,
        [Some(whole), Some(child), Some(copy), Some(Id(copy.0 + 1))]
    );

    // One from inside of a group, pasted outside, stays where it is seen.
    let seen = bench.corners(child);
    let copied = bench.with(|arranger| arranger.copy(&[child]));
    let fresh = bench.next();
    let made = bench.with(|arranger| arranger.paste(&copied, [0.0, 0.0], fresh).1);
    bench.edit(|arranger| arranger.paste(&copied, [0.0, 0.0], fresh).0);
    assert!(same(bench.corners(made[0]), seen));
}

#[test]
fn a_look_goes_to_what_can_have_it() {
    let round = NodeKind::Rectangle { corner_radius: 9.0 };
    let mut from = rect(0.0, 0.0, 10.0, 10.0);
    (from.kind, from.opacity) = (round, 0.5);
    from.fill = Some(Paint::solid(Rgba::new(1, 2, 3, 255)));
    let words = Node::text(TextContent::new("Words"));
    let ellipse = Node::new(NodeKind::Ellipse {}).at(0.0, 0.0, 10.0, 10.0);
    let mut bench = Bench::new([1000, 1000], vec![from.clone(), words, ellipse]);
    let ids = bench.ids();
    let style = bench.with(|arranger| arranger.style(ids[0])).unwrap();
    bench.edit(|arranger| arranger.restyle(&ids[1..], &style));
    let ClipKind::Graphic(graphic) = &bench.clip().kind else {
        panic!("a graphic");
    };
    assert_eq!(graphic.nodes[2].fill, from.fill);
    assert_eq!(
        (graphic.nodes[1].opacity, graphic.nodes[2].opacity),
        (0.5, 0.5)
    );
    assert_eq!(graphic.nodes[1].fill, None);
    let NodeKind::Text { content, .. } = &graphic.nodes[1].kind else {
        panic!("a text");
    };
    assert_eq!(content.text, "Words");
}

#[test]
fn locked_nodes_stay() {
    let locked = Node {
        locked: true,
        ..Node::new(group(vec![rect(0.0, 0.0, 10.0, 10.0)])).at(0.0, 0.0, 10.0, 10.0)
    };
    let bench = Bench::new([1000, 1000], vec![locked]);
    let ids = bench.ids();
    bench.with(|arranger| {
        assert!(arranger.move_by(&ids, [5.0, 5.0]).is_empty());
        assert!(arranger.rotate(&ids, 5.0).is_empty());
        assert!(arranger.delete(&ids[1..]).is_empty(), "in a locked group");
        assert!(
            arranger
                .resize(ids[0], [1, 1], [5.0, 5.0], false, false)
                .is_empty()
        );
    });
}

/// A mark and a mask only work beside the node they belong to.
#[test]
fn marks_and_masks_go_where_their_node_goes() {
    use reframe_core::graphic::Matte;
    use reframe_core::graphic::hand::{Mark, MarkShape};
    let mut words = rect(100.0, 100.0, 200.0, 50.0);
    (words.id, words.matte) = (
        Id(1),
        Some(Matte {
            node: Id(2),
            by: Default::default(),
            invert: false,
        }),
    );
    let mut hole = rect(120.0, 100.0, 50.0, 50.0);
    hole.id = Id(2);
    let mark = Mark {
        on: Id(1),
        shape: MarkShape::Circle,
        words: None,
        gap: 4.0,
    };
    let mark = Node {
        stroke: Some(Outline::new(Rgba::WHITE, 4.0)),
        ..Node::new(NodeKind::Mark(mark))
    };
    let mut bench = Bench::new(
        [1000, 1000],
        vec![hole, words, mark, rect(0.0, 0.0, 9.0, 9.0)],
    );
    let ids = bench.ids();
    let word = ids[1];
    let whole = |bench: &Bench| {
        let ClipKind::Graphic(graphic) = &bench.clip().kind else {
            panic!("a graphic");
        };
        let (mut marks, mut masks) = (0, 0);
        graphic.visit(&mut |node| {
            marks += u32::from(matches!(node.kind, NodeKind::Mark(_)));
            masks += u32::from(node.matte.is_some());
        });
        (marks, masks)
    };
    let fresh = bench.next();
    bench.edit(|arranger| arranger.group(&[word], fresh));
    assert_eq!(whole(&bench), (1, 1));
    assert_eq!(
        bench.with(|arranger| arranger.spot(ids[2]).unwrap().parent),
        Some(fresh)
    );
    let copied = bench.with(|arranger| arranger.copy(&[word]));
    assert_eq!(copied.nodes.len(), 3);
    let next = bench.next();
    bench.edit(|arranger| arranger.paste(&copied, [0.0, 0.0], next).0);
    assert_eq!(whole(&bench), (2, 2));
    bench.edit(|arranger| arranger.ungroup(&[fresh]).0);
    assert_eq!(whole(&bench), (2, 2));
    // Dragging both moves the node once and the mark with it.
    let before = bench.area(word);
    bench.edit(|arranger| arranger.move_by(&[word, ids[2]], [10.0, 0.0]));
    assert!(near(
        bench.area(word).from,
        [before.from[0] + 10.0, before.from[1]]
    ));
    assert_eq!(bench.area(ids[2]), bench.area(word));
}

/// What the camera moves is dragged as it is seen, and keeps its depth in and out of groups.
#[test]
fn a_camera_does_not_get_in_the_way() {
    use reframe_core::camera::Camera;
    let mut far = rect(400.0, 300.0, 100.0, 80.0);
    (far.depth, far.rotation) = (0.5, 20.0);
    let mut bench = Bench::new([1000, 1000], vec![far, rect(500.0, 500.0, 60.0, 60.0)]);
    let ids = bench.ids();
    let clip = bench.clip().id;
    let camera = Camera {
        x: 80.0,
        y: -30.0,
        zoom: 2.0,
        rotation: 30.0,
    };
    let look = Operation::SetGraphicCamera { clip, camera };
    bench.edit(|_| vec![look.clone()]);
    let depth = |bench: &Bench, id: Id| {
        let ClipKind::Graphic(graphic) = &bench.clip().kind else {
            panic!("a graphic");
        };
        graphic.node(id).unwrap().depth
    };
    let before = bench.corners(ids[0]);
    bench.edit(|arranger| arranger.move_by(&ids, [30.0, 10.0]));
    let seen = before.map(|[x, y]| [x + 30.0, y + 10.0]);
    assert!(same(bench.corners(ids[0]), seen));
    let fresh = bench.next();
    bench.edit(|arranger| arranger.group(&[ids[0]], fresh));
    assert!(same(bench.corners(ids[0]), seen));
    assert_eq!([depth(&bench, fresh), depth(&bench, ids[0])], [0.5, 1.0]);
    let copied = bench.with(|arranger| arranger.copy(&[ids[0]]));
    let next = bench.next();
    let made = bench.with(|arranger| arranger.paste(&copied, [0.0, 0.0], next).1);
    bench.edit(|arranger| arranger.paste(&copied, [0.0, 0.0], next).0);
    assert!(same(bench.corners(made[0]), seen));
    assert_eq!(depth(&bench, made[0]), 0.5);
    bench.edit(|arranger| arranger.ungroup(&[fresh]).0);
    assert!(same(bench.corners(ids[0]), seen));
    assert_eq!(depth(&bench, ids[0]), 0.5);
}

/// What is on a screen is not where it lies, and only the device beside it shows it.
#[test]
fn a_device_keeps_what_is_on_its_screen() {
    use reframe_core::graphic::device::{Device, Screen};
    let mut shown = rect(100.0, 100.0, 200.0, 400.0);
    shown.id = Id(1);
    let device = Device {
        screen: Some(Screen::Node { node: Id(1) }),
        ..Device::default()
    };
    let device = Node::new(NodeKind::Device(Box::new(device))).at(500.0, 100.0, 300.0, 600.0);
    let mut bench = Bench::new([1000, 1000], vec![shown, device]);
    let ids = bench.ids();
    let on = |bench: &Bench| {
        let ClipKind::Graphic(graphic) = &bench.clip().kind else {
            panic!("a graphic");
        };
        let mut on = 0;
        graphic.visit(&mut |node| {
            if let NodeKind::Device(device) = &node.kind {
                on += usize::from(device.shown().is_some());
            }
        });
        on
    };
    let hit = |bench: &Bench, at| bench.with(|arranger| arranger.pick(at, None, 4.0));
    assert_eq!(hit(&bench, [650.0, 400.0]), Some(ids[1]));
    assert_eq!(hit(&bench, [200.0, 300.0]), None);
    let copied = bench.with(|arranger| arranger.copy(&[ids[1]]));
    assert_eq!(copied.nodes.len(), 2);
    let next = bench.next();
    bench.edit(|arranger| arranger.paste(&copied, [20.0, 20.0], next).0);
    assert_eq!(on(&bench), 2);
    let fresh = bench.next();
    bench.edit(|arranger| arranger.group(&[ids[1]], fresh));
    assert_eq!(on(&bench), 2);
    bench.edit(|arranger| arranger.ungroup(&[fresh]).0);
    assert_eq!(on(&bench), 2);
}
