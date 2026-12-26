//! Where the nodes of a graphic lie on a canvas at one moment.
//!
//! Text can only be measured with its font, so the caller passes in how. Everything else is
//! arithmetic on the project's data, the same for the player, the export and the editor.

use std::collections::BTreeMap;

use super::affine::Affine;
use super::{Direction, Fit, Graphic, Hold, Node, NodeKind, NodeProperty, Place, Stack, TextFit};
use crate::camera::{Camera, CameraParam, View};
use crate::keyframe::{KeyValue, KeyframeTrack};
use crate::motion::{Motion, Motions, Pieces};
use crate::project::Id;
use crate::property::PropertyPath;
use crate::text::TextContent;
use crate::time::Ticks;

/// The border of the canvas that players may cover, as a fraction of each side.
pub const SAFE_MARGIN: f64 = 0.05;
/// Text without a width breaks its lines at this part of its parent's width, like a text clip.
pub const TEXT_WRAP: f64 = 0.9;
/// Shrinking text stops at this part of its size.
const SMALLEST_TEXT: f64 = 0.05;

/// How big text is with its letters scaled by the first number and its lines broken at the second.
pub type Measure<'m> = &'m dyn Fn(&TextContent, f64, f64) -> [f64; 2];

/// The animated values of a clip at a time after its start.
#[derive(Clone, Copy)]
pub struct Moment<'a> {
    pub keyframes: &'a BTreeMap<PropertyPath, KeyframeTrack<KeyValue>>,
    pub time: Ticks,
    pub motions: &'a Motions<'a>,
}

impl Moment<'_> {
    pub fn value(&self, node: &Node, property: NodeProperty) -> Option<KeyValue> {
        let path = PropertyPath::Node {
            node: node.id,
            property,
        };
        self.keyframes
            .get(&path)
            .and_then(|track| track.sample(self.time))
            .or_else(|| node.base_value(property))
    }

    pub fn number(&self, node: &Node, property: NodeProperty) -> Option<f64> {
        self.value(node, property)?.number()
    }
}

/// A node with its place. Its box goes from zero to `size`; `local` maps that into the parent's.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed<'a> {
    pub node: &'a Node,
    pub size: [f64; 2],
    pub local: Affine,
    /// What the letters of a text are scaled by, from an animated size and from shrinking.
    pub text_scale: f64,
    /// Where the lines of a text break, in the units of its box.
    pub wrap: f64,
    /// What animations do to it. The place, size and turn are in `local` already.
    pub motion: Motion,
    /// Those that move the parts of a text.
    pub pieces: Vec<Pieces<'a>>,
    pub children: Vec<Placed<'a>>,
    /// Whether the camera has moved it. `local` has that already.
    pub filmed: bool,
}

impl Graphic {
    /// The graphic's box on `canvas`, in its own units, and how many canvas pixels one unit is.
    pub fn frame(&self, canvas: [f64; 2]) -> ([f64; 2], f64) {
        match self.fit {
            Fit::Own => ([self.width, self.height], 1.0),
            Fit::Canvas => {
                let scale = canvas[0].min(canvas[1]) / self.width.min(self.height);
                ([canvas[0] / scale, canvas[1] / scale], scale)
            }
        }
    }

    /// Every node that is not hidden, for a canvas of this size.
    pub fn layout<'a>(
        &'a self,
        canvas: [f64; 2],
        moment: Moment<'a>,
        measure: Measure<'_>,
    ) -> Vec<Placed<'a>> {
        let frame = self.frame(canvas).0;
        let mut placed = self.place(frame, moment, measure);
        let view = self.view(frame, moment, measure);
        if view != View::REST {
            for node in &mut placed {
                let depth = self.depth_of(node.node);
                if depth != 0.0 {
                    node.local = view.at(depth, frame).after(node.local);
                    node.filmed = true;
                }
            }
        }
        placed
    }

    /// A mark is as far away as what it lies on.
    pub(super) fn depth_of(&self, node: &Node) -> f64 {
        let on = match &node.kind {
            NodeKind::Mark(mark) => self.nodes.iter().find(|other| other.id == mark.on),
            _ => None,
        };
        on.unwrap_or(node).depth
    }

    /// Where the camera looks: where it was put, and where animations move it from there.
    pub(super) fn view(&self, frame: [f64; 2], moment: Moment<'_>, measure: Measure<'_>) -> View {
        let value = |param| {
            let track = moment.keyframes.get(&PropertyPath::Camera(param));
            let now = track.and_then(|track| track.sample(moment.time)?.number());
            now.unwrap_or_else(|| self.camera.get(param))
        };
        let own = View::of(Camera {
            x: value(CameraParam::X),
            y: value(CameraParam::Y),
            zoom: value(CameraParam::Zoom),
            rotation: value(CameraParam::Rotation),
        });
        // Animations of the nodes themselves would make the camera tremble.
        let rest = Motions::rest();
        let still = moment.motions.travels().then(|| {
            let moment = Moment {
                motions: &rest,
                ..moment
            };
            self.place(frame, moment, measure)
        });
        let onto = |id: Id| {
            let (top, node, place) = still.as_ref()?.iter().find_map(|top| {
                let (node, place) = find(top, id, Affine::IDENTITY)?;
                Some((top, node, place))
            })?;
            let [w, h] = node.size;
            let size = [
                (place.a * w).abs() + (place.c * h).abs(),
                (place.b * w).abs() + (place.d * h).abs(),
            ];
            let middle = place.apply([w / 2.0, h / 2.0]);
            Some(View::onto(middle, size, self.depth_of(top.node), frame))
        };
        own.then(moment.motions.camera(frame, &onto))
    }

    fn place<'a>(
        &'a self,
        frame: [f64; 2],
        moment: Moment<'a>,
        measure: Measure<'_>,
    ) -> Vec<Placed<'a>> {
        let room = Room {
            designed: Some([Some(self.width), Some(self.height)]),
            actual: frame,
            top: true,
            frame,
        };
        let mut nodes = place_all(&self.nodes, None, &room, moment, measure);
        put_marks(&mut nodes);
        nodes.into_iter().map(Loose::placed).collect()
    }
}

/// The node with this id in `placed`, and its place in the graphic.
fn find<'p, 'a>(
    placed: &'p Placed<'a>,
    id: Id,
    parent: Affine,
) -> Option<(&'p Placed<'a>, Affine)> {
    let place = parent.after(placed.local);
    if placed.node.id == id {
        return Some((placed, place));
    }
    let mut children = placed.children.iter();
    children.find_map(|child| find(child, id, place))
}

/// The parent as its child sees it.
struct Room {
    /// The size it was designed with, on the axes that have one. `None` inside a stack, where pins
    /// mean nothing.
    designed: Option<[Option<f64>; 2]>,
    actual: [f64; 2],
    top: bool,
    /// The whole graphic, which animations go by.
    frame: [f64; 2],
}

/// A node whose size is known and whose corner can still be moved.
struct Loose<'a> {
    corner: [f64; 2],
    shrink: f64,
    turn: Affine,
    /// How far animations have moved it. Its neighbours do not make room for that.
    offset: [f64; 2],
    placed: Placed<'a>,
}

impl<'a> Loose<'a> {
    fn size(&self) -> [f64; 2] {
        self.placed.size.map(|side| side * self.shrink)
    }

    fn placed(self) -> Placed<'a> {
        let [x, y] = [0, 1].map(|i| self.corner[i] + self.offset[i]);
        let local = Affine::translate(x, y)
            .after(Affine::scale(self.shrink, self.shrink))
            .after(self.turn);
        Placed {
            local,
            ..self.placed
        }
    }
}

/// Position and size on one axis in a parent that is `actual` instead of `designed` long.
fn hold(
    hold: Hold,
    at: f64,
    size: Option<f64>,
    designed: Option<f64>,
    actual: f64,
) -> (f64, Option<f64>) {
    let Some(designed) = designed else {
        return (at, size);
    };
    let extra = actual - designed;
    match hold {
        Hold::Start => (at, size),
        Hold::Center => (at + extra / 2.0, size),
        Hold::End => (at + extra, size),
        Hold::Stretch => (at, size.map(|s| (s + extra).max(0.0))),
        Hold::Scale => {
            let ratio = if designed > 0.0 {
                actual / designed
            } else {
                1.0
            };
            (at * ratio, size.map(|s| s * ratio))
        }
    }
}

/// The children of a group, or of the graphic, that are not hidden.
fn place_all<'a>(
    nodes: &'a [Node],
    group: Option<Id>,
    room: &Room,
    moment: Moment<'a>,
    measure: Measure<'_>,
) -> Vec<Loose<'a>> {
    // In a row, a picture that is still to be chosen leaves no hole.
    let row = room.designed.is_none();
    let empty = |node: &Node| matches!(node.kind, NodeKind::Image { asset: Id(0), .. });
    let shown = || {
        nodes
            .iter()
            .filter(|node| !node.hidden && !(row && empty(node)))
    };
    let count = shown().count();
    let children = shown().enumerate().map(|(index, node)| {
        let part = moment.motions.child(group, index, count);
        place(node, part, room, moment, measure)
    });
    children.collect()
}

/// `part` is what moves it as one of the children of its group.
fn place<'a>(
    node: &'a Node,
    part: Motion,
    room: &Room,
    moment: Moment<'a>,
    measure: Measure<'_>,
) -> Loose<'a> {
    let motion = part.then(moment.motions.of(Some(node.id)));
    let number = |property| moment.number(node, property);
    let point = match moment.value(node, NodeProperty::Position) {
        Some(KeyValue::Point { point }) => point,
        _ => [node.x, node.y],
    };
    let given = [number(NodeProperty::Width), number(NodeProperty::Height)];
    let pins = [node.pin.x, node.pin.y];
    let designed = room.designed.unwrap_or_default();
    let [(x, width), (y, height)] =
        [0, 1].map(|i| hold(pins[i], point[i], given[i], designed[i], room.actual[i]));

    let safe = node.safe && room.top;
    let free = room.actual.map(|side| side * (1.0 - 2.0 * SAFE_MARGIN));
    let mut wrap = width.unwrap_or(room.actual[0] * TEXT_WRAP);
    let (size, text_scale, children) = match &node.kind {
        NodeKind::Text { content, fit, .. } => {
            let mut width = width;
            if safe {
                wrap = wrap.min(free[0]);
                width = width.map(|w| w.min(free[0]));
            }
            let base = number(NodeProperty::TextSize).unwrap_or(content.size) / content.size;
            let scale = match (fit, height) {
                (TextFit::Shrink, Some(height)) => {
                    base * shrink_to_fit(|s| measure(content, base * s, wrap), [wrap, height])
                }
                _ => base,
            };
            let text = measure(content, scale, wrap);
            let high = match fit {
                TextFit::Grow => height.unwrap_or(0.0).max(text[1]),
                TextFit::Shrink => height.unwrap_or(text[1]),
            };
            ([width.unwrap_or(text[0]), high], scale, Vec::new())
        }
        NodeKind::Group {
            stack, children, ..
        } => {
            let inside = Room {
                designed: stack.is_none().then_some([node.width, node.height]),
                actual: [
                    width.unwrap_or(room.actual[0]),
                    height.unwrap_or(room.actual[1]),
                ],
                top: false,
                frame: room.frame,
            };
            let mut loose = place_all(children, Some(node.id), &inside, moment, measure);
            if let Some(stack) = stack {
                line_up(&mut loose, stack, [width, height]);
            }
            put_marks(&mut loose);
            let reach = |i: usize| {
                let ends = loose.iter().map(|child| child.corner[i] + child.size()[i]);
                ends.fold(0.0, f64::max)
            };
            let size = [
                width.unwrap_or_else(|| reach(0)),
                height.unwrap_or_else(|| reach(1)),
            ];
            let children = loose.into_iter().map(Loose::placed).collect();
            (size, 1.0, children)
        }
        _ => (
            [width.unwrap_or_default(), height.unwrap_or_default()],
            1.0,
            Vec::new(),
        ),
    };

    let mut corner = [x, y];
    if room.designed.is_some() {
        // Without a size of its own, the node grows away from where it is pinned.
        for i in 0..2 {
            if given[i].is_none() {
                corner[i] -= match pins[i] {
                    Hold::Center => size[i] / 2.0,
                    Hold::End => size[i],
                    Hold::Start | Hold::Stretch | Hold::Scale => 0.0,
                };
            }
        }
    }
    let mut shrink = 1.0f64;
    if safe {
        for i in 0..2 {
            if size[i] > 0.0 {
                shrink = shrink.min(free[i] / size[i]);
            }
        }
        for i in 0..2 {
            let (first, side) = (room.actual[i] * SAFE_MARGIN, size[i] * shrink);
            // Smaller about its middle, then moved inside.
            let middle = corner[i] + size[i] / 2.0;
            let last = (first + free[i] - side).max(first);
            corner[i] = (middle - side / 2.0).clamp(first, last);
        }
    }

    let pivot = [node.pivot_x * size[0], node.pivot_y * size[1]];
    let rotation = number(NodeProperty::Rotation).unwrap_or_default() + motion.rotation;
    let turn = Affine::rotate(rotation)
        .after(Affine::scale(
            number(NodeProperty::ScaleX).unwrap_or(1.0) * motion.scale,
            number(NodeProperty::ScaleY).unwrap_or(1.0) * motion.scale,
        ))
        .about(pivot);
    Loose {
        corner,
        shrink,
        turn,
        offset: motion.offset(room.frame),
        placed: Placed {
            node,
            size,
            local: Affine::IDENTITY,
            text_scale,
            wrap,
            motion,
            pieces: moment.motions.pieces(Some(node.id)),
            children,
            filmed: false,
        },
    }
}

/// Marks lie exactly on what they mark, wherever it is and however it turns.
fn put_marks(nodes: &mut [Loose<'_>]) {
    for index in 0..nodes.len() {
        let NodeKind::Mark(mark) = &nodes[index].placed.node.kind else {
            continue;
        };
        let marked = nodes.iter().find(|other| other.placed.node.id == mark.on);
        let Some(marked) = marked else {
            continue;
        };
        let (corner, shrink) = (marked.corner, marked.shrink);
        let (turn, offset, size) = (marked.turn, marked.offset, marked.placed.size);
        let text = (marked.placed.text_scale, marked.placed.wrap);
        let own = &mut nodes[index];
        // With these the words of the text can be found again.
        (own.placed.text_scale, own.placed.wrap) = text;
        (own.corner, own.shrink, own.turn, own.offset) = (corner, shrink, turn, offset);
        own.placed.size = size;
    }
}

/// The largest scale up to 1 at which the text fits the box.
pub fn shrink_to_fit(size_at: impl Fn(f64) -> [f64; 2], room: [f64; 2]) -> f64 {
    let fits = |scale: f64| {
        let size = size_at(scale);
        size[0] <= room[0] + 0.5 && size[1] <= room[1] + 0.5
    };
    if fits(1.0) {
        return 1.0;
    }
    let (mut low, mut high) = (SMALLEST_TEXT, 1.0);
    for _ in 0..10 {
        let middle = (low + high) / 2.0;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    // Not right at the size where a line breaks: rounding would break it at one scale only.
    low * 0.998
}

fn line_up(children: &mut [Loose<'_>], stack: &Stack, given: [Option<f64>; 2]) {
    let children: Vec<&mut Loose<'_>> = children
        .iter_mut()
        .filter(|child| !matches!(child.placed.node.kind, NodeKind::Mark(_)))
        .collect();
    let (along, across) = match stack.direction {
        Direction::Row => (0, 1),
        Direction::Column => (1, 0),
    };
    let widest = children.iter().map(|child| child.size()[across]);
    let room = given[across].unwrap_or_else(|| widest.fold(0.0, f64::max));
    let mut at = 0.0;
    for child in children {
        let size = child.size();
        let left = room - size[across];
        child.corner[along] += at;
        child.corner[across] += match stack.align {
            Place::Start => 0.0,
            Place::Center => left / 2.0,
            Place::End => left,
        };
        at += size[along] + stack.gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphic::{Pin, Place};

    /// Letters half as wide as high, lines broken between words.
    fn measure(content: &TextContent, scale: f64, wrap: f64) -> [f64; 2] {
        let size = content.size * scale;
        let (mut widest, mut line, mut lines) = (0.0f64, 0.0f64, 1.0);
        for word in content.text.split_whitespace() {
            let long = word.chars().count() as f64 * size / 2.0;
            let joined = if line > 0.0 {
                line + size / 2.0 + long
            } else {
                long
            };
            if joined > wrap && line > 0.0 {
                lines += 1.0;
                line = long;
            } else {
                line = joined;
            }
            widest = widest.max(line);
        }
        [widest, lines * size * 1.2]
    }

    fn at_rest() -> BTreeMap<PropertyPath, KeyframeTrack<KeyValue>> {
        BTreeMap::new()
    }

    /// The upright box of a top node on the canvas, in the graphic's units.
    fn boxes(graphic: &Graphic, canvas: [f64; 2]) -> Vec<[f64; 4]> {
        let keyframes = at_rest();
        let moment = Moment {
            keyframes: &keyframes,
            time: Ticks::ZERO,
            motions: &Motions::rest(),
        };
        let placed = graphic.layout(canvas, moment, &measure);
        placed.iter().map(span).collect()
    }

    fn span(placed: &Placed<'_>) -> [f64; 4] {
        let [x, y] = placed.local.apply([0.0, 0.0]);
        let [right, bottom] = placed.local.apply(placed.size);
        [x, y, right - x, bottom - y]
    }

    fn near(a: [f64; 4], b: [f64; 4]) {
        let same = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(same, "{a:?} != {b:?}");
    }

    fn rect() -> Node {
        Node::new(NodeKind::Rectangle { corner_radius: 0.0 })
    }

    fn pinned(node: Node, x: Hold, y: Hold) -> Node {
        Node {
            pin: Pin { x, y },
            ..node
        }
    }

    fn wide(nodes: Vec<Node>) -> Graphic {
        Graphic {
            nodes,
            ..Graphic::new(1920.0, 1080.0)
        }
    }

    #[test]
    fn at_the_design_shape_nodes_lie_where_they_were_put() {
        let all = [
            Hold::Start,
            Hold::Center,
            Hold::End,
            Hold::Stretch,
            Hold::Scale,
        ];
        let nodes = all.map(|h| pinned(rect().at(100.0, 50.0, 300.0, 200.0), h, h));
        for canvas in [[1920.0, 1080.0], [1280.0, 720.0], [3840.0, 2160.0]] {
            for found in boxes(&wide(nodes.to_vec()), canvas) {
                near(found, [100.0, 50.0, 300.0, 200.0]);
            }
        }
    }

    #[test]
    fn pins_hold_on_to_their_edges_in_another_shape() {
        let node = |x| pinned(rect().at(1500.0, 0.0, 300.0, 100.0), x, Hold::Start);
        let nodes = vec![
            node(Hold::Start),
            node(Hold::Center),
            node(Hold::End),
            node(Hold::Stretch),
            node(Hold::Scale),
        ];
        // The frame is 1080 wide instead of 1920: 840 less.
        let found = boxes(&wide(nodes), [1080.0, 1920.0]);
        near(found[0], [1500.0, 0.0, 300.0, 100.0]);
        near(found[1], [1080.0, 0.0, 300.0, 100.0]);
        near(found[2], [660.0, 0.0, 300.0, 100.0]);
        near(found[3], [1500.0, 0.0, 0.0, 100.0]);
        near(found[4], [843.75, 0.0, 168.75, 100.0]);
    }

    #[test]
    fn safe_text_stays_inside_the_safe_area_in_every_shape() {
        let text = |words: &str, size: f64| {
            let mut content = TextContent::new(words);
            content.size = size;
            Node {
                safe: true,
                ..Node::text(content)
            }
        };
        let long = "A title that is much too long for a phone held upright";
        let mut nodes = vec![
            text(long, 120.0).at(100.0, 440.0, 1720.0, 200.0),
            text("Unbreakable-and-very-long-word", 200.0).at(0.0, 0.0, 1920.0, 100.0),
        ];
        nodes.push(Node {
            x: 960.0,
            y: 1080.0,
            ..text(long, 90.0)
        });
        nodes.push(pinned(
            Node {
                x: 1920.0,
                y: 0.0,
                ..text("corner", 60.0)
            },
            Hold::End,
            Hold::Start,
        ));
        for canvas in [[1920.0, 1080.0], [1080.0, 1920.0], [1080.0, 1080.0]] {
            let graphic = wide(nodes.clone());
            let ([w, h], _) = graphic.frame(canvas);
            for [x, y, width, height] in boxes(&graphic, canvas) {
                let (dx, dy) = (w * SAFE_MARGIN - 1e-6, h * SAFE_MARGIN - 1e-6);
                assert!(x >= dx && y >= dy, "{x} {y} in {w}x{h}");
                assert!(x + width <= w - dx, "{x}+{width} in {w}x{h}");
                assert!(y + height <= h - dy, "{y}+{height} in {w}x{h}");
                assert!(width > 0.0 && height > 0.0);
            }
        }
    }

    #[test]
    fn text_without_a_width_grows_away_from_its_pin() {
        let mut content = TextContent::new("abcd");
        content.size = 100.0;
        let node = |x| {
            let node = Node {
                x: 960.0,
                ..Node::text(content.clone())
            };
            pinned(node, x, Hold::Start)
        };
        let nodes = vec![node(Hold::Start), node(Hold::Center), node(Hold::End)];
        let found = boxes(&wide(nodes), [1920.0, 1080.0]);
        near(found[0], [960.0, 0.0, 200.0, 120.0]);
        near(found[1], [860.0, 0.0, 200.0, 120.0]);
        near(found[2], [760.0, 0.0, 200.0, 120.0]);
    }

    #[test]
    fn text_shrinks_or_the_box_grows() {
        let mut content = TextContent::new("one two three four five six");
        content.size = 100.0;
        let text = |fit| {
            let content = Box::new(content.clone());
            let vertical = Place::Center;
            Node::new(NodeKind::Text {
                content,
                fit,
                vertical,
            })
            .at(0.0, 0.0, 400.0, 150.0)
        };
        let graphic = wide(vec![text(TextFit::Grow), text(TextFit::Shrink)]);
        let keyframes = at_rest();
        let moment = Moment {
            keyframes: &keyframes,
            time: Ticks::ZERO,
            motions: &Motions::rest(),
        };
        let placed = graphic.layout([1920.0, 1080.0], moment, &measure);
        assert_eq!(placed[0].text_scale, 1.0);
        assert!(placed[0].size[1] > 300.0, "{:?}", placed[0].size);
        assert_eq!(placed[1].size, [400.0, 150.0]);
        let scale = placed[1].text_scale;
        assert!((0.3..0.9).contains(&scale), "{scale}");
        assert!(measure(&content, scale, 400.0)[1] <= 150.5);
    }

    #[test]
    fn a_stack_lines_up_what_is_shown_and_hugs_it() {
        let hidden = Node {
            hidden: true,
            ..rect().at(0.0, 0.0, 500.0, 500.0)
        };
        let shifted = rect().at(0.0, 5.0, 100.0, 20.0);
        let children = vec![rect().at(0.0, 0.0, 50.0, 40.0), hidden, shifted];
        let stack = Stack {
            direction: Direction::Row,
            gap: 10.0,
            align: Place::End,
        };
        let group = Node::new(NodeKind::Group {
            combine: None,
            stack: Some(stack),
            clip: false,
            children,
        });
        let graphic = wide(vec![pinned(group, Hold::Start, Hold::Start)]);
        let keyframes = at_rest();
        let moment = Moment {
            keyframes: &keyframes,
            time: Ticks::ZERO,
            motions: &Motions::rest(),
        };
        let placed = graphic.layout([1920.0, 1080.0], moment, &measure);
        near(span(&placed[0].children[0]), [0.0, 0.0, 50.0, 40.0]);
        near(span(&placed[0].children[1]), [60.0, 25.0, 100.0, 20.0]);
        assert_eq!(placed[0].size, [160.0, 45.0]);
    }

    #[test]
    fn a_group_passes_its_new_size_on() {
        let bar = pinned(
            rect().at(10.0, 0.0, 1880.0, 5.0),
            Hold::Stretch,
            Hold::Start,
        );
        let group = Node::group(vec![bar]).at(0.0, 0.0, 1900.0, 100.0);
        let graphic = wide(vec![pinned(group, Hold::Stretch, Hold::Start)]);
        let keyframes = at_rest();
        let moment = Moment {
            keyframes: &keyframes,
            time: Ticks::ZERO,
            motions: &Motions::rest(),
        };
        let placed = graphic.layout([1080.0, 1920.0], moment, &measure);
        assert_eq!(placed[0].size, [1060.0, 100.0]);
        near(span(&placed[0].children[0]), [10.0, 0.0, 1040.0, 5.0]);
    }

    #[test]
    fn keyframes_move_a_node_and_the_pivot_stays() {
        let mut node = rect().at(0.0, 0.0, 100.0, 100.0);
        node.id = Id(7);
        let path = |property| PropertyPath::Node {
            node: Id(7),
            property,
        };
        let key = |time, value| crate::keyframe::Keyframe {
            time: Ticks(time),
            value,
            interpolation: crate::keyframe::Interpolation::Linear,
        };
        let points = [[0.0, 0.0], [200.0, 100.0]].map(|point| KeyValue::Point { point });
        let position = vec![key(0, points[0]), key(10, points[1])];
        let turn = vec![key(0, 0.0.into()), key(10, 360.0.into())];
        let keyframes = BTreeMap::from([
            (
                path(NodeProperty::Position),
                KeyframeTrack::new(position).unwrap(),
            ),
            (
                path(NodeProperty::Rotation),
                KeyframeTrack::new(turn).unwrap(),
            ),
        ]);
        let graphic = wide(vec![node]);
        let moment = Moment {
            keyframes: &keyframes,
            time: Ticks(5),
            motions: &Motions::rest(),
        };
        let placed = graphic.layout([1920.0, 1080.0], moment, &measure);
        let middle = placed[0].local.apply([50.0, 50.0]);
        assert!((middle[0] - 150.0).abs() < 1e-9 && (middle[1] - 100.0).abs() < 1e-9);
        let corner = placed[0].local.apply([0.0, 0.0]);
        assert!((corner[0] - 200.0).abs() < 1e-9, "{corner:?}");
    }

    #[test]
    fn a_graphic_of_its_own_shape_ignores_the_canvas() {
        let graphic = Graphic {
            fit: Fit::Own,
            ..wide(Vec::new())
        };
        assert_eq!(graphic.frame([1080.0, 1920.0]), ([1920.0, 1080.0], 1.0));
    }
}
