//! Drawing new nodes.

use reframe_core::clip::ClipKind;
use reframe_core::color::Role;
use reframe_core::graphic::arrange::Copied;
use reframe_core::graphic::path::Path;
use reframe_core::graphic::{Cap, Graphic, Join, Node, NodeKind, Outline, Paint};
use reframe_core::text::{Align, TextContent};
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::{Id, Operation, Rgba, Ticks};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

/// How long a graphic is that begins with a drawing.
const LENGTH: Ticks = Ticks(5 * TICKS_PER_SECOND);
/// What a click without a drag draws, as a part of the shorter side.
const USUAL: f64 = 0.25;
const MAX_POINTS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Rectangle,
    Ellipse,
    Triangle,
    Star,
    Line,
    Arrow,
    Text,
    Image,
}

impl Tool {
    pub fn parse(name: &str) -> Option<Tool> {
        Some(match name {
            "rectangle" => Tool::Rectangle,
            "ellipse" => Tool::Ellipse,
            "triangle" => Tool::Triangle,
            "star" => Tool::Star,
            "line" => Tool::Line,
            "arrow" => Tool::Arrow,
            "text" => Tool::Text,
            "image" => Tool::Image,
            _ => return None,
        })
    }
}

/// A corner of a drawn path, with where its curves are pulled to. In canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PenPoint {
    pub at: [f64; 2],
    /// Towards the corner before it; a straight line without.
    #[serde(default)]
    pub before: Option<[f64; 2]>,
    #[serde(default)]
    pub after: Option<[f64; 2]>,
}

/// Pictures of another project cannot be shown here.
pub(super) fn without_pictures(copied: &mut Copied) {
    fn clear(node: &mut Node) {
        if let NodeKind::Image { asset, .. } = &mut node.kind {
            *asset = Id(0);
            // Its LUT is a file of that project, too.
            if let Some(photo) = &mut node.photo {
                photo.lut = None;
            }
        }
        if let NodeKind::Group { children, .. } = &mut node.kind {
            children.iter_mut().for_each(clear);
        }
    }
    copied.nodes.iter_mut().for_each(clear);
}

fn data_of(points: &[[f64; 2]], closed: bool) -> String {
    let mut data = String::new();
    for (i, [x, y]) in points.iter().enumerate() {
        data += &format!("{}{x:.2} {y:.2} ", if i == 0 { "M" } else { "L" });
    }
    if closed {
        data.push('Z');
    }
    data
}

/// A path as a node, with its box around it.
fn path_node(data: &str) -> Result<Node> {
    let path = Path::parse(data).map_err(|e| AppError::invalid(e.to_string()))?;
    let bounds = path.bounds();
    let bounds = bounds.ok_or_else(|| AppError::invalid("the path has no points"))?;
    let [w, h] = [bounds.width, bounds.height].map(|side| side.max(1.0));
    // Moved so that it begins at zero.
    let shift = |p: [f64; 2]| format!("{:.2} {:.2}", p[0] - bounds.x, p[1] - bounds.y);
    let mut own = String::new();
    for seg in path.segments() {
        use reframe_core::graphic::path::Seg;
        own += &match *seg {
            Seg::MoveTo(p) => format!("M{} ", shift(p)),
            Seg::LineTo(p) => format!("L{} ", shift(p)),
            Seg::QuadTo(c, p) => format!("Q{} {} ", shift(c), shift(p)),
            Seg::CubicTo(a, b, p) => format!("C{} {} {} ", shift(a), shift(b), shift(p)),
            Seg::Close => "Z ".to_owned(),
        };
    }
    let kind = NodeKind::Path {
        data: own.trim_end().to_owned(),
        view: Some([w, h]),
        rule: Default::default(),
    };
    Ok(Node::new(kind).at(bounds.x, bounds.y, w, h))
}

impl EditorState {
    pub(super) fn ink(&self) -> Rgba {
        let brand = self.project().brand.as_ref();
        brand.map_or(Rgba::WHITE, |brand| {
            brand.colors.get(Role::Accent).with_role(Role::Accent)
        })
    }

    /// The open graphic, or a new one as large as the canvas.
    fn graphic_to_draw_in(&mut self) -> Result<()> {
        if self.drawing.clip.is_some() {
            return Ok(());
        }
        if let Some(clip) = self.clip_of_open_still() {
            return self.open_graphic(Some(clip)).map(drop);
        }
        let canvas = &self.project().canvas;
        let graphic = Graphic::new(f64::from(canvas.width), f64::from(canvas.height));
        let start = self.playhead;
        let (track, mut ops) = self.overlay_for(start, LENGTH, None);
        ops.push(Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(graphic)),
            start,
            duration: LENGTH,
            trim_in: Ticks::ZERO,
        });
        self.follow_new(&mut ops, start);
        let made = self.batch(ops)?;
        self.selecting(made);
        self.open_graphic(None)?;
        Ok(())
    }

    fn drawn(&mut self, make: impl FnOnce(&mut EditorState) -> Result<Outcome>) -> Result<Outcome> {
        let own = !self.gesture_active();
        if own {
            self.begin_gesture();
        }
        let done = self.graphic_to_draw_in().and_then(|()| make(self));
        if own {
            self.end_gesture();
        }
        done
    }

    /// Draws something from one corner to the other, in canvas pixels. A click draws it in its usual
    /// size about that point. With `uniform` both sides are alike and lines go in steps of 45
    /// degrees.
    pub fn draw_node(
        &mut self,
        tool: Tool,
        from: [f64; 2],
        to: [f64; 2],
        uniform: bool,
        picture: Option<Id>,
    ) -> Result<Outcome> {
        if tool == Tool::Image && picture.is_none() {
            return Err(AppError::invalid("choose a picture first"));
        }
        self.drawn(|state| {
            let ink = state.ink();
            let node = state.arranger(|arranger, map| {
                let back = map.inverse()?;
                let [mut from, mut to] = [from, to].map(|p| back.apply(p));
                let short = arranger.frame[0].min(arranger.frame[1]);
                // How near is a click is up to who knows how closely the picture is looked at.
                let click = from == to;
                let line = matches!(tool, Tool::Line | Tool::Arrow);
                if click {
                    let half = short * USUAL / 2.0;
                    let down = if line { 0.0 } else { half };
                    let at = from;
                    from = [at[0] - half, at[1] - down];
                    to = [at[0] + half, at[1] + down];
                }
                let by = [to[0] - from[0], to[1] - from[1]];
                if uniform && line {
                    let length = by[0].hypot(by[1]);
                    let step = std::f64::consts::FRAC_PI_4;
                    let angle = (by[1].atan2(by[0]) / step).round() * step;
                    to = [
                        from[0] + length * angle.cos(),
                        from[1] + length * angle.sin(),
                    ];
                } else if uniform {
                    let side = by[0].abs().max(by[1].abs());
                    to = [0, 1].map(|i| from[i] + side.copysign(by[i]));
                }
                Some(new_node(tool, from, to, click, short, ink, picture))
            })?;
            let node =
                node.ok_or_else(|| AppError::state("the graphic is too small to draw on"))??;
            state.add_drawn(node)
        })
    }

    /// Draws a path through points.
    pub fn draw_path(&mut self, points: &[PenPoint], closed: bool) -> Result<Outcome> {
        if points.len() < 2 || points.len() > MAX_POINTS {
            return Err(AppError::invalid(format!(
                "a path has 2 to {MAX_POINTS} points"
            )));
        }
        self.drawn(|state| {
            let ink = state.ink();
            let node = state.arranger(|arranger, map| {
                let back = map.inverse()?;
                let show = |p: [f64; 2]| {
                    let [x, y] = back.apply(p);
                    format!("{x:.2} {y:.2}")
                };
                let mut data = format!("M{} ", show(points[0].at));
                let count = points.len();
                let sides = if closed { count } else { count - 1 };
                for i in 0..sides {
                    let (a, b) = (points[i], points[(i + 1) % count]);
                    data += &match (a.after, b.before) {
                        (None, None) => format!("L{} ", show(b.at)),
                        (after, before) => format!(
                            "C{} {} {} ",
                            show(after.unwrap_or(a.at)),
                            show(before.unwrap_or(b.at)),
                            show(b.at)
                        ),
                    };
                }
                if closed {
                    data.push('Z');
                }
                let width = line_width(arranger.frame[0].min(arranger.frame[1]));
                Some(path_node(&data).map(|node| Node {
                    name: "Path".into(),
                    fill: closed.then(|| Paint::solid(ink)),
                    stroke: (!closed).then(|| rounded(ink, width)),
                    ..node
                }))
            })?;
            let node =
                node.ok_or_else(|| AppError::state("the graphic is too small to draw on"))??;
            state.add_drawn(node)
        })
    }

    /// An empty painting as large as the graphic, selected.
    pub(super) fn add_painting(&mut self) -> Result<Outcome> {
        self.drawn(|state| {
            let [w, h] = state.arranger(|arranger, _| arranger.frame)?;
            state.add_drawn(Node {
                name: "Painting".into(),
                ..Node::new(NodeKind::Painting {
                    strokes: Vec::new(),
                })
                .at(0.0, 0.0, w, h)
            })
        })
    }

    /// Puts a drawing into the open graphic: in its middle, and not larger than it.
    pub(crate) fn put_drawing(&mut self, drawing: Graphic) -> Result<Outcome> {
        let Graphic {
            nodes,
            width,
            height,
            ..
        } = drawing;
        let [w, h] = self.arranger(|arranger, _| arranger.frame)?;
        let scale = (w / width).min(h / height).min(1.0);
        let (x, y) = ((w - width) / 2.0, (h - height) / 2.0);
        let node = Node {
            name: "SVG".into(),
            scale_x: scale,
            scale_y: scale,
            ..Node::new(NodeKind::Group {
                stack: None,
                clip: false,
                combine: None,
                children: nodes,
            })
            .at(x, y, width, height)
        };
        self.add_drawn(node)
    }

    fn add_drawn(&mut self, node: Node) -> Result<Outcome> {
        let copied = Copied {
            nodes: vec![node],
            animations: Vec::new(),
            keyframes: Default::default(),
        };
        self.put_nodes(&copied, [0.0, 0.0])
    }
}

fn line_width(short: f64) -> f64 {
    (short * 0.008).round().max(2.0)
}

fn rounded(ink: Rgba, width: f64) -> Outline {
    Outline {
        cap: Cap::Round,
        join: Join::Round,
        ..Outline::new(ink, width)
    }
}

fn new_node(
    tool: Tool,
    from: [f64; 2],
    to: [f64; 2],
    click: bool,
    short: f64,
    ink: Rgba,
    picture: Option<Id>,
) -> Result<Node> {
    let [x, y] = [0, 1].map(|i| from[i].min(to[i]));
    let [w, h] = [0, 1].map(|i| (to[i] - from[i]).abs().max(1.0));
    let width = line_width(short);
    let shape = |name: &str, kind| Node {
        name: name.into(),
        fill: Some(Paint::solid(ink)),
        ..Node::new(kind).at(x, y, w, h)
    };
    Ok(match tool {
        Tool::Rectangle => shape("Rectangle", NodeKind::Rectangle { corner_radius: 0.0 }),
        Tool::Ellipse => shape("Ellipse", NodeKind::Ellipse {}),
        Tool::Triangle => shape(
            "Triangle",
            NodeKind::Polygon {
                points: 3,
                inner_ratio: None,
            },
        ),
        Tool::Star => shape(
            "Star",
            NodeKind::Polygon {
                points: 5,
                inner_ratio: Some(0.45),
            },
        ),
        Tool::Line => Node {
            name: "Line".into(),
            stroke: Some(rounded(ink, width)),
            ..path_node(&data_of(&[from, to], false))?
        },
        Tool::Arrow => {
            let angle = (to[1] - from[1]).atan2(to[0] - from[0]);
            let long = (to[0] - from[0]).hypot(to[1] - from[1]);
            let head = (width * 5.0).min(long / 2.0);
            let wing = |turn: f64| {
                let angle = angle + std::f64::consts::PI + turn;
                [to[0] + head * angle.cos(), to[1] + head * angle.sin()]
            };
            let data = data_of(&[from, to], false) + &data_of(&[wing(0.6), to, wing(-0.6)], false);
            Node {
                name: "Arrow".into(),
                stroke: Some(rounded(ink, width)),
                ..path_node(&data)?
            }
        }
        Tool::Text => {
            let mut content = TextContent::new("Text");
            content.size = (short * 0.08).round().max(8.0);
            content.color = Rgba::WHITE;
            let mut node = Node::text(content);
            node.name = "Text".into();
            if click {
                (node.x, node.y) = (x + w / 2.0, y + h / 2.0);
            } else {
                if let NodeKind::Text { content, .. } = &mut node.kind {
                    content.align = Align::Left;
                }
                (node.x, node.y, node.width) = (x, y, Some(w));
                node.pin.y = reframe_core::graphic::Hold::Start;
            }
            node
        }
        Tool::Image => Node {
            name: "Picture".into(),
            ..Node::new(NodeKind::Image {
                asset: picture.unwrap_or(Id(0)),
                fit: Default::default(),
                corner_radius: 0.0,
            })
            .at(x, y, w, h)
        },
    })
}
