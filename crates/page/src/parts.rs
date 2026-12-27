//! What a page is made of, as laid out at a moment: boxes with their looks, words and pictures. For
//! turning a page into layers.
//!
//! It is read in the order in which the page is painted, by the same rules. Looks come as text from the
//! engine (`getComputedStyle` of browsers), so no type of the engine leaves this crate.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;

use blitz_dom::node::{ListItemLayoutPosition, Marker, NodeData};
use blitz_dom::{BaseDocument, Node, NodeId};
use kurbo::{Affine, Vec2};
use parley::layout::PositionedLayoutItem;

use crate::values::{self, Color, Gradient, Shadow, Value};

/// Boxes inside of each other.
const MAX_DEPTH: usize = 64;

/// What a graphic does not have of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum Lost {
    #[error("a picture behind a box is missing")]
    PictureBehind,
    #[error("a gradient that repeats is missing")]
    Repeats,
    #[error("a pattern made of gradients looks different")]
    Pattern,
    #[error("a filter on a box is missing")]
    Filter,
    #[error("a box is no longer cut to its shape")]
    Shape,
    #[error("an outline around a box is missing")]
    Outline,
    #[error("lines of a text no longer all have the same length")]
    Justified,
    #[error("a text has only one of its shadows")]
    Shadows,
    #[error("a gradient, shadow or corner no longer changes")]
    Changes,
    #[error("something slanted now stands straight")]
    Slanted,
    #[error("a shadow inside a box is missing")]
    Inside,
    #[error("a dashed line on one side is now a plain one")]
    Dashed,
    #[error("a drawing in the page may look different")]
    Drawing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    Plain(Color),
    Gradient(Gradient),
    /// A picture of the project behind the box, by its number.
    Picture {
        media: u64,
        covers: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Side {
    pub width: f64,
    pub color: Color,
    pub dash: Dash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dashed,
    Dotted,
}

/// Letters that look the same.
#[derive(Debug, Clone, PartialEq)]
pub struct Letters {
    /// In characters of [`Words::text`].
    pub at: Range<usize>,
    /// The wanted fonts, the first one first.
    pub fonts: Vec<String>,
    pub size: f64,
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
    pub color: Color,
    pub spacing: f64,
    /// A colour behind these letters, with the radius of its corners.
    pub behind: Option<(Color, f64)>,
}

/// A text that flows, or one line of it when something else stands between the words.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub text: String,
    /// Left, top, width and height in the box.
    pub place: [f64; 4],
    /// -1 for left, 0 for the middle, 1 for right.
    pub align: i8,
    /// Height of a line.
    pub line: f64,
    /// From the top of `place` to where the letters of the first line stand.
    pub baseline: f64,
    /// How wide the letters of each line are.
    pub widths: Vec<f64>,
    /// The first letters of all lines but the first one, in characters.
    pub breaks: Vec<usize>,
    pub letters: Vec<Letters>,
    pub shadow: Option<Shadow>,
    /// Over the letters, in place of their colour.
    pub fill: Option<Gradient>,
}

/// A box of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The same at every moment.
    pub key: u64,
    /// Its `id`, control or label; else what kind of thing it is.
    pub name: String,
    pub is_named: bool,
    pub size: [f64; 2],
    /// From its own upper left corner to that of the box it is in.
    pub place: [f64; 6],
    pub opacity: f64,
    /// As in CSS.
    pub blend: String,
    pub blur: f64,
    /// What is in it and leaves it is not seen.
    pub cuts: bool,
    /// Upper left, upper right, lower right and lower left.
    pub corners: [f64; 4],
    /// Corners that take half of the box on both sides: it is an ellipse.
    pub is_round: bool,
    /// From the bottom to the top.
    pub fills: Vec<Fill>,
    /// Top, right, bottom and left.
    pub sides: [Side; 4],
    /// The first one on top.
    pub shadows: Vec<Shadow>,
    pub words: Vec<Words>,
    /// A picture of the project, and where it is in the box.
    pub picture: Option<(u64, [f64; 4], &'static str)>,
    /// A drawing as SVG, and where it is in the box.
    pub drawing: Option<(String, [f64; 4])>,
    /// Its animations: when each begins, how long one round takes, and how many there are.
    pub runs: Vec<[f64; 3]>,
    /// The styles of the box when some of its looks are lost: it can then be drawn on its own.
    pub styles: Option<String>,
    /// Looks that are not in here.
    pub lost: Vec<Lost>,
    pub children: Vec<Part>,
}

/// What of a part can change with time.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub key: u64,
    pub place: [f64; 6],
    pub size: [f64; 2],
    pub opacity: f64,
    pub blur: f64,
    /// Of the lowest fill, when it is plain.
    pub fill: Option<Color>,
    pub line: Color,
    pub text: Option<Color>,
    /// Another number when anything else looks different.
    pub rest: u64,
}

impl Part {
    /// Of this part and all in it, each before its children.
    pub fn looks(&self) -> Vec<Look> {
        let mut found = Vec::new();
        self.add_looks(&mut found);
        found
    }

    fn add_looks(&self, found: &mut Vec<Look>) {
        let fill = match self.fills.first() {
            Some(Fill::Plain(color)) => Some(*color),
            _ => None,
        };
        let others = &self.fills[usize::from(fill.is_some())..];
        let widths = self.sides.map(|side| side.width);
        let mut rest = DefaultHasher::new();
        if !others.is_empty() || !self.shadows.is_empty() || self.corners != [0.0; 4] {
            format!("{others:?}{:?}{:?}", self.shadows, self.corners).hash(&mut rest);
        }
        widths.map(f64::to_bits).hash(&mut rest);
        found.push(Look {
            key: self.key,
            place: self.place,
            size: self.size,
            opacity: self.opacity,
            blur: self.blur,
            fill,
            line: self.sides[0].color,
            text: self
                .words
                .first()
                .and_then(|words| Some(words.letters.first()?.color)),
            rest: rest.finish(),
        });
        for child in &self.children {
            child.add_looks(found);
        }
    }
}

/// Reads the whole page. Sizes are those of the page, without `scale`.
pub(crate) fn read(document: &BaseDocument, scale: f64) -> Option<Part> {
    let root = document.try_root_element()?;
    Reader { document, scale }.part(root, Affine::IDENTITY, 0)
}

struct Reader<'a> {
    document: &'a BaseDocument,
    scale: f64,
}

/// Properties of one element.
struct Looks<'a> {
    document: &'a BaseDocument,
    node: NodeId,
}

impl Looks<'_> {
    fn text(&self, property: &str) -> String {
        self.document.resolved_style_value(self.node, property)
    }

    fn pixels(&self, property: &str) -> f64 {
        values::pixels(&self.text(property))
    }

    fn color(&self, property: &str) -> Color {
        let css = values::read(&self.text(property));
        css.first().and_then(values::color).unwrap_or_default()
    }

    fn is(&self, property: &str, wanted: &str) -> bool {
        self.text(property) == wanted
    }
}

fn is_plain(color: &Color) -> bool {
    color[3] > 0.0
}

impl Reader<'_> {
    fn node(&self, id: NodeId) -> &Node {
        &self.document.tree()[id]
    }

    fn part(&self, node: &Node, before: Affine, depth: usize) -> Option<Part> {
        if depth > MAX_DEPTH
            || !matches!(
                node.data,
                NodeData::Element(_) | NodeData::AnonymousBlock(_)
            )
        {
            return None;
        }
        node.primary_styles()?;
        let looks = Looks {
            document: self.document,
            node: node.id,
        };
        if looks.is("display", "none") {
            return None;
        }
        let layout = *node.final_layout();
        let size = [f64::from(layout.size.width), f64::from(layout.size.height)];
        // The engine keeps the movement in pixels of the picture.
        let own = node.transform().as_deref().copied().unwrap_or_default();
        let [a, b, c, d, e, f] = own.as_coeffs();
        let own = Affine::new([a, b, c, d, e / self.scale, f / self.scale]);
        let at = Vec2::new(f64::from(layout.location.x), f64::from(layout.location.y));
        let place = before * Affine::translate(at) * own;
        let is_hidden = !looks.is("visibility", "visible");
        let root = self.document.try_root_element().map(|root| root.id);
        let is_page = Some(node.id) == root || node.parent == root;
        let mut part = Part {
            key: key(node.id),
            name: String::new(),
            is_named: false,
            size,
            place: place.as_coeffs(),
            opacity: looks.text("opacity").parse().unwrap_or(1.0),
            blend: looks.text("mix-blend-mode"),
            blur: 0.0,
            // On the page itself it cuts at the edge, where nothing is seen anyway.
            cuts: !is_page && !looks.is("overflow-x", "visible"),
            corners: [0.0; 4],
            is_round: false,
            fills: Vec::new(),
            sides: [Side {
                width: 0.0,
                color: [0.0; 4],
                dash: Dash::Solid,
            }; 4],
            shadows: Vec::new(),
            words: Vec::new(),
            picture: None,
            drawing: None,
            runs: runs(&looks),
            styles: None,
            lost: Vec::new(),
            children: Vec::new(),
        };
        (part.name, part.is_named) = self.name(node);
        // What `::before` and `::after` make has no element, but looks of its own.
        let is_box = !node.is_inline_with_only_block_children();
        if is_box && !is_hidden {
            self.looks(&looks, &mut part);
        }
        let border = [layout.border.left, layout.border.top].map(f64::from);
        let padding = [layout.padding.left, layout.padding.top].map(f64::from);
        let (x, y) = (border[0] + padding[0], border[1] + padding[1]);
        let right = f64::from(layout.border.right + layout.padding.right);
        let bottom = f64::from(layout.border.bottom + layout.padding.bottom);
        let content = [
            x,
            y,
            (size[0] - x - right).max(0.0),
            (size[1] - y - bottom).max(0.0),
        ];
        if !is_hidden {
            self.content(node, &looks, content, &mut part);
        }
        self.children(node, &mut part, depth);
        part.styles = styles(&looks, &part);
        Some(part)
    }

    fn name(&self, node: &Node) -> (String, bool) {
        let of = |name: &str| {
            let attributes = node.attrs()?;
            let mut attributes = attributes.iter();
            let found = attributes.find(|one| &*one.name.local == name)?;
            let value = found.value.trim();
            (!value.is_empty()).then(|| value.to_owned())
        };
        let given = ["data-control", "id", "aria-label", "alt"];
        if let Some(name) = given.into_iter().find_map(of) {
            return (name, true);
        }
        let tag = node
            .element_data()
            .map(|element| element.name.local.to_string());
        (tag.unwrap_or_default(), false)
    }

    fn looks(&self, looks: &Looks<'_>, part: &mut Part) {
        let names = ["top-left", "top-right", "bottom-right", "bottom-left"];
        part.corners = names.map(|corner| {
            let css = values::read(&looks.text(&format!("border-{corner}-radius")));
            match css.first() {
                Some(Value::Pixels(pixels)) => *pixels,
                Some(Value::Share(share)) => share * part.size[0].min(part.size[1]),
                _ => 0.0,
            }
        });
        let names = names.map(|corner| looks.text(&format!("border-{corner}-radius")));
        part.is_round = part.size[0] != part.size[1]
            && names.iter().all(|css| {
                let mut shares = values::read(css).into_iter();
                shares.all(|value| matches!(value, Value::Share(share) if share >= 0.5))
                    && !css.is_empty()
            });
        // Browsers shrink corners that do not fit.
        let most = part.size[0].min(part.size[1]) / 2.0;
        let largest = part.corners.iter().copied().fold(0.0, f64::max);
        if largest > most && part.corners.iter().all(|corner| *corner == largest) {
            part.corners = [most; 4];
        }
        let back = looks.color("background-color");
        if is_plain(&back) {
            part.fills.push(Fill::Plain(back));
        }
        let is_words =
            looks.is("background-clip", "text") || looks.is("-webkit-background-clip", "text");
        let layers = values::read(&looks.text("background-image"));
        let layers: Vec<&[Value]> = values::list(&layers).collect();
        for layer in layers.iter().rev() {
            match layer.first() {
                Some(Value::Function(name, inside)) if name == "url" => {
                    let media = match inside.first() {
                        Some(Value::Word(url)) => reframe_html::media(url),
                        _ => None,
                    };
                    let covers = !looks.is("background-size", "contain");
                    match media {
                        Some(media) => part.fills.push(Fill::Picture { media, covers }),
                        None => part.lost.push(Lost::PictureBehind),
                    }
                }
                Some(value @ Value::Function(..)) if !is_words => {
                    match values::gradient(value, part.size) {
                        Some(gradient) => part.fills.push(Fill::Gradient(gradient)),
                        None => part.lost.push(Lost::Repeats),
                    }
                    if !looks.is("background-size", "auto") && layers.len() == 1 {
                        part.lost.push(Lost::Pattern);
                    }
                }
                _ => {}
            }
        }
        let is_cell = looks.is("display", "table-cell");
        for (side, name) in part
            .sides
            .iter_mut()
            .zip(["top", "right", "bottom", "left"])
        {
            let style = looks.text(&format!("border-{name}-style"));
            side.width = looks.pixels(&format!("border-{name}-width"));
            side.color = looks.color(&format!("border-{name}-color"));
            side.dash = match style.as_str() {
                "dashed" => Dash::Dashed,
                "dotted" => Dash::Dotted,
                _ => Dash::Solid,
            };
            // Lines that cells share are not drawn as those of the cells.
            let is_shared = is_cell && looks.is("border-collapse", "collapse");
            if style == "none" || style == "hidden" || is_shared || !is_plain(&side.color) {
                side.width = 0.0;
            }
        }
        part.shadows = values::shadows(&looks.text("box-shadow"));
        for value in values::read(&looks.text("filter")) {
            match value {
                Value::Function(name, inside) if name == "blur" => {
                    if let Some(Value::Pixels(blur)) = inside.first() {
                        part.blur = *blur;
                    }
                }
                Value::Function(..) => part.lost.push(Lost::Filter),
                _ => {}
            }
        }
        if part.shadows.iter().any(|shadow| shadow.inside) {
            part.lost.push(Lost::Inside);
        }
        let dashed = part
            .sides
            .iter()
            .any(|side| side.width > 0.0 && side.dash != Dash::Solid);
        if dashed && part.sides.iter().any(|side| *side != part.sides[0]) {
            part.lost.push(Lost::Dashed);
        }
        if !looks.is("clip-path", "none") {
            part.lost.push(Lost::Shape);
        }
        if !looks.is("outline-style", "none") && looks.pixels("outline-width") > 0.0 {
            part.lost.push(Lost::Outline);
        }
    }

    fn content(&self, node: &Node, looks: &Looks<'_>, content: [f64; 4], part: &mut Part) {
        let Some(element) = node.element_data() else {
            return;
        };
        let tag = &*element.name.local;
        if tag == "img" {
            let source = node.attrs().and_then(|all| {
                let source = all.iter().find(|one| &*one.name.local == "src")?;
                reframe_html::media(&source.value)
            });
            let fit = match looks.text("object-fit").as_str() {
                "cover" => "cover",
                "contain" | "scale-down" | "none" => "contain",
                _ => "fill",
            };
            part.picture = source.map(|media| (media, content, fit));
            return;
        }
        if tag == "svg" {
            part.drawing = Some((drawing(node, looks), content));
            return;
        }
        if node.flags.is_inline_root() {
            self.words(node, looks, content, part);
        }
        self.marker(node, looks, content, part);
    }

    fn words(&self, node: &Node, looks: &Looks<'_>, content: [f64; 4], part: &mut Part) {
        let Some(own) = node
            .element_data()
            .and_then(|all| all.inline_layout_data.as_ref())
        else {
            return;
        };
        let text = &own.text;
        if text.trim().is_empty() {
            return;
        }
        let layout = &own.layout;
        let across = f64::from(layout.scale());
        let offset = [
            content[0] + f64::from(own.content_box_subpixel_offset.x),
            content[1] + f64::from(own.content_box_subpixel_offset.y) + f64::from(own.block_offset),
        ];
        let align = match (
            looks.text("text-align").as_str(),
            looks.is("direction", "rtl"),
        ) {
            ("center" | "-moz-center" | "-webkit-center", _) => 0,
            ("right", _) | ("end", false) | ("start" | "justify", true) => 1,
            _ => -1,
        };
        if looks.is("text-align", "justify") {
            part.lost.push(Lost::Justified);
        }
        let fill = (looks.is("background-clip", "text")
            || looks.is("-webkit-background-clip", "text"))
        .then(|| {
            let css = values::read(&looks.text("background-image"));
            css.first()
                .and_then(|value| values::gradient(value, part.size))
        });
        let shadow = values::shadows(&looks.text("text-shadow"));
        if shadow.len() > 1 {
            part.lost.push(Lost::Shadows);
        }
        let shadow = shadow.into_iter().find(|shadow| !shadow.inside);
        let fill = fill.flatten();

        // Which letters belong to which element, by bytes of the text.
        let mut pieces: Vec<(Range<usize>, NodeId)> = Vec::new();
        for line in layout.lines() {
            for run in line.runs() {
                for cluster in run.clusters() {
                    let (range, id) = (cluster.text_range(), cluster.style().brush.id);
                    match pieces.last_mut() {
                        Some((last, known)) if *known == id && last.end == range.start => {
                            last.end = range.end;
                        }
                        _ => pieces.push((range, id)),
                    }
                }
            }
        }
        pieces.sort_by_key(|(range, _)| range.start);
        let letters = |within: Range<usize>, shown: &str| {
            let count = |to: usize| {
                text.get(within.start..to)
                    .map_or(0, |part| part.chars().count())
            };
            let all = shown.chars().count();
            let mut found: Vec<Letters> = Vec::new();
            for (range, id) in &pieces {
                let (from, to) = (range.start.max(within.start), range.end.min(within.end));
                if from >= to {
                    continue;
                }
                let at = count(from).min(all)..count(to).min(all);
                if at.is_empty() {
                    continue;
                }
                let own = self.letters(*id, node.id, at);
                match found.last_mut() {
                    Some(last) if last.at.end == own.at.start && same(last, &own) => {
                        last.at.end = own.at.end;
                    }
                    _ => found.push(own),
                }
            }
            found
        };
        let height =
            |line: &parley::layout::Line<'_, _>| f64::from(line.metrics().line_height) / across;
        let baseline =
            |line: &parley::layout::Line<'_, _>| f64::from(line.metrics().baseline) / across;
        let width = |line: &parley::layout::Line<'_, _>| {
            let (mut width, mut spaces) = (0.0, 0.0);
            for cluster in line
                .runs()
                .flat_map(|run| run.clusters().collect::<Vec<_>>())
            {
                match cluster.is_space_or_nbsp() {
                    true => spaces += cluster.advance(),
                    false => width += std::mem::take(&mut spaces) + cluster.advance(),
                }
            }
            f64::from(width) / across
        };
        let has_boxes = layout.inline_boxes().len() > 0;
        let first = layout.lines().next().as_ref().map_or(0.0, height);
        let is_even = layout
            .lines()
            .all(|line| (height(&line) - first).abs() < 0.5);
        if !has_boxes && is_even {
            let shown = text.trim_end();
            let starts = layout.lines().skip(1).map(|line| line.text_range().start);
            part.words.push(Words {
                text: shown.to_owned(),
                place: [
                    offset[0],
                    offset[1],
                    content[2],
                    f64::from(layout.height()) / across,
                ],
                align,
                line: first,
                baseline: layout.lines().next().as_ref().map_or(0.0, baseline),
                widths: layout.lines().map(|line| width(&line)).collect(),
                breaks: starts
                    .map(|start| text.get(..start).map_or(0, |part| part.chars().count()))
                    .collect(),
                letters: letters(0..text.len(), shown),
                shadow,
                fill,
            });
            return;
        }
        // Something stands between the words, or a line is higher than another: each stretch of letters
        // keeps its place.
        let mut top = 0.0;
        for line in layout.lines() {
            let high = height(&line);
            let mut stretch: Option<(Range<usize>, f64, f64)> = None;
            let mut stretches = Vec::new();
            for item in line.items() {
                match item {
                    PositionedLayoutItem::GlyphRun(run) => {
                        let range = run.run().text_range();
                        let (from, to) = (run.offset(), run.offset() + run.advance());
                        let (from, to) = (f64::from(from) / across, f64::from(to) / across);
                        stretch = Some(match stretch.take() {
                            Some((known, left, right)) => (
                                known.start.min(range.start)..known.end.max(range.end),
                                left.min(from),
                                right.max(to),
                            ),
                            None => (range, from, to),
                        });
                    }
                    PositionedLayoutItem::InlineBox(_) => stretches.extend(stretch.take()),
                }
            }
            stretches.extend(stretch);
            let is_whole = stretches.len() == 1
                && line
                    .items()
                    .all(|item| matches!(item, PositionedLayoutItem::GlyphRun(_)));
            for (range, left, right) in stretches {
                let whole = text.get(range.clone()).unwrap_or_default();
                // Spaces before them are shown, as in lines of code.
                let shown = whole.trim_end();
                if shown.is_empty() {
                    continue;
                }
                part.words.push(Words {
                    text: shown.to_owned(),
                    place: match is_whole {
                        true => [offset[0], offset[1] + top, content[2], high],
                        false => [offset[0] + left, offset[1] + top, right - left, high],
                    },
                    align: if is_whole { align } else { -1 },
                    line: high,
                    baseline: baseline(&line) - top,
                    widths: vec![if is_whole { width(&line) } else { right - left }],
                    breaks: Vec::new(),
                    letters: letters(range, shown),
                    shadow,
                    fill: fill.clone(),
                });
            }
            top += high;
        }
    }

    /// The point or number of a list, beside the box.
    fn marker(&self, node: &Node, looks: &Looks<'_>, content: [f64; 4], part: &mut Part) {
        let Some(element) = node.element_data() else {
            return;
        };
        let Some(item) = &element.list_item_data else {
            return;
        };
        let ListItemLayoutPosition::Outside(layout) = &item.position else {
            return;
        };
        let (text, gap) = match &item.marker {
            Marker::Char(sign) => (sign.to_string(), 8.0),
            Marker::String(text) => (text.clone(), 0.0),
        };
        let Some(own) = layout.lines().next() else {
            return;
        };
        let by = f64::from(layout.scale());
        let width = f64::from(layout.full_width()) / by;
        let lines = element.inline_layout_data.as_ref();
        let down = lines.and_then(|all| {
            let first = all.layout.lines().next()?;
            let down = first.metrics().baseline - own.metrics().baseline;
            Some(f64::from(down) / by + f64::from(all.block_offset))
        });
        let left = match looks.is("direction", "rtl") {
            true => part.size[0] + gap,
            false => -(gap + width),
        };
        let shown = text.trim_end();
        let line = f64::from(own.metrics().line_height) / by;
        part.words.push(Words {
            text: shown.to_owned(),
            place: [left, content[1] + down.unwrap_or_default(), width, line],
            align: -1,
            line,
            baseline: f64::from(own.metrics().baseline) / by,
            widths: vec![width],
            breaks: Vec::new(),
            letters: vec![self.letters(node.id, node.id, 0..shown.chars().count())],
            shadow: None,
            fill: None,
        });
    }

    fn letters(&self, id: NodeId, root: NodeId, at: Range<usize>) -> Letters {
        let looks = Looks {
            document: self.document,
            node: id,
        };
        let family = values::read(&looks.text("font-family"));
        let family = values::list(&family).map(|names| {
            let words = names.iter().filter_map(|value| match value {
                Value::Word(name) => Some(name.as_str()),
                _ => None,
            });
            words.collect::<Vec<_>>().join(" ")
        });
        // A line goes through all that is in the element that has it.
        let mut underline = false;
        let mut behind = None;
        let mut walk = Some(id);
        while let Some(own) = walk {
            let looks = Looks {
                document: self.document,
                node: own,
            };
            underline |= looks.text("text-decoration-line").contains("underline");
            if own == root {
                break;
            }
            let color = looks.color("background-color");
            if behind.is_none() && is_plain(&color) {
                behind = Some((color, looks.pixels("border-top-left-radius")));
            }
            walk = self.node(own).parent;
        }
        let weight = looks.text("font-weight").parse::<f64>().unwrap_or(400.0);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let weight = weight.clamp(100.0, 900.0).round() as u16;
        let filled = looks.text("-webkit-text-fill-color");
        let filled = values::read(&filled).first().and_then(values::color);
        Letters {
            at,
            fonts: family.collect(),
            size: looks.pixels("font-size"),
            weight,
            italic: !looks.is("font-style", "normal"),
            underline,
            color: filled.unwrap_or_else(|| looks.color("color")),
            spacing: looks.pixels("letter-spacing"),
            behind,
        }
    }

    /// In the order of painting: what lies behind, the rest, what lies in front.
    fn children(&self, node: &Node, part: &mut Part, depth: usize) {
        let mut add = |id: NodeId, before: Affine| {
            part.children
                .extend(self.part(self.node(id), before, depth + 1));
        };
        let shift = |x: f32, y: f32| Affine::translate(Vec2::new(f64::from(x), f64::from(y)));
        if let Some(stack) = &node.stacking_context {
            for child in stack.neg_z_hoisted_children() {
                let at = child.position(self.document.tree(), node.id);
                add(child.node_id, shift(at.x, at.y));
            }
        }
        if let Some(children) = &*node.paint_children.borrow() {
            for id in children {
                let lifted = self.node(*id).lifted_paint_offset(node.id);
                add(*id, lifted.map_or(Affine::IDENTITY, |at| shift(at.x, at.y)));
            }
        }
        if let Some(stack) = &node.stacking_context {
            for child in stack.pos_z_hoisted_children() {
                let at = child.position(self.document.tree(), node.id);
                add(child.node_id, shift(at.x, at.y));
            }
        }
    }
}

/// What a box looks like without anything in it, for a page of its own.
fn styles(looks: &Looks<'_>, part: &Part) -> Option<String> {
    let of_box = [Lost::Repeats, Lost::Pattern, Lost::Inside, Lost::Dashed];
    // These change what is in the box, too.
    let of_all = [Lost::Shape, Lost::Filter];
    let is_empty = part.children.is_empty()
        && part.words.is_empty()
        && part.picture.is_none()
        && part.drawing.is_none();
    let has = |these: &[Lost]| part.lost.iter().any(|lost| these.contains(lost));
    if !has(&of_box) && !(is_empty && has(&of_all)) {
        return None;
    }
    let mut names = vec![
        "background-color".to_owned(),
        "background-image".to_owned(),
        "background-size".to_owned(),
        "background-position".to_owned(),
        "background-repeat".to_owned(),
    ];
    for side in ["top", "right", "bottom", "left"] {
        names.extend(["width", "style", "color"].map(|what| format!("border-{side}-{what}")));
    }
    for corner in ["top-left", "top-right", "bottom-right", "bottom-left"] {
        names.push(format!("border-{corner}-radius"));
    }
    if is_empty {
        names.extend(["clip-path".to_owned(), "filter".to_owned()]);
    }
    let lines = names.into_iter().filter_map(|name| {
        let value = looks.text(&name);
        (!value.is_empty() && value != "none").then(|| format!("{name}: {value};"))
    });
    let mut css: Vec<String> = lines.collect();
    // Those outside of the box reach over the edge of the picture. They are layers of their own.
    let shadows = part
        .shadows
        .iter()
        .filter(|shadow| shadow.inside)
        .map(|shadow| {
            let [r, g, b] = [0, 1, 2].map(|part| (shadow.color[part] * 255.0).round());
            let ([x, y], alpha) = (shadow.offset, shadow.color[3]);
            let (blur, spread) = (shadow.blur, shadow.spread);
            format!("inset {x}px {y}px {blur}px {spread}px rgba({r}, {g}, {b}, {alpha})")
        });
    let shadows: Vec<String> = shadows.collect();
    if !shadows.is_empty() {
        css.push(format!("box-shadow: {};", shadows.join(", ")));
    }
    Some(css.join(" "))
}

fn runs(looks: &Looks<'_>) -> Vec<[f64; 3]> {
    if looks.is("animation-name", "none") {
        return Vec::new();
    }
    let list = |property: &str| values::read(&looks.text(property));
    let numbers = |property: &str| -> Vec<f64> {
        let numbers = list(property).into_iter().filter_map(|value| match value {
            Value::Seconds(number) | Value::Number(number) => Some(number),
            Value::Word(word) if word == "infinite" => Some(f64::INFINITY),
            _ => None,
        });
        numbers.collect()
    };
    let (delays, counts) = (
        numbers("animation-delay"),
        numbers("animation-iteration-count"),
    );
    let of = |all: &[f64], index: usize, other: f64| {
        // A shorter list begins again.
        all.get(index % all.len().max(1)).copied().unwrap_or(other)
    };
    let times = numbers("animation-duration").into_iter().enumerate();
    times
        .map(|(index, time)| [of(&delays, index, 0.0), time, of(&counts, index, 1.0)])
        .collect()
}

fn same(a: &Letters, b: &Letters) -> bool {
    let at = 0..0;
    let of = |letters: &Letters| Letters {
        at: at.clone(),
        ..letters.clone()
    };
    of(a) == of(b)
}

fn key(id: NodeId) -> u64 {
    id.as_u64()
}

/// The drawing with the colour of the words around it, which it may use by name.
fn drawing(node: &Node, looks: &Looks<'_>) -> String {
    let [r, g, b, _] = looks.color("color").map(|part| (part * 255.0).round());
    let html = node.outer_html();
    let html = match html.contains("xmlns=") {
        true => html,
        false => html.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1),
    };
    html.replace("currentColor", &format!("rgb({r}, {g}, {b})"))
        .replace("currentcolor", &format!("rgb({r}, {g}, {b})"))
}
