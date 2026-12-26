//! The properties of a node as rows for the inspector, and what a new value in one of them changes.
//! A path is where the value is in the project file, with dots; a few stand for more than one field.

use reframe_core::clip::Clip;
use reframe_core::graphic::combine::Combine;
use reframe_core::graphic::device::{Device, DeviceModel};
use reframe_core::graphic::{Node, NodeKind, NodeProperty as P, Paint, Stop};
use reframe_core::keyframe::{Interpolation, KeyValue};
use reframe_core::property::PropertyPath;
use reframe_core::text::{Shadow, Span, TextContent};
use reframe_core::visual::BlendMode;
use reframe_core::{AssetKind, Id, Operation, Project, Rgba, Ticks};
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::schema::{PropertyJson, SectionJson};
use crate::state::EditorState;

const NONE: &str = "none";
const PAINTS: [&str; 4] = [NONE, "solid", "linear", "radial"];
const TEXT_PAINTS: [&str; 3] = ["solid", "linear", "radial"];
const NO_PICTURE: &str = "No picture";

struct Row {
    path: String,
    label: &'static str,
    kind: &'static str,
    value: Value,
    default: Value,
    range: Option<(f64, f64, f64)>,
    unit: Option<&'static str>,
    options: Vec<String>,
    property: Option<P>,
}

fn row(path: &str, label: &'static str, kind: &'static str, value: impl Into<Value>) -> Row {
    let value = value.into();
    Row {
        path: path.to_owned(),
        label,
        kind,
        default: value.clone(),
        value,
        range: None,
        unit: None,
        options: Vec::new(),
        property: None,
    }
}

impl Row {
    fn by(self, property: P) -> Row {
        Row {
            property: Some(property),
            ..self
        }
    }

    fn unit(self, unit: &'static str) -> Row {
        Row {
            unit: Some(unit),
            ..self
        }
    }

    fn or(self, default: impl Into<Value>) -> Row {
        Row {
            default: default.into(),
            ..self
        }
    }
}

fn num(path: &str, label: &'static str, value: f64, range: (f64, f64, f64)) -> Row {
    Row {
        range: Some(range),
        ..row(path, label, "number", value)
    }
}

fn choice<S: ToString>(
    path: &str,
    label: &'static str,
    value: impl ToString,
    options: impl IntoIterator<Item = S>,
) -> Row {
    Row {
        options: options
            .into_iter()
            .map(|option| option.to_string())
            .collect(),
        ..row(path, label, "choice", value.to_string())
    }
}

fn color(path: &str, label: &'static str, value: Rgba) -> Row {
    row(path, label, "color", value.to_string())
}

/// How it is called in the project file.
fn named(value: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value.as_str().unwrap_or_default().to_owned()
}

fn paint_kind(paint: Option<&Paint>) -> &'static str {
    match paint {
        None => NONE,
        Some(Paint::Solid { .. }) => "solid",
        Some(Paint::Linear { .. }) => "linear",
        Some(Paint::Radial { .. }) => "radial",
    }
}

/// The first and the last colour.
fn ends(paint: &Paint) -> [Rgba; 2] {
    match paint {
        Paint::Solid { color } => [*color; 2],
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
            let first = stops.first().map_or(Rgba::WHITE, |stop| stop.color);
            [first, stops.last().map_or(first, |stop| stop.color)]
        }
    }
}

fn angle(from: [f64; 2], to: [f64; 2]) -> f64 {
    let degrees = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
    (degrees * 10.0).round() / 10.0
}

fn along(degrees: f64) -> ([f64; 2], [f64; 2]) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    // To the edge of the box in every direction.
    let reach = 0.5 / cos.abs().max(sin.abs());
    let by = [cos * reach, sin * reach];
    ([0.5 - by[0], 0.5 - by[1]], [0.5 + by[0], 0.5 + by[1]])
}

fn with_kind(paint: Option<&Paint>, kind: &str) -> Option<Paint> {
    let [first, last] = paint.map_or([Rgba::WHITE; 2], ends);
    let last = match first == last {
        // Two colours that are alike would show no gradient.
        true => Rgba {
            r: first.r / 3,
            g: first.g / 3,
            b: first.b / 3,
            role: None,
            ..first
        },
        false => last,
    };
    let stops = || {
        let stop = |at, color| Stop { at, color };
        vec![stop(0.0, first), stop(1.0, last)]
    };
    match kind {
        "solid" => Some(Paint::Solid { color: first }),
        "linear" => {
            let (from, to) = along(90.0);
            Some(Paint::Linear {
                from,
                to,
                stops: stops(),
            })
        }
        "radial" => Some(Paint::Radial {
            center: [0.5, 0.5],
            radius: 0.5,
            stops: stops(),
        }),
        _ => None,
    }
}

fn with_end(paint: &Paint, last: bool, color: Rgba) -> Paint {
    let mut paint = paint.clone();
    match &mut paint {
        Paint::Solid { color: own } => *own = color,
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
            let stop = if last {
                stops.last_mut()
            } else {
                stops.first_mut()
            };
            if let Some(stop) = stop {
                stop.color = color;
            }
        }
    }
    paint
}

/// The rows of a paint at `path`; `by` animates a plain colour.
fn paint_rows(path: &str, kinds: &[&str], paint: Option<&Paint>, by: Option<P>) -> Vec<Row> {
    let at = |field: &str| format!("{path}.{field}");
    let mut rows = vec![choice(&at("kind"), "Kind", paint_kind(paint), kinds)];
    let Some(paint) = paint else {
        return rows;
    };
    let [first, last] = ends(paint);
    let mut plain = color(&at("color"), "Colour", first);
    if matches!(paint, Paint::Solid { .. }) {
        plain.property = by;
        rows.push(plain);
        return rows;
    }
    rows.push(plain);
    rows.push(color(&at("color2"), "Second colour", last));
    if let Paint::Linear { from, to, .. } = paint {
        let row = num(
            &at("angle"),
            "Direction",
            angle(*from, *to),
            (-180.0, 180.0, 1.0),
        );
        rows.push(row.unit("°").or(90.0));
    }
    rows
}

const LONG: (f64, f64, f64) = (-32_000.0, 32_000.0, 1.0);
const SIDE: (f64, f64, f64) = (1.0, 32_000.0, 1.0);
const PART: (f64, f64, f64) = (0.0, 1.0, 0.01);

fn shadow_rows(path: &str, shadow: Option<&Shadow>) -> Vec<Row> {
    let at = |field: &str| format!("{path}.{field}");
    let mut rows = vec![row(&at("on"), "Shadow", "bool", shadow.is_some()).or(false)];
    if let Some(shadow) = shadow {
        rows.push(color(&at("color"), "Colour", shadow.color));
        rows.push(num(&at("dx"), "Across", shadow.dx, (-500.0, 500.0, 1.0)));
        rows.push(num(&at("dy"), "Down", shadow.dy, (-500.0, 500.0, 1.0)));
        rows.push(num(&at("blur"), "Softness", shadow.blur, (0.0, 200.0, 1.0)));
    }
    rows
}

fn text_rows(content: &TextContent, node: &Node) -> Vec<(&'static str, &'static str, Vec<Row>)> {
    let at = |field: &str| format!("kind.content.{field}");
    let NodeKind::Text { fit, vertical, .. } = &node.kind else {
        return Vec::new();
    };
    let weights = (1..=9).map(|weight| weight * 100);
    let mut words = vec![
        row(&at("text"), "Text", "text", content.text.as_str()),
        row(
            &at("font_family"),
            "Font",
            "font",
            content.font_family.as_str(),
        )
        .or("sans-serif"),
        num(&at("size"), "Size", content.size, (1.0, 2_000.0, 1.0)).by(P::TextSize),
        choice(&at("weight"), "Weight", content.weight, weights),
        choice(
            &at("role"),
            "Brand style",
            content.role.map_or(NONE.into(), |r| named(&r)),
            [NONE, "heading", "body"],
        ),
        row(&at("italic"), "Italic", "bool", content.italic).or(false),
        row(&at("underline"), "Underline", "bool", content.underline).or(false),
        choice(
            &at("align"),
            "Alignment",
            named(&content.align),
            ["left", "center", "right"],
        ),
        num(
            &at("letter_spacing"),
            "Letter spacing",
            content.letter_spacing,
            (-50.0, 200.0, 0.5),
        ),
        num(
            &at("line_spacing"),
            "Line height",
            content.line_spacing,
            (0.3, 4.0, 0.05),
        ),
        row(
            &at("balance"),
            "Lines of like length",
            "bool",
            content.balance,
        )
        .or(false),
        choice(
            "kind.fit",
            "When it is too long",
            named(fit),
            ["grow", "shrink"],
        ),
        choice(
            "kind.vertical",
            "In its box",
            named(vertical),
            ["start", "center", "end"],
        ),
    ];
    let mut paint = vec![];
    if let Some(fill) = &content.fill {
        paint.extend(paint_rows(&at("fill"), &TEXT_PAINTS, Some(fill), None));
    } else {
        paint.push(choice(&at("fill.kind"), "Kind", "solid", TEXT_PAINTS));
        paint.push(color(&at("color"), "Colour", content.color).by(P::TextColor));
    }
    let outline = content.stroke;
    let mut line = vec![row(&at("stroke.on"), "Outline", "bool", outline.is_some()).or(false)];
    if let Some(outline) = outline {
        line.push(color(&at("stroke.color"), "Colour", outline.color));
        line.push(num(
            &at("stroke.width"),
            "Width",
            outline.width,
            (0.0, 200.0, 0.5),
        ));
        let second = content.outlines.first();
        line.push(
            row(
                &at("outlines.on"),
                "Second outline",
                "bool",
                second.is_some(),
            )
            .or(false),
        );
        if let Some(second) = second {
            line.push(color(&at("outlines.color"), "Second colour", second.color));
            line.push(num(
                &at("outlines.width"),
                "Second width",
                second.width,
                (0.0, 200.0, 0.5),
            ));
        }
    }
    words.push(
        row(
            &at("background.on"),
            "Box behind",
            "bool",
            content.background.is_some(),
        )
        .or(false),
    );
    if let Some(back) = &content.background {
        words.push(color(&at("background.color"), "Box colour", back.color));
        words.push(num(
            &at("background.padding"),
            "Box margin",
            back.padding,
            (0.0, 500.0, 1.0),
        ));
        words.push(num(
            &at("background.corner_radius"),
            "Box corners",
            back.corner_radius,
            (0.0, 500.0, 1.0),
        ));
    }
    vec![
        ("text", "Text", words),
        ("fill", "Colour", paint),
        ("line", "Outline", line),
        (
            "text_shadow",
            "Text shadow",
            shadow_rows(&at("shadow"), content.shadow.as_ref()),
        ),
    ]
}

fn picture_names(project: &Project) -> Vec<(Id, String)> {
    let pictures = project.assets.iter().filter(|a| a.kind == AssetKind::Image);
    let named = |path: &str| path.strip_prefix("media/").unwrap_or(path).to_owned();
    pictures.map(|a| (a.id, named(&a.path))).collect()
}

/// What a screen can show.
fn screen_names(project: &Project) -> Vec<(Id, String)> {
    let mut assets = project.assets.iter().collect::<Vec<_>>();
    assets.retain(|a| matches!(a.kind, AssetKind::Image | AssetKind::Video));
    let named = |path: &str| path.strip_prefix("media/").unwrap_or(path).to_owned();
    assets.iter().map(|a| (a.id, named(&a.path))).collect()
}

fn device_rows(project: &Project, device: &Device) -> Vec<Row> {
    let models = DeviceModel::ALL.map(DeviceModel::name);
    let mut rows = vec![choice("kind.model", "Device", device.model.name(), models)];
    // What another part of the graphic is on the screen stays as it is.
    if device.shown().is_none() {
        let names = screen_names(project);
        let now = names.iter().find(|(id, _)| Some(*id) == device.asset());
        let now = now.map_or(NO_PICTURE, |(_, name)| name).to_owned();
        let options =
            std::iter::once(NO_PICTURE).chain(names.iter().map(|(_, name)| name.as_str()));
        rows.push(choice("kind.screen.asset", "On the screen", now, options));
    }
    rows.push(row("kind.flat", "Only the outline", "bool", device.flat).or(false));
    rows.push(color("kind.finish", "Body", device.finish).by(P::DeviceFinish));
    rows.push(
        num("kind.zoom", "Zoom", device.zoom, (0.05, 4.0, 0.01))
            .or(1.0)
            .by(P::DeviceZoom),
    );
    rows.push(
        num("kind.scroll", "Scrolled to", device.scroll, PART)
            .or(0.0)
            .by(P::DeviceScroll),
    );
    if !device.flat {
        let angle = (-180.0, 180.0, 1.0);
        rows.extend([
            num("kind.turn", "Turn", device.turn, angle)
                .or(0.0)
                .by(P::DeviceTurn),
            num("kind.tilt", "Tilt", device.tilt, angle)
                .or(0.0)
                .by(P::DeviceTilt),
            num("kind.roll", "Roll", device.roll, angle)
                .or(0.0)
                .by(P::DeviceRoll),
            num("kind.lens", "Lens", device.lens, (1.0, 100.0, 1.0))
                .or(30.0)
                .by(P::DeviceLens),
            num("kind.light", "Light from", device.light, angle)
                .or(-35.0)
                .by(P::DeviceLight),
            num("kind.shadow", "Shadow below", device.shadow, PART)
                .or(0.35)
                .by(P::DeviceShadow),
            num("kind.glare", "Reflection", device.glare, PART)
                .or(0.2)
                .by(P::DeviceGlare),
        ]);
    }
    rows
}

fn rows_of(
    project: &Project,
    node: &Node,
    top: bool,
) -> Vec<(&'static str, &'static str, Vec<Row>)> {
    const HOLDS: [&str; 5] = ["start", "center", "end", "stretch", "scale"];
    let mut sections = Vec::new();
    match &node.kind {
        NodeKind::Text { content, .. } => sections.extend(text_rows(content, node)),
        NodeKind::Rectangle { corner_radius } => {
            let corners = num(
                "kind.corner_radius",
                "Corners",
                *corner_radius,
                (0.0, 2_000.0, 1.0),
            );
            sections.push(("shape", "Shape", vec![corners.by(P::CornerRadius)]));
        }
        NodeKind::Polygon {
            points,
            inner_ratio,
        } => {
            let points = num(
                "kind.points",
                "Corners",
                f64::from(*points),
                (3.0, 60.0, 1.0),
            );
            let mut rows = vec![points];
            if let Some(inner) = inner_ratio {
                rows.push(num("kind.inner_ratio", "Depth", *inner, (0.05, 1.0, 0.01)));
            }
            sections.push(("shape", "Shape", rows));
        }
        NodeKind::Image {
            asset,
            fit,
            corner_radius,
        } => {
            let names = picture_names(project);
            let now = names.iter().find(|(id, _)| id == asset);
            let now = now.map_or(NO_PICTURE, |(_, name)| name);
            let options =
                std::iter::once(NO_PICTURE).chain(names.iter().map(|(_, name)| name.as_str()));
            sections.push((
                "picture",
                "Picture",
                vec![
                    choice("kind.asset", "File", now, options),
                    choice(
                        "kind.fit",
                        "In its box",
                        named(fit),
                        ["contain", "cover", "stretch"],
                    ),
                    num(
                        "kind.corner_radius",
                        "Corners",
                        *corner_radius,
                        (0.0, 2_000.0, 1.0),
                    )
                    .by(P::CornerRadius),
                ],
            ));
        }
        NodeKind::Group { stack, clip, .. } => {
            let how = stack.map_or(NONE.into(), |stack| named(&stack.direction));
            let mut rows = vec![choice(
                "kind.stack.direction",
                "In a row",
                how,
                [NONE, "row", "column"],
            )];
            if let Some(stack) = stack {
                rows.push(num(
                    "kind.stack.gap",
                    "Gap",
                    stack.gap,
                    (-1_000.0, 5_000.0, 1.0),
                ));
                rows.push(choice(
                    "kind.stack.align",
                    "Across",
                    named(&stack.align),
                    ["start", "center", "end"],
                ));
            }
            rows.push(row("kind.clip", "Hide what is outside", "bool", *clip).or(false));
            if let Some(how) = node.combined() {
                let all = Combine::ALL.map(Combine::name);
                rows.insert(0, choice("kind.combine", "Together", how.name(), all));
            }
            sections.push(("group", "Group", rows));
        }
        NodeKind::Mark(mark) => {
            let shapes = [
                "underline",
                "circle",
                "box",
                "cross_out",
                "highlight",
                "arrow",
            ];
            sections.push((
                "mark",
                "Mark",
                vec![
                    choice("kind.shape", "Shape", named(&mark.shape), shapes),
                    num("kind.gap", "Distance", mark.gap, (-500.0, 500.0, 1.0)),
                ],
            ));
        }
        NodeKind::Particles(own) => {
            let looks = ["snow", "rain", "dust", "confetti", "sparks", "bubbles"];
            sections.push((
                "particles",
                "Particles",
                vec![
                    choice("kind.look", "Look", named(&own.look), looks),
                    num(
                        "kind.count",
                        "How many",
                        f64::from(own.count),
                        (1.0, 1_000.0, 1.0),
                    ),
                    num("kind.speed", "Speed", own.speed, (0.1, 5.0, 0.1)).or(1.0),
                    num("kind.size", "Size", own.size, (0.2, 5.0, 0.1)).or(1.0),
                    num("kind.wind", "Wind", own.wind, (-3.0, 3.0, 0.1)).or(0.0),
                ],
            ));
        }
        NodeKind::Device(device) => {
            sections.push(("device", "Device", device_rows(project, device)));
        }
        NodeKind::Ellipse {} | NodeKind::Path { .. } | NodeKind::Chart { .. } => {}
    }
    let shape = matches!(
        node.kind,
        NodeKind::Rectangle { .. }
            | NodeKind::Ellipse {}
            | NodeKind::Polygon { .. }
            | NodeKind::Path { .. }
            | NodeKind::Mark(_)
    ) || node.combined().is_some();
    if shape {
        if !matches!(node.kind, NodeKind::Mark(_)) {
            let fill = paint_rows("fill", &PAINTS, node.fill.as_ref(), Some(P::FillColor));
            sections.push(("fill", "Fill", fill));
        }
        let stroke = node.stroke.as_ref();
        let paint = stroke.map(|stroke| &stroke.paint);
        // A mark is nothing but its line.
        let kinds = match &node.kind {
            NodeKind::Mark(_) => &PAINTS[1..],
            _ => &PAINTS[..],
        };
        let mut rows = paint_rows("stroke.paint", kinds, paint, Some(P::StrokeColor));
        if let Some(stroke) = stroke {
            rows.extend([
                num("stroke.width", "Width", stroke.width, (0.0, 500.0, 0.5)).by(P::StrokeWidth),
                choice(
                    "stroke.cap",
                    "Ends",
                    named(&stroke.cap),
                    ["butt", "round", "square"],
                ),
                choice(
                    "stroke.join",
                    "Joins",
                    named(&stroke.join),
                    ["miter", "round", "bevel"],
                ),
                num(
                    "stroke.dash",
                    "Dashes",
                    stroke.dash.first().copied().unwrap_or(0.0),
                    (0.0, 500.0, 1.0),
                ),
                num("stroke.trim_start", "Drawn from", stroke.trim_start, PART).by(P::TrimStart),
                num("stroke.trim_end", "Drawn to", stroke.trim_end, PART)
                    .by(P::TrimEnd)
                    .or(1.0),
            ]);
        }
        sections.push(("line", "Line", rows));
    }
    if !matches!(node.kind, NodeKind::Group { .. } | NodeKind::Particles(_)) {
        let hand = node.hand;
        let tools = [NONE, "pen", "marker", "pencil", "chalk"];
        let tool = hand.map_or(NONE.into(), |hand| named(&hand.tool));
        let mut rows = vec![choice("hand.tool", "Drawn with", tool, tools)];
        if let Some(hand) = hand {
            let shadings = ["solid", "hachure", "cross", "scribble"];
            rows.extend([
                num("hand.rough", "How rough", hand.rough, (0.0, 4.0, 0.1)).or(1.0),
                choice(
                    "hand.shading",
                    "Filled with",
                    named(&hand.shading),
                    shadings,
                ),
                num(
                    "hand.seed",
                    "Another drawing",
                    f64::from(hand.seed),
                    (0.0, 999.0, 1.0),
                ),
            ]);
        }
        sections.push(("hand", "Drawn by hand", rows));
    }
    let mut layout = vec![
        num("x", "Left", node.x, LONG).by(P::Position),
        num("y", "Top", node.y, LONG).by(P::Position),
    ];
    if let Some(width) = node.width {
        layout.push(num("width", "Width", width, SIDE).by(P::Width));
    }
    if let Some(height) = node.height {
        layout.push(num("height", "Height", height, SIDE).by(P::Height));
    }
    layout.extend([
        num("rotation", "Turn", node.rotation, (-3_600.0, 3_600.0, 1.0))
            .by(P::Rotation)
            .unit("°")
            .or(0.0),
        num("scale_x", "Scale across", node.scale_x, (-20.0, 20.0, 0.01))
            .by(P::ScaleX)
            .or(1.0),
        num("scale_y", "Scale down", node.scale_y, (-20.0, 20.0, 0.01))
            .by(P::ScaleY)
            .or(1.0),
        choice("pin.x", "Holds on across", named(&node.pin.x), HOLDS),
        choice("pin.y", "Holds on down", named(&node.pin.y), HOLDS),
    ]);
    if top {
        layout.push(
            num(
                "depth",
                "Moves with the camera",
                node.depth,
                (0.0, 4.0, 0.1),
            )
            .or(1.0),
        );
        layout.push(row("safe", "Stay in the safe area", "bool", node.safe).or(false));
    }
    if !matches!(node.kind, NodeKind::Mark(_)) {
        sections.push(("layout", "Place and size", layout));
    }
    let mut looks = vec![
        num("opacity", "Opacity", node.opacity, PART)
            .by(P::Opacity)
            .or(1.0),
        choice(
            "blend",
            "Blending",
            named(&node.blend),
            BlendMode::ALL.map(|mode| named(&mode)),
        ),
        num("blur", "Blur", node.blur, (0.0, 200.0, 0.5))
            .by(P::Blur)
            .or(0.0),
    ];
    looks.extend(shadow_rows("shadow", node.shadow.as_ref()));
    sections.push(("effects", "Effects", looks));
    sections
}

fn path_of(node: Id, property: P) -> PropertyPath {
    PropertyPath::Node { node, property }
}

/// The value in a row, from one that may be animated.
fn shown_value(path: &str, value: KeyValue) -> Value {
    match value {
        KeyValue::Point { point } => json!(point[usize::from(path == "y")]),
        KeyValue::Color { color } => color.to_string().into(),
        KeyValue::Number(number) => json!((number * 1e4).round() / 1e4),
        KeyValue::Switch(on) => on.into(),
    }
}

pub(super) fn sections(
    project: &Project,
    clip: &Clip,
    node: &Node,
    top: bool,
    at: Ticks,
) -> Vec<SectionJson> {
    let moves = project.still_of(clip.id).is_none();
    let finish = |row: Row| {
        let track = row
            .property
            .and_then(|p| clip.keyframes.get(&path_of(node.id, p)));
        let sampled = track.and_then(|track| track.sample(at));
        let (min, max, step) = row
            .range
            .map_or((None, None, None), |(a, b, c)| (Some(a), Some(b), Some(c)));
        PropertyJson {
            value: sampled.map_or(row.value, |value| shown_value(&row.path, value)),
            path: row.path,
            label: row.label.to_owned(),
            kind: row.kind.to_owned(),
            default: row.default,
            min,
            max,
            step,
            unit: row.unit.map(str::to_owned),
            options: row.options,
            keyframable: moves && row.property.is_some(),
            keyframed: track.is_some(),
            key_here: track.is_some_and(|t| t.keys().iter().any(|key| key.time == at)),
        }
    };
    let sections = rows_of(project, node, top).into_iter();
    let sections = sections.map(|(id, label, rows)| SectionJson {
        id: id.to_owned(),
        label: label.to_owned(),
        properties: rows.into_iter().map(finish).collect(),
    });
    sections.collect()
}

fn wrong(row: &Row, value: &Value) -> AppError {
    AppError::invalid(format!("{} cannot be {value}", row.label))
}

/// A value for the project file, checked against its row.
fn checked(row: &Row, value: &Value) -> Result<Value> {
    let good = match row.kind {
        "number" => {
            let number = value.as_f64().filter(|v| v.is_finite());
            let (min, max, _) = row.range.unwrap_or((f64::MIN, f64::MAX, 0.0));
            number.map(|v| json!(v.clamp(min, max)))
        }
        "bool" => value.as_bool().map(Value::from),
        "color" => {
            let color = value.as_str().and_then(|text| text.parse::<Rgba>().ok());
            color.map(|color| color.to_string().into())
        }
        "choice" => {
            let text = value
                .as_str()
                .filter(|v| row.options.iter().any(|o| o == v));
            text.map(Value::from)
        }
        _ => value.as_str().map(Value::from),
    };
    good.ok_or_else(|| wrong(row, value))
}

fn nested(path: &str, value: Value) -> Map<String, Value> {
    let (first, rest) = match path.split_once('.') {
        Some((first, rest)) => (first, nested(rest, value).into()),
        None => (path, value),
    };
    Map::from_iter([(first.to_owned(), rest)])
}

/// What to change in a node, for a checked value in one of its rows.
fn changes(project: &Project, node: &Node, path: &str, value: &Value) -> Map<String, Value> {
    let text = match &node.kind {
        NodeKind::Text { content, .. } => Some(&**content),
        _ => None,
    };
    let said = value.as_str().unwrap_or_default();
    let on = value.as_bool().unwrap_or(false);
    let (place, field) = path.rsplit_once('.').unwrap_or(("", path));
    let paint = match place {
        "fill" => Some(node.fill.clone()),
        "stroke.paint" => Some(node.stroke.as_ref().map(|stroke| stroke.paint.clone())),
        "kind.content.fill" => text.map(|content| {
            let plain = Paint::Solid {
                color: content.color,
            };
            Some(content.fill.clone().unwrap_or(plain))
        }),
        _ => None,
    };
    if let Some(paint) = paint {
        let new = match (field, &paint) {
            ("kind", paint) => with_kind(paint.as_ref(), said),
            ("color" | "color2", Some(paint)) => {
                let color = said.parse().unwrap_or(Rgba::WHITE);
                Some(with_end(paint, field == "color2", color))
            }
            ("angle", Some(Paint::Linear { stops, .. })) => {
                let (from, to) = along(value.as_f64().unwrap_or(90.0));
                let stops = stops.clone();
                Some(Paint::Linear { from, to, stops })
            }
            (_, paint) => paint.clone(),
        };
        return match (place, new) {
            ("stroke.paint", None) => nested("stroke", Value::Null),
            ("stroke.paint", Some(paint)) if node.stroke.is_none() => {
                nested("stroke", json!({ "paint": paint, "width": 4.0 }))
            }
            // A plain colour of a text is its own.
            ("kind.content.fill", Some(Paint::Solid { color })) => nested(
                "kind.content",
                json!({ "fill": null, "color": color.to_string() }),
            ),
            (place, paint) => nested(place, json!(paint)),
        };
    }
    let outline = json!({ "color": "#000000FF", "width": 4.0 });
    match (path, on) {
        ("shadow.on" | "kind.content.shadow.on", true) => {
            let shadow = Shadow {
                color: Rgba::new(0, 0, 0, 160),
                dx: 0.0,
                dy: 6.0,
                blur: 12.0,
            };
            nested(place, json!(shadow))
        }
        ("kind.content.stroke.on", true) => nested(place, outline),
        ("kind.content.stroke.on", false) => {
            nested("kind.content", json!({ "stroke": null, "outlines": null }))
        }
        ("kind.content.outlines.on", true) => nested(place, json!([outline])),
        ("kind.content.background.on", true) => nested(
            place,
            json!({ "color": "#000000C0", "padding": 16.0, "corner_radius": 8.0 }),
        ),
        _ if field == "on" => nested(place, Value::Null),
        ("kind.content.outlines.color" | "kind.content.outlines.width", _) => {
            let outlines = text
                .map(|content| json!(content.outlines))
                .unwrap_or_default();
            let mut outlines = outlines;
            if let Some(first) = outlines.get_mut(0) {
                first[field] = value.clone();
            }
            nested(place, outlines)
        }
        ("kind.content.weight", _) => nested(path, json!(said.parse::<u16>().unwrap_or(400))),
        ("kind.content.role", _) if said == NONE => nested(path, Value::Null),
        ("hand.tool", _) if said == NONE => nested("hand", Value::Null),
        ("kind.count" | "hand.seed", _) => {
            nested(path, json!(value.as_f64().unwrap_or(1.0).round() as u32))
        }
        ("kind.points", _) => nested(path, json!(value.as_f64().unwrap_or(3.0).round() as u8)),
        ("kind.stack.direction", _) if said == NONE => nested("kind.stack", Value::Null),
        ("kind.screen.asset", _) => {
            let names = screen_names(project);
            let found = names.iter().find(|(_, name)| name == said);
            let screen = found.map(|(id, _)| json!({ "type": "media", "asset": id.0 }));
            nested("kind.screen", screen.unwrap_or_default())
        }
        ("kind.asset", _) => {
            let names = picture_names(project);
            let found = names.iter().find(|(_, name)| name == said);
            nested(path, found.map_or(0, |(id, _)| id.0).into())
        }
        ("stroke.dash", _) => {
            let long = value.as_f64().unwrap_or(0.0);
            let dash = if long > 0.0 {
                json!([long, long])
            } else {
                Value::Null
            };
            nested(path, dash)
        }
        _ => nested(path, value.clone()),
    }
}

impl EditorState {
    /// The selected nodes that have a row with this path, with that row.
    fn rows_at(&self, clip: &Clip, path: &str) -> Vec<(Node, Row)> {
        let reframe_core::ClipKind::Graphic(graphic) = &clip.kind else {
            return Vec::new();
        };
        let nodes = self
            .selected_nodes()
            .iter()
            .filter_map(|id| graphic.node(*id));
        let found = nodes.filter_map(|node| {
            let rows = rows_of(self.project(), node, true);
            let mut rows = rows.into_iter().flat_map(|(_, _, rows)| rows);
            Some((node.clone(), rows.find(|row| row.path == path)?))
        });
        found.collect()
    }

    /// Sets a property of the selected nodes. What is animated gets a key at the playhead.
    pub fn set_node(&mut self, path: &str, value: &Value) -> Result<Outcome> {
        let id = self.open_clip()?;
        let clip = self.clip(id)?;
        let time = self.time_in(&clip);
        let rows = self.rows_at(&clip, path);
        if rows.is_empty() {
            return Err(AppError::invalid(format!("the selection has no {path:?}")));
        }
        let mut ops = Vec::new();
        for (node, row) in rows {
            let value = checked(&row, value)?;
            let track = row.property.map(|property| path_of(node.id, property));
            let track = track.and_then(|path| Some((clip.keyframes.get(&path)?, path)));
            if let Some((track, property)) = track {
                let now = track.sample(time);
                let value = keyed(path, &value, now).ok_or_else(|| wrong(&row, &value))?;
                let here = track.keys().iter().find(|key| key.time == time);
                ops.push(Operation::SetKeyframe {
                    clip: id,
                    path: property,
                    time,
                    value,
                    interpolation: here.map_or(Interpolation::Linear, |key| key.interpolation),
                });
            } else {
                if path == "kind.fit" && value == "shrink" {
                    // Letters can only shrink into a box that is there.
                    ops.extend(self.arranger(|arranger, _| arranger.keep_size(node.id))?);
                }
                ops.push(Operation::UpdateNode {
                    clip: id,
                    node: node.id,
                    changes: changes(self.project(), &node, path, &value),
                });
            }
        }
        let op = Operation::Batch { ops };
        // Typing, and dragging a number, is one step.
        let applied = self.apply_keyed(op, &format!("node:{}:{path}", id.0))?;
        Ok(Outcome::created(&applied.created))
    }

    /// Adds a key at the playhead for a property of the selected nodes, or takes it away.
    pub fn toggle_node_key(&mut self, path: &str) -> Result<Outcome> {
        let id = self.open_clip()?;
        let clip = self.clip(id)?;
        let time = self.time_in(&clip);
        let mut ops = Vec::new();
        for (node, row) in self.rows_at(&clip, path) {
            let Some(property) = row.property else {
                continue;
            };
            let path = path_of(node.id, property);
            let track = clip.keyframes.get(&path);
            let here = track.is_some_and(|t| t.keys().iter().any(|key| key.time == time));
            if here {
                let clip = id;
                ops.push(Operation::RemoveKeyframe { clip, path, time });
                continue;
            }
            let now = track.and_then(|track| track.sample(time));
            if let Some(value) = now.or_else(|| node.base_value(property)) {
                ops.push(Operation::SetKeyframe {
                    clip: id,
                    path,
                    time,
                    value,
                    interpolation: Interpolation::EaseInOut,
                });
            }
        }
        if ops.is_empty() {
            return Err(AppError::invalid(format!("{path:?} cannot be animated")));
        }
        self.batch(ops)
    }

    /// Gives some letters of the selected text a look of their own; `null` takes one away.
    pub fn style_words(
        &mut self,
        from: usize,
        to: usize,
        set: &Map<String, Value>,
    ) -> Result<Outcome> {
        let id = self.open_clip()?;
        let clip = self.clip(id)?;
        let rows = self.rows_at(&clip, "kind.content.text");
        let Some((node, _)) = rows.last() else {
            return Err(AppError::state("select a text in the graphic first"));
        };
        let NodeKind::Text { content, .. } = &node.kind else {
            return Ok(Outcome::none());
        };
        let spans = restyled(content, from, to, set)?;
        self.batch(vec![Operation::UpdateNode {
            clip: id,
            node: node.id,
            changes: nested("kind.content.spans", json!(spans)),
        }])
    }
}

fn keyed(path: &str, value: &Value, now: Option<KeyValue>) -> Option<KeyValue> {
    match now? {
        KeyValue::Point { mut point } => {
            point[usize::from(path == "y")] = value.as_f64()?;
            Some(KeyValue::Point { point })
        }
        KeyValue::Color { .. } => Some(value.as_str()?.parse::<Rgba>().ok()?.into()),
        KeyValue::Number(_) => Some(value.as_f64()?.into()),
        KeyValue::Switch(_) => Some(value.as_bool()?.into()),
    }
}

/// The spans of a text after some of its letters got another look: one per run of letters that look
/// the same.
fn restyled(
    content: &TextContent,
    from: usize,
    to: usize,
    set: &Map<String, Value>,
) -> Result<Vec<Span>> {
    let count = content.text.chars().count();
    let to = to.min(count);
    if from >= to {
        return Err(AppError::invalid("choose some letters first"));
    }
    if set.contains_key("from") || set.contains_key("to") {
        return Err(AppError::invalid("a look has no place of its own"));
    }
    let mut looks: Vec<Span> = vec![Span::default(); count];
    for span in &content.spans {
        for look in looks.iter_mut().take(span.to).skip(span.from) {
            *look = Span {
                from: 0,
                to: 0,
                ..span.clone()
            };
        }
    }
    for look in &mut looks[from..to] {
        let mut value = serde_json::to_value(&*look).unwrap_or_default();
        for (field, new) in set {
            value[field] = new.clone();
        }
        *look = serde_json::from_value(value)
            .map_err(|e| AppError::invalid(format!("not a look for letters: {e}")))?;
    }
    let plain = Span::default();
    let mut spans: Vec<Span> = Vec::new();
    for (at, look) in looks.into_iter().enumerate() {
        if look == plain {
            continue;
        }
        if let Some(last) = spans.last_mut() {
            let same = Span {
                from: 0,
                to: 0,
                ..last.clone()
            } == look;
            if same && last.to == at {
                last.to = at + 1;
                continue;
            }
        }
        spans.push(Span {
            from: at,
            to: at + 1,
            ..look
        });
    }
    Ok(spans)
}
