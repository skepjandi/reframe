//! A graphic as an SVG file, as it is at rest and at its own size. Everything stands where the
//! core's layout puts it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use reframe_core::color::Rgba;
use reframe_core::graphic::combine::{self, Letters};
use reframe_core::graphic::layout::{Moment, Placed};
use reframe_core::graphic::path::{MAX_BYTES, MAX_COORD, MAX_SEGMENTS, Path, Seg};
use reframe_core::graphic::points::Points;
use reframe_core::graphic::{
    Cap, Coat, FillRule, Graphic, ImageFit, Join, LineAlign, MatteBy, NodeKind, Outline, Paint,
    Stop,
};
use reframe_core::motion::Motions;
use reframe_core::text::{Align, TextContent};
use reframe_core::visual::BlendMode;
use reframe_core::{Id, Ticks};

/// How high a line of text is, and how far down the letters stand, for a size of 1.
const LINE: f64 = 1.2;
const RISE: f64 = 0.95;

#[derive(Default)]
struct Writer {
    defs: String,
    body: String,
    made: usize,
    names: HashSet<String>,
    notes: Vec<&'static str>,
    /// Pictures are named by their number in the project.
    media: bool,
    /// What the shapes of combined groups come to, as path data.
    combined: HashMap<Id, String>,
}

/// The file, and what is not in it. `letters` gives the outline of texts that are combined with shapes.
pub fn write(graphic: &Graphic, letters: Letters<'_>) -> (String, Vec<String>) {
    write_file(graphic, letters, false)
}

/// For [`super::read_with_media`]: pictures of the project stand in it as `media:12`. No other program can
/// open those.
pub fn write_with_media(graphic: &Graphic, letters: Letters<'_>) -> (String, Vec<String>) {
    write_file(graphic, letters, true)
}

fn write_file(graphic: &Graphic, letters: Letters<'_>, media: bool) -> (String, Vec<String>) {
    let size = [graphic.width, graphic.height];
    let moment = Moment {
        keyframes: &BTreeMap::new(),
        time: Ticks::ZERO,
        motions: &Motions::rest(),
    };
    // Without fonts this is a guess; it only counts for text that holds on to its middle or end.
    let measure = |content: &TextContent, scale: f64, _: f64| {
        #[expect(clippy::cast_precision_loss)]
        let count = |line: &str| line.chars().count() as f64;
        let longest = content.text.lines().map(count).fold(0.0, f64::max);
        #[expect(clippy::cast_precision_loss)]
        let lines = content.text.lines().count().max(1) as f64;
        let size = content.size * scale;
        [
            longest * size * 0.55,
            lines * size * LINE * content.line_spacing,
        ]
    };
    let mut writer = Writer {
        media,
        ..Writer::default()
    };
    let placed = graphic.layout(size, moment, &measure);
    writer.combine(&placed, moment, letters);
    writer.all(&placed);
    let [width, height] = size;
    let Writer {
        defs, body, notes, ..
    } = writer;
    let defs = match defs.is_empty() {
        true => String::new(),
        false => format!("<defs>\n{defs}</defs>\n"),
    };
    let file = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n{defs}{body}</svg>\n"
    );
    (file, notes.into_iter().map(str::to_owned).collect())
}

fn blended(mode: BlendMode) -> String {
    match mode {
        BlendMode::Normal => String::new(),
        BlendMode::Add => " style=\"mix-blend-mode:plus-lighter\"".to_owned(),
        mode => {
            let name = serde_json::to_value(mode).ok();
            let name = name.as_ref().and_then(|name| name.as_str());
            let name = name.unwrap_or("normal").replace('_', "-");
            format!(" style=\"mix-blend-mode:{name}\"")
        }
    }
}

/// What one more fill or line has besides its look.
fn coated<T>(coat: &Coat<T>) -> String {
    let opacity = match coat.opacity < 1.0 {
        true => format!(" opacity=\"{}\"", short(coat.opacity)),
        false => String::new(),
    };
    opacity + &blended(coat.blend)
}

fn color(color: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML has no other control characters.
            letter if letter.is_control() && !matches!(letter, '\n' | '\t') => {}
            letter => out.push(letter),
        }
    }
    out
}

impl Writer {
    fn note(&mut self, note: &'static str) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    fn combine(&mut self, nodes: &[Placed<'_>], moment: Moment<'_>, letters: Letters<'_>) {
        for placed in nodes {
            if placed.node.combined().is_none() {
                self.combine(&placed.children, moment, letters);
                continue;
            }
            let area = combine::area(placed, moment, letters, 0.01);
            let data = combine::path(&area, 0.05).data();
            self.combined.insert(placed.node.id, data);
        }
    }

    fn fresh(&mut self) -> usize {
        self.made += 1;
        self.made
    }

    /// A name as an id of the file, which has to be the only one of its kind.
    fn id(&mut self, name: &str) -> String {
        let fits = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_' | '.');
        let mut id: String = name
            .chars()
            .map(|letter| if fits(letter) { letter } else { '-' })
            .collect();
        if !id.starts_with(|first: char| first.is_alphabetic() || first == '_') {
            id.insert(0, '_');
        }
        while !self.names.insert(id.clone()) {
            let number = self.fresh();
            let _ = write!(id, "-{number}");
        }
        id
    }

    fn all(&mut self, nodes: &[Placed<'_>]) {
        let cutters: HashSet<_> = nodes
            .iter()
            .filter_map(|placed| placed.node.matte)
            .map(|matte| matte.node)
            .collect();
        for placed in nodes
            .iter()
            .filter(|placed| !cutters.contains(&placed.node.id))
        {
            let matte = placed.node.matte;
            let cutter = matte.and_then(|matte| {
                Some((
                    matte,
                    nodes.iter().find(|other| other.node.id == matte.node)?,
                ))
            });
            let Some((matte, cutter)) = cutter else {
                self.node(placed);
                continue;
            };
            if matte.invert {
                self.note("Cuts that are turned around are left out.");
                self.node(placed);
                continue;
            }
            let number = self.fresh();
            let outside = std::mem::take(&mut self.body);
            self.node(cutter);
            let inside = std::mem::replace(&mut self.body, outside);
            let kind = match matte.by {
                MatteBy::Alpha => "alpha",
                MatteBy::Brightness => "luminance",
            };
            let _ = write!(
                self.defs,
                "<mask id=\"cut-{number}\" style=\"mask-type:{kind}\" maskUnits=\"userSpaceOnUse\" x=\"-100000\" y=\"-100000\" width=\"200000\" height=\"200000\">\n{inside}</mask>\n"
            );
            let _ = writeln!(self.body, "<g mask=\"url(#cut-{number})\">");
            self.node(placed);
            self.body.push_str("</g>\n");
        }
    }

    /// The attributes that every element has.
    fn head(&mut self, placed: &Placed<'_>) -> String {
        let node = placed.node;
        let mut out = String::new();
        if !node.name.is_empty() {
            let id = self.id(&node.name);
            let _ = write!(out, " id=\"{id}\"");
        }
        let _ = write!(out, " data-node=\"{}\"", node.id.0);
        let m = placed.local;
        match [m.a, m.b, m.c, m.d] == [1.0, 0.0, 0.0, 1.0] {
            true if m.e == 0.0 && m.f == 0.0 => {}
            true => {
                let _ = write!(
                    out,
                    " transform=\"translate({} {})\"",
                    short(m.e),
                    short(m.f)
                );
            }
            false => {
                let _ = write!(
                    out,
                    " transform=\"matrix({} {} {} {} {} {})\"",
                    m.a, m.b, m.c, m.d, m.e, m.f
                );
            }
        }
        if node.opacity < 1.0 {
            let _ = write!(out, " opacity=\"{}\"", short(node.opacity));
        }
        out.push_str(&blended(node.blend));
        if node.blur > 0.0 {
            let number = self.fresh();
            let _ = writeln!(
                self.defs,
                "<filter id=\"blur-{number}\" x=\"-50%\" y=\"-50%\" width=\"200%\" height=\"200%\"><feGaussianBlur stdDeviation=\"{}\"/></filter>",
                node.blur
            );
            let _ = write!(out, " filter=\"url(#blur-{number})\"");
        }
        if node.shadow.is_some() {
            self.note("Shadows are left out.");
        }
        if node.brush.is_some() {
            self.note("What a brush hides is there again.");
        }
        if node.photo.is_some() && self.media {
            self.note("Pictures are as in their files, without crop, light and colour.");
        }
        out
    }

    fn node(&mut self, placed: &Placed<'_>) {
        let head = self.head(placed);
        let [w, h] = placed.size;
        match &placed.node.kind {
            NodeKind::Group { .. } if placed.node.combined().is_some() => {
                let points = self.combined.remove(&placed.node.id);
                let path = points.and_then(|points| Path::parse(&points).ok());
                let data = path.and_then(|path| path_data(path.segments(), [0.0, 0.0], 3));
                let Some(data) = data else {
                    self.note(
                        "Combined shapes with nothing left, or too many points, are left out.",
                    );
                    return;
                };
                self.shape(
                    &head,
                    &format!("path d=\"{data}\""),
                    placed,
                    FillRule::NonZero,
                );
            }
            NodeKind::Group { clip, .. } => {
                let mut head = head;
                if *clip {
                    let number = self.fresh();
                    let _ = writeln!(
                        self.defs,
                        "<clipPath id=\"box-{number}\"><rect width=\"{w}\" height=\"{h}\"/></clipPath>"
                    );
                    let _ = write!(head, " clip-path=\"url(#box-{number})\"");
                }
                let _ = writeln!(self.body, "<g{head}>");
                self.all(&placed.children);
                self.body.push_str("</g>\n");
            }
            NodeKind::Rectangle { corner_radius } => {
                if placed.node.corners.is_some() {
                    let points = Points::of_shape(placed.node, placed.size, *corner_radius);
                    let data = points.map(|points| points.data()).unwrap_or_default();
                    self.shape(
                        &head,
                        &format!("path d=\"{data}\""),
                        placed,
                        FillRule::NonZero,
                    );
                    return;
                }
                let round = corner_radius.min(w.min(h) / 2.0);
                let round = if round > 0.0 {
                    format!(" rx=\"{}\"", short(round))
                } else {
                    String::new()
                };
                let element = format!("rect width=\"{}\" height=\"{}\"{round}", short(w), short(h));
                self.shape(&head, &element, placed, FillRule::NonZero);
            }
            NodeKind::Ellipse {} => {
                let (rx, ry) = (short(w / 2.0), short(h / 2.0));
                let element = format!("ellipse cx=\"{rx}\" cy=\"{ry}\" rx=\"{rx}\" ry=\"{ry}\"");
                self.shape(&head, &element, placed, FillRule::NonZero);
            }
            NodeKind::Polygon {
                points,
                inner_ratio,
            } => {
                let corners = u32::from(*points) * if inner_ratio.is_some() { 2 } else { 1 };
                let mut data = String::new();
                for i in 0..corners {
                    let turn = std::f64::consts::TAU * f64::from(i) / f64::from(corners);
                    let reach = inner_ratio.filter(|_| i % 2 == 1).unwrap_or(1.0);
                    let x = w / 2.0 * (1.0 + reach * turn.sin());
                    let y = h / 2.0 * (1.0 - reach * turn.cos());
                    let _ = write!(
                        data,
                        "{}{} {}",
                        if i == 0 { 'M' } else { 'L' },
                        short(x),
                        short(y)
                    );
                }
                self.shape(
                    &head,
                    &format!("path d=\"{data}Z\""),
                    placed,
                    FillRule::NonZero,
                );
            }
            NodeKind::Path { data, view, rule } => {
                let by = view.map_or([1.0, 1.0], |view| [w / view[0], h / view[1]]);
                let at = |[x, y]: [f64; 2]| [x * by[0], y * by[1]];
                let path = Path::parse(data).ok();
                let segs = path.map(|path| {
                    path.segments()
                        .iter()
                        .map(|seg| match *seg {
                            Seg::MoveTo(p) => Seg::MoveTo(at(p)),
                            Seg::LineTo(p) => Seg::LineTo(at(p)),
                            Seg::QuadTo(a, p) => Seg::QuadTo(at(a), at(p)),
                            Seg::CubicTo(a, b, p) => Seg::CubicTo(at(a), at(b), at(p)),
                            Seg::Close => Seg::Close,
                        })
                        .collect::<Vec<_>>()
                });
                let Some(data) = segs.and_then(|segs| path_data(&segs, [0.0, 0.0], 3)) else {
                    self.note("A shape has too many points and is left out.");
                    return;
                };
                self.shape(&head, &format!("path d=\"{data}\""), placed, *rule);
            }
            NodeKind::Text { content, .. } => self.text(&head, content, placed),
            NodeKind::Image {
                asset,
                fit,
                corner_radius,
            } if self.media && asset.0 != 0 => {
                let fit = match fit {
                    ImageFit::Contain => "",
                    ImageFit::Cover => " preserveAspectRatio=\"xMidYMid slice\"",
                    ImageFit::Stretch => " preserveAspectRatio=\"none\"",
                };
                if placed.node.corners.is_some() {
                    self.note("Pictures have the same radius on every corner.");
                }
                let radius = placed.node.corners.map_or(*corner_radius, |radii| radii[0]);
                let round = match radius > 0.0 {
                    true => format!(" rx=\"{}\"", short(radius)),
                    false => String::new(),
                };
                let _ = writeln!(
                    self.body,
                    "<image{head} href=\"media:{}\" width=\"{}\" height=\"{}\"{fit}{round}/>",
                    asset.0,
                    short(w),
                    short(h)
                );
            }
            NodeKind::Image { .. } => self.note("Pictures are left out."),
            NodeKind::Painting { .. } => self.note("Paintings are left out."),
            // Charts, marks, particles, and what is still to come.
            _ => self.note("Charts and other things that are made of many parts are left out."),
        }
    }

    /// Writes `element`, which has neither its end nor a look yet. Several fills and lines, and lines beside
    /// the edge, become several elements in a group.
    fn shape(&mut self, head: &str, element: &str, placed: &Placed<'_>, rule: FillRule) {
        let node = placed.node;
        let rule = match rule {
            FillRule::EvenOdd => " fill-rule=\"evenodd\"",
            FillRule::NonZero => "",
        };
        // Only closed shapes have a side.
        let closed = match &node.kind {
            NodeKind::Path { data, .. } => Path::parse(data)
                .is_ok_and(|path| Points::of(&path).contours.iter().all(|line| line.closed)),
            _ => true,
        };
        let beside = |line: &Outline| closed && line.align != LineAlign::Center;
        let plain = node.fills.is_empty()
            && node.strokes.is_empty()
            && !node.stroke.as_ref().is_some_and(beside);
        if plain {
            let fill = match &node.fill {
                Some(fill) => self.paint("fill", fill, placed.size),
                None => " fill=\"none\"".to_owned(),
            };
            let line = node.stroke.as_ref();
            let line = line.map(|line| self.line(line, placed.size));
            let line = line.unwrap_or_default();
            let (name, rest) = element.split_once(' ').unwrap_or((element, ""));
            let _ = writeln!(self.body, "<{name}{head} {rest}{fill}{rule}{line}/>");
            return;
        }
        let _ = writeln!(self.body, "<g{head}>");
        if let Some(fill) = &node.fill {
            let fill = self.paint("fill", fill, placed.size);
            let _ = writeln!(self.body, "<{element}{fill}{rule}/>");
        }
        for coat in node.fills.iter().filter(|coat| !coat.hidden) {
            let fill = self.paint("fill", &coat.look, placed.size);
            let own = coated(coat);
            let _ = writeln!(self.body, "<{element}{fill}{rule}{own}/>");
        }
        let lowest = node.stroke.iter().map(|line| (line, String::new()));
        let more = node.strokes.iter().filter(|coat| !coat.hidden);
        let more = more.map(|coat| (&coat.look, coated(coat)));
        for (line, own) in lowest.chain(more) {
            if !beside(line) {
                let line = self.line(line, placed.size);
                let _ = writeln!(self.body, "<{element} fill=\"none\"{line}{own}/>");
                continue;
            }
            // Twice as wide, and the half that is not wanted cut off.
            let wide = Outline {
                width: line.width * 2.0,
                ..line.clone()
            };
            let number = self.fresh();
            let by = match line.align {
                LineAlign::Inside => {
                    let rule = rule.replace("fill-rule", "clip-rule");
                    let _ = writeln!(
                        self.defs,
                        "<clipPath id=\"side-{number}\"><{element}{rule}/></clipPath>"
                    );
                    "clip-path"
                }
                _ => {
                    let long = placed.size[0].max(placed.size[1]) + 1.0;
                    let around = (long + line.width * 8.0).ceil();
                    let side = around * 2.0 + long;
                    let _ = writeln!(
                        self.defs,
                        "<mask id=\"side-{number}\" maskUnits=\"userSpaceOnUse\" x=\"-100000\" y=\"-100000\" width=\"200000\" height=\"200000\"><rect x=\"-{around}\" y=\"-{around}\" width=\"{side}\" height=\"{side}\" fill=\"#ffffff\"/><{element} fill=\"#000000\"{rule}/></mask>"
                    );
                    "mask"
                }
            };
            let line = self.line(&wide, placed.size);
            let _ = writeln!(
                self.body,
                "<g {by}=\"url(#side-{number})\"{own}><{element} fill=\"none\"{line}/></g>"
            );
        }
        self.body.push_str("</g>\n");
    }

    fn line(&mut self, line: &Outline, size: [f64; 2]) -> String {
        let mut out = self.paint("stroke", &line.paint, size);
        let _ = write!(out, " stroke-width=\"{}\"", short(line.width));
        match line.cap {
            Cap::Butt => {}
            Cap::Round => out.push_str(" stroke-linecap=\"round\""),
            Cap::Square => out.push_str(" stroke-linecap=\"square\""),
        }
        match line.join {
            Join::Miter => {}
            Join::Round => out.push_str(" stroke-linejoin=\"round\""),
            Join::Bevel => out.push_str(" stroke-linejoin=\"bevel\""),
        }
        if !line.dash.is_empty() {
            let lengths: Vec<String> = line.dash.iter().map(|length| short(*length)).collect();
            let _ = write!(
                out,
                " stroke-dasharray=\"{}\" stroke-dashoffset=\"{}\"",
                lengths.join(" "),
                short(line.dash_offset)
            );
        }
        if (line.trim_start, line.trim_end) != (0.0, 1.0) {
            self.note("Lines that are drawn on are shown whole.");
        }
        out
    }

    fn paint(&mut self, what: &str, paint: &Paint, [w, h]: [f64; 2]) -> String {
        let (open, close, stops) = match paint {
            Paint::Solid { color: solid } => {
                let mut out = format!(" {what}=\"{}\"", color(*solid));
                if solid.a < 255 {
                    let _ = write!(
                        out,
                        " {what}-opacity=\"{}\"",
                        short(f64::from(solid.a) / 255.0)
                    );
                }
                return out;
            }
            Paint::Linear { from, to, stops } => {
                let [x1, y1, x2, y2] = [from[0] * w, from[1] * h, to[0] * w, to[1] * h];
                (
                    format!("linearGradient x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\""),
                    "linearGradient",
                    stops,
                )
            }
            Paint::Radial {
                center,
                radius,
                stops,
            } => {
                let [x, y] = center;
                (
                    format!(
                        "radialGradient cx=\"{x}\" cy=\"{y}\" r=\"{radius}\" gradientTransform=\"scale({w} {h})\""
                    ),
                    "radialGradient",
                    stops,
                )
            }
            Paint::Angular { stops, .. } => {
                self.note("Gradients around a point are one colour.");
                let color = stops.first().map_or(Rgba::BLACK, |stop| stop.color);
                return self.paint(what, &Paint::solid(color), [w, h]);
            }
        };
        let number = self.fresh();
        let _ = write!(
            self.defs,
            "<{open} id=\"paint-{number}\" gradientUnits=\"userSpaceOnUse\">"
        );
        for Stop { at, color: stop } in stops {
            let _ = write!(
                self.defs,
                "<stop offset=\"{at}\" stop-color=\"{}\"",
                color(*stop)
            );
            if stop.a < 255 {
                let _ = write!(
                    self.defs,
                    " stop-opacity=\"{}\"",
                    short(f64::from(stop.a) / 255.0)
                );
            }
            self.defs.push_str("/>");
        }
        let _ = writeln!(self.defs, "</{close}>");
        format!(" {what}=\"url(#paint-{number})\"")
    }

    fn text(&mut self, head: &str, content: &TextContent, placed: &Placed<'_>) {
        let size = content.size * placed.text_scale;
        let (anchor, x) = match content.align {
            Align::Left => ("start", 0.0),
            Align::Center => ("middle", placed.size[0] / 2.0),
            Align::Right => ("end", placed.size[0]),
        };
        let look = self.paint(
            "fill",
            content
                .fill
                .as_ref()
                .unwrap_or(&Paint::solid(content.color)),
            placed.size,
        );
        let _ = write!(
            self.body,
            "<text{head} font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" text-anchor=\"{anchor}\"{look}",
            escaped(&content.font_family),
            short(size),
            content.weight,
        );
        if content.italic {
            self.body.push_str(" font-style=\"italic\"");
        }
        if content.letter_spacing != 0.0 {
            let _ = write!(
                self.body,
                " letter-spacing=\"{}\"",
                short(content.letter_spacing * placed.text_scale)
            );
        }
        self.body.push('>');
        let high = size * LINE * content.line_spacing;
        for (index, line) in content.text.lines().enumerate() {
            #[expect(clippy::cast_precision_loss)]
            let y = RISE * size + high * index as f64;
            let _ = write!(
                self.body,
                "<tspan x=\"{}\" y=\"{}\">{}</tspan>",
                short(x),
                short(y),
                escaped(line)
            );
        }
        self.body.push_str("</text>\n");
        let plain =
            content.stroke.is_none() && content.shadow.is_none() && content.background.is_none();
        if !plain || !content.spans.is_empty() || content.char_animation.is_some() {
            self.note("Outlines, shadows, boxes and mixed styles of texts are left out.");
        }
    }
}

/// A number without digits nobody sees.
fn short(value: f64) -> String {
    let rounded = (value * 1_000.0).round() / 1_000.0;
    // Not -0.
    (rounded + 0.0).to_string()
}

/// Path data with every point moved by `-corner`, so that it is relative to its node's box.
/// `None` when a number is not finite or too large, or the path is over the core's limits.
pub fn path_data(segs: &[Seg], corner: [f64; 2], decimals: usize) -> Option<String> {
    if segs.len() > MAX_SEGMENTS {
        return None;
    }
    let by = if decimals > 2 { 1_000.0 } else { 100.0 };
    let mut out = String::new();
    for seg in segs {
        let (letter, points): (char, &[[f64; 2]]) = match seg {
            Seg::MoveTo(p) => ('M', &[*p]),
            Seg::LineTo(p) => ('L', &[*p]),
            Seg::QuadTo(a, p) => ('Q', &[*a, *p]),
            Seg::CubicTo(a, b, p) => ('C', &[*a, *b, *p]),
            Seg::Close => ('Z', &[]),
        };
        out.push(letter);
        for (index, point) in points.iter().enumerate() {
            for axis in 0..2 {
                let value = point[axis] - corner[axis];
                if !value.is_finite() || value.abs() > MAX_COORD {
                    return None;
                }
                if index + axis > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{}", (value * by).round() / by + 0.0);
            }
        }
        if out.len() > MAX_BYTES {
            return None;
        }
    }
    Some(out)
}
