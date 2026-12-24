//! From numbers to shapes and texts.

use std::f64::consts::TAU;
use std::fmt::Write;

use super::number::Scale;
use super::{Chart, ChartKind};
use crate::color::Rgba;
use crate::graphic::layout::Measure;
use crate::graphic::{Cap, Hold, Join, Node, NodeKind, Outline, Paint, Pin};
use crate::text::{Align, BOLD, TextContent};

/// Longer labels are cut.
const LABEL_CHARS: usize = 40;
/// This many lines of text would fill the shorter side, at the least.
const LEAST_LINES: f64 = 8.0;
/// Bars that race at once.
const RACERS: usize = 12;
/// How strong the lines of the grid are, and what does not stand out.
const FAINT: f64 = 0.18;
const BEHIND: f64 = 0.3;
const MUTED: f64 = 0.7;

#[derive(Clone, Copy)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Where a text is held: its left edge, middle or right edge, and the same from top to bottom.
type Held = (Hold, Hold);
const TOP_LEFT: Held = (Hold::Start, Hold::Start);
const LEFT: Held = (Hold::Start, Hold::Center);
const RIGHT: Held = (Hold::End, Hold::Center);
const MIDDLE: Held = (Hold::Center, Hold::Center);
const ABOVE: Held = (Hold::Center, Hold::End);
const BELOW: Held = (Hold::Center, Hold::Start);

struct Pen<'a> {
    chart: &'a Chart,
    /// Of the letters: that of the style, or less in a small box.
    size: f64,
    measure: Measure<'a>,
    grown: f64,
    from: usize,
    to: usize,
    by: f64,
    nodes: Vec<Node>,
}

fn faded(color: Rgba, by: f64) -> Rgba {
    Rgba {
        a: (f64::from(color.a) * by.clamp(0.0, 1.0)).round() as u8,
        ..color
    }
}

fn short(text: &str) -> String {
    let mut letters = text.chars();
    let start: String = letters.by_ref().take(LABEL_CHARS).collect();
    match letters.next() {
        Some(_) => start + "\u{2026}",
        None => start,
    }
}

/// Whole percents that add up to 100, by largest remainder.
fn percents(values: &[f64]) -> Vec<u32> {
    let total: f64 = values.iter().sum();
    if total <= 0.0 {
        return vec![0; values.len()];
    }
    let exact: Vec<f64> = values.iter().map(|v| v / total * 100.0).collect();
    let mut whole: Vec<u32> = exact.iter().map(|v| v.floor() as u32).collect();
    let mut order: Vec<usize> = (0..values.len()).collect();
    let rest = |i: &usize| exact[*i].fract();
    order.sort_by(|a, b| rest(b).total_cmp(&rest(a)));
    let left = 100_u32.saturating_sub(whole.iter().sum());
    for i in order.into_iter().take(left as usize) {
        whole[i] += 1;
    }
    whole
}

impl Chart {
    /// The shapes and texts of the chart in a box of this size. `grown` is how much of it is there,
    /// from 0 to 1.
    pub fn nodes(&self, size: [f64; 2], state: f64, grown: f64, measure: Measure<'_>) -> Vec<Node> {
        let (from, to, by) = self.between(state);
        let mut pen = Pen {
            chart: self,
            size: self.style.size.min(size[0].min(size[1]) / LEAST_LINES),
            measure,
            grown: grown.clamp(0.0, 1.0),
            from,
            to,
            by,
            nodes: Vec::new(),
        };
        let area = pen.frame(size);
        if area.w < 1.0 || area.h < 1.0 {
            return pen.nodes;
        }
        match self.kind {
            ChartKind::Bar => pen.bars(area),
            ChartKind::Line | ChartKind::Area => pen.lines(area),
            ChartKind::Donut => pen.donut(area),
            ChartKind::Progress => pen.progress(area),
            ChartKind::Number => pen.big_number(area),
            ChartKind::Table => pen.table(area),
            ChartKind::Scatter => pen.scatter(area),
            ChartKind::Race => pen.race(area),
        }
        pen.nodes
    }

    fn count(&self) -> usize {
        self.labels.len().max(1)
    }
}

impl Pen<'_> {
    fn size(&self) -> f64 {
        self.size
    }

    fn ink(&self) -> Rgba {
        self.chart.style.color
    }

    fn content(&self, text: &str, scale: f64) -> TextContent {
        let style = &*self.chart.style;
        let mut content = TextContent {
            size: (self.size * scale).max(1.0),
            align: Align::Left,
            spans: Vec::new(),
            char_animation: None,
            max_lines: None,
            ..style.clone()
        };
        text.clone_into(&mut content.text);
        content
    }

    fn measured(&self, text: &str, scale: f64, wrap: f64) -> [f64; 2] {
        if text.is_empty() {
            return [0.0, 0.0];
        }
        (self.measure)(&self.content(text, scale), 1.0, wrap)
    }

    fn width(&self, text: &str, scale: f64) -> f64 {
        self.measured(text, scale, f64::from(u16::MAX))[0]
    }

    fn put(&mut self, content: TextContent, x: f64, y: f64, held: Held, width: Option<f64>) {
        if content.text.is_empty() || content.color.a == 0 {
            return;
        }
        // With a width the box is placed by its corner.
        let x = match (width, held.0) {
            (Some(width), Hold::Center) => x - width / 2.0,
            (Some(width), Hold::End) => x - width,
            _ => x,
        };
        self.nodes.push(Node {
            x,
            y,
            width,
            pin: Pin {
                x: if width.is_some() { Hold::Start } else { held.0 },
                y: held.1,
            },
            ..Node::text(content)
        });
    }

    fn write(&mut self, text: &str, x: f64, y: f64, held: Held, scale: f64, strength: f64) {
        let mut content = self.content(text, scale);
        content.color = faded(content.color, strength);
        // One line, however narrow the chart is.
        let width = self.width(text, scale) + 1.0;
        content.align = match held.0 {
            Hold::End => Align::Right,
            Hold::Center => Align::Center,
            _ => Align::Left,
        };
        self.put(content, x, y, held, Some(width));
    }

    fn rectangle(&mut self, area: Area, radius: f64, color: Rgba) {
        if area.w <= 0.0 || area.h <= 0.0 || color.a == 0 {
            return;
        }
        let corner_radius = radius.min(area.w / 2.0).min(area.h / 2.0);
        self.nodes.push(Node {
            fill: Some(Paint::solid(color)),
            ..Node::new(NodeKind::Rectangle { corner_radius }).at(area.x, area.y, area.w, area.h)
        });
    }

    fn dot(&mut self, x: f64, y: f64, radius: f64, color: Rgba) {
        if radius <= 0.0 {
            return;
        }
        let side = radius * 2.0;
        self.nodes.push(Node {
            fill: Some(Paint::solid(color)),
            ..Node::new(NodeKind::Ellipse {}).at(x - radius, y - radius, side, side)
        });
    }

    fn path(&mut self, data: String, fill: Option<Rgba>, stroke: Option<(Rgba, f64, f64)>) {
        if data.is_empty() {
            return;
        }
        let stroke = stroke.map(|(color, width, drawn)| Outline {
            cap: Cap::Round,
            join: Join::Round,
            trim_end: drawn,
            ..Outline::new(color, width)
        });
        self.nodes.push(Node {
            fill: fill.map(Paint::solid),
            stroke,
            ..Node::new(NodeKind::Path {
                data,
                view: None,
                rule: crate::graphic::FillRule::NonZero,
            })
            .at(0.0, 0.0, 1.0, 1.0)
        });
    }

    fn hairline(&self) -> f64 {
        (self.size() / 16.0).max(1.0)
    }

    /// How far part `i` of `count` has come: they start one after the other.
    fn part_grown(&self, i: usize, count: usize) -> f64 {
        let after = match count {
            0 | 1 => 0.0,
            _ => i as f64 / (count - 1) as f64,
        };
        (self.grown * 1.5 - after * 0.5).clamp(0.0, 1.0)
    }

    fn value(&self, series: usize, i: usize) -> Option<f64> {
        let at = |state| {
            let values = self.chart.in_state(state, series);
            values.get(i).copied().flatten()
        };
        match (at(self.from), at(self.to)) {
            (Some(a), Some(b)) => Some(a + (b - a) * self.by),
            (a, b) => {
                if self.by < 0.5 {
                    a
                } else {
                    b
                }
            }
        }
    }

    /// The colour of a series, or of a label when there is only one series; weak when another one
    /// stands out.
    fn color(&self, index: usize, marked: usize) -> Rgba {
        let color = self.chart.color(index);
        match self.chart.highlight {
            Some(highlight) if highlight != marked => faded(color, BEHIND),
            _ => color,
        }
    }

    fn several(&self) -> bool {
        self.chart.series.len() > 1
    }

    /// Title, names of the series and source; what is left is for the chart.
    fn frame(&mut self, [w, h]: [f64; 2]) -> Area {
        let (chart, size) = (self.chart, self.size());
        let mut top = 0.0;
        if !chart.title.is_empty() {
            let mut content = self.content(&chart.title, 1.4);
            content.weight = content.weight.max(BOLD);
            let high = (self.measure)(&content, 1.0, w)[1];
            self.put(content, 0.0, 0.0, TOP_LEFT, Some(w));
            top += high + size * 0.6;
        }
        let mut bottom = h;
        if !chart.source.is_empty() {
            let high = self.measured(&chart.source, 0.65, w)[1];
            let mut content = self.content(&chart.source, 0.65);
            content.color = faded(content.color, MUTED);
            self.put(content, 0.0, h - high, TOP_LEFT, Some(w));
            bottom -= high + size * 0.5;
        }
        let names = match chart.kind {
            ChartKind::Bar | ChartKind::Line | ChartKind::Area | ChartKind::Scatter => {
                self.several()
            }
            _ => false,
        };
        if names {
            top = self.legend(top, w) + size * 0.6;
        }
        let mut names = chart.states.iter().map(|state| state.name.as_str());
        let some = names.any(|name| !name.is_empty()) || !chart.first_state.is_empty();
        if chart.kind != ChartKind::Race && !chart.states.is_empty() && some {
            let shown = if self.by < 0.5 { self.from } else { self.to };
            let name = short(chart.state_name(shown));
            let strength = (self.by - 0.5).abs() * 2.0;
            let strength = if self.from == self.to { 1.0 } else { strength };
            self.write(
                &name,
                w,
                top,
                (Hold::End, Hold::Start),
                1.0,
                strength * MUTED,
            );
            // The room is kept for a state without a name, so that nothing jumps.
            top += size * 1.6;
        }
        Area {
            x: 0.0,
            y: top,
            w,
            h: bottom - top,
        }
    }

    fn legend(&mut self, top: f64, w: f64) -> f64 {
        let (size, side) = (self.size(), self.size() * 0.6);
        let row = size * 1.3;
        let (mut x, mut y) = (0.0, top);
        for i in 0..self.chart.series.len() {
            let name = short(&self.chart.series[i].name);
            let wide = side * 1.5 + self.width(&name, 0.8);
            if x > 0.0 && x + wide > w {
                (x, y) = (0.0, y + row);
            }
            let color = self.color(i, i);
            let chip = Area {
                x,
                y: y + (row - side) / 2.0,
                w: side,
                h: side,
            };
            self.rectangle(chip, side * 0.2, color);
            self.write(&name, x + side * 1.5, y + row / 2.0, LEFT, 0.8, 1.0);
            x += wide + size;
        }
        y + row
    }

    // -------------------------------------------------------------------- axes

    /// The lowest and highest value in a state.
    fn span(&self, state: usize) -> (f64, f64) {
        let chart = self.chart;
        let zero = matches!(chart.kind, ChartKind::Bar | ChartKind::Area);
        let (mut low, mut high) = match zero {
            true => (0.0_f64, 0.0_f64),
            false => (f64::MAX, f64::MIN),
        };
        for i in 0..chart.count() {
            let (mut below, mut above) = (0.0, 0.0);
            for series in 0..chart.series.len() {
                let value = chart.in_state(state, series).get(i).copied().flatten();
                let Some(value) = value else { continue };
                if chart.stacked && zero {
                    below += value.min(0.0);
                    above += value.max(0.0);
                    (low, high) = (low.min(below), high.max(above));
                } else {
                    (low, high) = (low.min(value), high.max(value));
                }
            }
        }
        if low > high { (0.0, 1.0) } else { (low, high) }
    }

    fn scale_of(&self, state: usize) -> Scale {
        match self.chart.range {
            Some([low, high]) => Scale {
                low,
                high,
                ..Scale::around(low, high)
            },
            None => {
                let (low, high) = self.span(state);
                Scale::around(low, high)
            }
        }
    }

    /// The marks of the axis with how strong each is: those of the next state come as those of the
    /// last one go.
    fn marks(&self) -> (Scale, Vec<(f64, String, f64)>) {
        let (a, b) = (self.scale_of(self.from), self.scale_of(self.to));
        let scale = a.towards(b, self.by);
        let of = |own: Scale, strength: f64| {
            let marks = own.marks();
            let inside = marks.filter(move |v| {
                let slack = (scale.high - scale.low) * 1e-6;
                *v >= scale.low - slack && *v <= scale.high + slack
            });
            let number = &self.chart.number;
            inside.map(move |v| (v, number.mark(v, own.step), strength))
        };
        let marks = match a == b {
            true => of(a, 1.0).collect(),
            false => of(a, 1.0 - self.by).chain(of(b, self.by)).collect(),
        };
        (scale, marks)
    }

    /// The room for the marks beside an axis, which changes with it little by little.
    /// They take a part of `wide` at most: longer numbers are written smaller, by the second number.
    fn beside_axis(&self, wide: f64) -> (f64, f64) {
        let of = |state: usize| {
            let own = self.scale_of(state);
            let texts = own.marks().map(|v| self.chart.number.mark(v, own.step));
            texts
                .map(|text| self.width(&text, 0.75))
                .fold(0.0, f64::max)
        };
        let (a, b) = (of(self.from), of(self.to));
        let (own, most) = (a + (b - a) * self.by, wide * 0.4);
        (own.min(most), 0.75 * (most / own.max(1e-9)).min(1.0))
    }

    /// A small break at the start of an axis that does not begin at zero.
    fn cut_mark(&mut self, x: f64, y: f64, upright: bool) {
        let s = self.size() * 0.22;
        let steps = [(-1.0, 0.0), (-0.4, -1.0), (0.4, 1.0), (1.0, 0.0)];
        let mut data = String::new();
        for (i, (along, across)) in steps.into_iter().enumerate() {
            let (dx, dy) = match upright {
                true => (across * s, along * s),
                false => (along * s, across * s),
            };
            let letter = if i == 0 { 'M' } else { 'L' };
            let _ = write!(data, "{letter}{:.2} {:.2} ", x + dx, y + dy);
        }
        let line = (self.ink(), self.hairline() * 1.5, 1.0);
        self.path(data, None, Some(line));
    }

    /// Writes the labels below the chart: on one line, on two, or only some of them, so that they
    /// never meet.
    fn labels_below(&mut self, area: Area) -> f64 {
        let labels: Vec<String> = self.chart.labels.iter().map(|text| short(text)).collect();
        if labels.is_empty() {
            return 0.0;
        }
        let slot = area.w / labels.len() as f64;
        let room = slot * 0.92;
        let widest = labels.iter().map(|text| self.width(text, 0.75));
        let widest = widest.fold(0.0, f64::max);
        let line = self.measured("0", 0.75, room.max(1.0))[1];
        let two = || {
            labels.iter().all(|text| {
                let [w, h] = self.measured(text, 0.75, room);
                w <= room + 0.5 && h <= line * 2.2
            })
        };
        let (every, wrap) = if widest <= room {
            (1, false)
        } else if two() {
            (1, true)
        } else {
            let every = ((widest + self.size() * 0.4) / slot).ceil();
            (every.max(1.0) as usize, false)
        };
        let high = if wrap { line * 2.0 } else { line };
        let top = area.y + area.h - high;
        for (i, text) in labels.iter().enumerate().step_by(every) {
            let x = area.x + slot * (i as f64 + 0.5);
            if wrap {
                let mut content = self.content(text, 0.75);
                content.align = Align::Center;
                content.color = faded(content.color, MUTED);
                self.put(content, x, top, BELOW, Some(room));
            } else {
                self.write(text, x, top, BELOW, 0.75, MUTED);
            }
        }
        high + self.size() * 0.4
    }

    /// The grid with its marks for values from bottom to top. Returns the room inside.
    fn upright(&mut self, area: Area, cut: bool) -> (Area, Scale) {
        let (scale, marks) = self.marks();
        let size = self.size();
        let (beside, letters) = self.beside_axis(area.w);
        let left = (beside + size * 0.5).min(area.w * 0.5);
        let plot = Area {
            x: area.x + left,
            w: area.w - left,
            ..area
        };
        let below = self.labels_below(plot);
        let head = size * 0.5;
        let plot = Area {
            y: plot.y + head,
            h: (plot.h - below - head).max(0.0),
            ..plot
        };
        let line = self.hairline();
        for (value, text, strength) in marks {
            let y = plot.y + plot.h * (1.0 - scale.part(value));
            let strong = if value == 0.0 { MUTED } else { FAINT };
            let color = faded(self.ink(), strong * strength);
            let across = Area {
                y: y - line / 2.0,
                h: line,
                ..plot
            };
            self.rectangle(across, 0.0, color);
            let x = plot.x - size * 0.4;
            self.write(&text, x, y, RIGHT, letters, MUTED * strength);
        }
        if cut && (scale.low > 0.0 || scale.high < 0.0) {
            self.cut_mark(plot.x, plot.y + plot.h - size * 0.5, true);
        }
        (plot, scale)
    }

    // -------------------------------------------------------------------- bars

    fn bars(&mut self, area: Area) {
        if self.chart.horizontal {
            return self.bars_across(area);
        }
        let (plot, scale) = self.upright(area, true);
        let slot = plot.w / self.chart.count() as f64;
        for (i, series, low, high, end) in self.pieces() {
            let (at, wide) = self.lane(slot, i, series);
            let [low, high] = [low, high].map(|v| plot.y + plot.h * (1.0 - scale.part(v)));
            let bar = Area {
                x: plot.x + at,
                y: high.min(low),
                w: wide,
                h: (high - low).abs(),
            };
            let marked = if self.several() { series } else { i };
            let color = self.color(series, marked);
            self.rectangle(bar, self.rounding(wide), color);
            let Some(end) = end else { continue };
            let text = self.chart.number.write(end);
            if self.width(&text, 0.7) <= wide.max(slot * 0.95 / self.lanes() as f64) {
                let gap = self.size() * 0.15;
                let (y, held) = match end < 0.0 {
                    true => (bar.y + bar.h + gap, BELOW),
                    false => (bar.y - gap, ABOVE),
                };
                self.write(&text, bar.x + wide / 2.0, y, held, 0.7, 1.0);
            }
        }
    }

    fn rounding(&self, wide: f64) -> f64 {
        match self.chart.stacked {
            true => 0.0,
            false => (wide * 0.12).min(self.size() * 0.25),
        }
    }

    /// Bars beside each other in one slot.
    fn lanes(&self) -> usize {
        match self.chart.stacked {
            true => 1,
            false => self.chart.series.len(),
        }
    }

    fn lane(&self, slot: f64, i: usize, series: usize) -> (f64, f64) {
        let lanes = self.lanes();
        let lane = series.min(lanes - 1) as f64;
        let wide = slot * 0.72 / lanes as f64;
        let gap = if lanes > 1 { wide * 0.08 } else { 0.0 };
        (
            slot * (i as f64 + 0.14) + wide * lane + gap / 2.0,
            wide - gap,
        )
    }

    /// Every bar: its label, series, where it begins and ends, and the number to write at its end.
    fn pieces(&self) -> Vec<(usize, usize, f64, f64, Option<f64>)> {
        let chart = self.chart;
        let mut pieces = Vec::new();
        for i in 0..chart.count() {
            let grown = self.part_grown(i, chart.count());
            let (mut below, mut above) = (0.0, 0.0);
            let first = pieces.len();
            for series in 0..chart.series.len() {
                let Some(value) = self.value(series, i) else {
                    continue;
                };
                let value = value * grown;
                if !chart.stacked {
                    let end = chart.values.then_some(value);
                    pieces.push((i, series, 0.0, value, end));
                    continue;
                }
                let base = if value < 0.0 { &mut below } else { &mut above };
                pieces.push((i, series, *base, *base + value, None));
                *base += value;
            }
            // One number for the whole stack, where all of it goes the same way.
            let total = if below == 0.0 { above } else { below };
            if chart.stacked
                && chart.values
                && (below == 0.0 || above == 0.0)
                && let Some(last) = pieces[first..].last_mut()
            {
                last.4 = Some(total);
            }
        }
        pieces
    }

    fn bars_across(&mut self, area: Area) {
        let size = self.size();
        let labels: Vec<String> = self.chart.labels.iter().map(|text| short(text)).collect();
        let slot = area.h / self.chart.count() as f64;
        let widest = labels.iter().map(|text| self.width(text, 0.75));
        let left = widest.fold(0.0, f64::max).min(area.w * 0.35);
        let (scale, marks) = self.marks();
        let line = self.hairline();
        let below = size * 1.3;
        let numbers = match self.chart.values {
            true => {
                let ends = self.pieces().into_iter().filter_map(|piece| piece.4);
                let ends = ends.map(|end| self.width(&self.chart.number.write(end), 0.7));
                ends.fold(0.0, f64::max) + size * 0.3
            }
            false => size * 0.5,
        };
        let plot = Area {
            x: area.x + left + size * 0.5,
            y: area.y,
            w: (area.w - left - size * 0.5 - numbers).max(0.0),
            h: (area.h - below).max(0.0),
        };
        let slot = slot * plot.h / area.h;
        // Numbers that would touch are left out; the lines stay.
        let mut free = f64::MIN;
        for (value, text, strength) in marks {
            let x = plot.x + plot.w * scale.part(value);
            let strong = if value == 0.0 { MUTED } else { FAINT };
            let up = Area {
                x: x - line / 2.0,
                w: line,
                ..plot
            };
            self.rectangle(up, 0.0, faded(self.ink(), strong * strength));
            let half = self.width(&text, 0.75) / 2.0;
            if x - half > free {
                let y = plot.y + plot.h + size * 0.3;
                self.write(&text, x, y, BELOW, 0.75, MUTED * strength);
                if strength > 0.5 {
                    free = x + half + size * 0.2;
                }
            }
        }
        let high = self.measured("0", 0.75, area.w)[1];
        let every = (high / slot.max(0.01)).ceil().max(1.0) as usize;
        for (i, text) in labels.iter().enumerate().step_by(every) {
            let y = plot.y + slot * (i as f64 + 0.5);
            let mut content = self.content(text, 0.75);
            content.align = Align::Right;
            content.color = faded(content.color, MUTED);
            let lines = (slot * every as f64 / high).floor().clamp(1.0, 3.0);
            content.max_lines = Some(lines as u16);
            self.put(content, plot.x - size * 0.4, y, RIGHT, Some(left + 1.0));
        }
        if scale.low > 0.0 || scale.high < 0.0 {
            self.cut_mark(plot.x + size * 0.5, plot.y + plot.h, false);
        }
        for (i, series, low, high, end) in self.pieces() {
            let (at, wide) = self.lane(slot, i, series);
            let [low, high] = [low, high].map(|v| plot.x + plot.w * scale.part(v));
            let bar = Area {
                x: low.min(high),
                y: plot.y + at,
                w: (high - low).abs(),
                h: wide,
            };
            let marked = if self.several() { series } else { i };
            let color = self.color(series, marked);
            self.rectangle(bar, self.rounding(wide), color);
            let Some(end) = end else { continue };
            let text = self.chart.number.write(end);
            if high_enough(wide, self.measured(&text, 0.7, area.w)[1]) {
                let gap = size * 0.2;
                let (x, held) = match end < 0.0 {
                    true => (bar.x - gap, RIGHT),
                    false => (bar.x + bar.w + gap, LEFT),
                };
                self.write(&text, x, bar.y + wide / 2.0, held, 0.7, 1.0);
            }
        }
    }

    // -------------------------------------------------------------------- lines

    fn lines(&mut self, area: Area) {
        let chart = self.chart;
        let filled = chart.kind == ChartKind::Area;
        let (plot, scale) = self.upright(area, filled);
        let count = chart.count();
        let slot = plot.w / count as f64;
        let x = |i: usize| plot.x + slot * (i as f64 + 0.5);
        let y = |v: f64| plot.y + plot.h * (1.0 - scale.part(v));
        let mut below = vec![0.0; count];
        let width = self.size() * 0.13;
        for series in 0..chart.series.len() {
            let color = match self.several() {
                true => self.color(series, series),
                false => chart.color(series),
            };
            let mut runs: Vec<Vec<(f64, f64, f64)>> = vec![Vec::new()];
            for (i, base) in below.iter_mut().enumerate() {
                let value = self.value(series, i);
                let value = match filled && chart.stacked {
                    // A gap in a stack would let everything above it fall.
                    true => Some(value.unwrap_or(0.0)),
                    false => value,
                };
                let Some(value) = value else {
                    if runs.last().is_some_and(|run| !run.is_empty()) {
                        runs.push(Vec::new());
                    }
                    continue;
                };
                let value = if filled { value * self.grown } else { value };
                let from = if chart.stacked && filled { *base } else { 0.0 };
                if chart.stacked && filled {
                    *base += value;
                }
                if let Some(run) = runs.last_mut() {
                    run.push((x(i), y(from + value), y(from)));
                }
            }
            for run in runs.iter().filter(|run| !run.is_empty()) {
                let mut data = String::new();
                for (i, (x, y, _)) in run.iter().enumerate() {
                    let letter = if i == 0 { 'M' } else { 'L' };
                    let _ = write!(data, "{letter}{x:.2} {y:.2} ");
                }
                if filled {
                    let mut closed = data.clone();
                    for (x, _, base) in run.iter().rev() {
                        let _ = write!(closed, "L{x:.2} {base:.2} ");
                    }
                    closed.push('Z');
                    let strength = if chart.stacked { 0.85 } else { 0.35 };
                    self.path(closed, Some(faded(color, strength)), None);
                }
                if let [(x, y, _)] = run[..] {
                    // A lone value has no line.
                    self.dot(x, y, width * 1.2 * self.grown, color);
                } else {
                    let drawn = if filled { 1.0 } else { self.grown };
                    self.path(data, None, Some((color, width, drawn)));
                }
            }
            if !(chart.stacked && filled) {
                self.points(series, color, &x, &y);
            }
        }
    }

    /// The value that stands out on the only line, and numbers beside the points when they are asked
    /// for.
    fn points(
        &mut self,
        series: usize,
        color: Rgba,
        x: &dyn Fn(usize) -> f64,
        y: &dyn Fn(f64) -> f64,
    ) {
        let chart = self.chart;
        let count = chart.count();
        let gap = self.size() * 0.35;
        let mut free = f64::MIN;
        for i in 0..count {
            let Some(value) = self.value(series, i) else {
                continue;
            };
            let marked = !self.several() && chart.highlight == Some(i);
            // Once the line has come this far.
            let reached = i as f64 / (count.max(2) - 1) as f64;
            if self.grown < reached || !(marked || chart.values) {
                continue;
            }
            let shown = if chart.kind == ChartKind::Area {
                value * self.grown
            } else {
                value
            };
            let (x, y) = (x(i), y(shown));
            if marked {
                self.dot(x, y, self.size() * 0.28, color);
            }
            let text = chart.number.write(value);
            let half = self.width(&text, 0.7) / 2.0;
            if x - half > free || marked {
                self.write(&text, x, y - gap, ABOVE, 0.7, 1.0);
                free = x + half + self.size() * 0.2;
            }
        }
    }

    fn scatter(&mut self, area: Area) {
        let chart = self.chart;
        let count = chart.count();
        let at = |series: usize, i: usize| match chart.series[series].x.is_empty() {
            true => Some(i as f64),
            false => chart.series[series].x.get(i).copied().flatten(),
        };
        let all = (0..chart.series.len()).flat_map(|s| (0..count).filter_map(move |i| at(s, i)));
        let (low, high) = all.fold((f64::MAX, f64::MIN), |(low, high), v| {
            (low.min(v), high.max(v))
        });
        let across = match low <= high {
            true => Scale::around(low, high),
            false => Scale::around(0.0, 1.0),
        };
        let size = self.size();
        let (scale, marks) = self.marks();
        let (beside, letters) = self.beside_axis(area.w);
        let left = (beside + size * 0.5).min(area.w * 0.5);
        let plot = Area {
            x: area.x + left,
            y: area.y + size * 0.5,
            w: (area.w - left - size * 0.5).max(0.0),
            h: (area.h - size * 1.8).max(0.0),
        };
        let line = self.hairline();
        for (value, text, strength) in marks {
            let y = plot.y + plot.h * (1.0 - scale.part(value));
            let grid = Area {
                y: y - line / 2.0,
                h: line,
                ..plot
            };
            self.rectangle(grid, 0.0, faded(self.ink(), FAINT * strength));
            self.write(
                &text,
                plot.x - size * 0.4,
                y,
                RIGHT,
                letters,
                MUTED * strength,
            );
        }
        let plain = super::NumberFormat::default();
        let mut free = f64::MIN;
        for value in across.marks() {
            let x = plot.x + plot.w * across.part(value);
            let grid = Area {
                x: x - line / 2.0,
                w: line,
                ..plot
            };
            self.rectangle(grid, 0.0, faded(self.ink(), FAINT));
            let text = plain.mark(value, across.step);
            let half = self.width(&text, 0.75) / 2.0;
            if x - half > free {
                let y = plot.y + plot.h + size * 0.3;
                self.write(&text, x, y, BELOW, 0.75, MUTED);
                free = x + half + size * 0.2;
            }
        }
        for series in 0..chart.series.len() {
            for i in 0..count {
                let (Some(v), Some(x)) = (self.value(series, i), at(series, i)) else {
                    continue;
                };
                let marked = if self.several() { series } else { i };
                let color = faded(self.color(series, marked), 0.85);
                let x = plot.x + plot.w * across.part(x);
                let y = plot.y + plot.h * (1.0 - scale.part(v));
                let radius = size * 0.25 * self.part_grown(i, count);
                self.dot(x, y, radius, color);
            }
        }
    }

    // -------------------------------------------------------------------- parts of a whole

    fn donut(&mut self, area: Area) {
        let chart = self.chart;
        let count = chart.count();
        let values: Vec<f64> = (0..count)
            .map(|i| self.value(0, i).unwrap_or(0.0))
            .collect();
        let total: f64 = values.iter().sum();
        let size = self.size();
        let shares = percents(&values);
        let texts: Vec<(String, String)> = (0..chart.labels.len())
            .map(|i| {
                let share = format!("{} %", shares[i]);
                let own = match chart.values {
                    true => format!("{}  {share}", chart.number.write(values[i])),
                    false => share,
                };
                (short(&chart.labels[i]), own)
            })
            .collect();
        let names = texts.iter().map(|(name, _)| self.width(name, 0.8));
        let names = names.fold(0.0, f64::max);
        let numbers = texts.iter().map(|(_, own)| self.width(own, 0.8));
        let numbers = numbers.fold(0.0, f64::max);
        let list = match texts.is_empty() {
            true => 0.0,
            false => (size * 2.4 + names + numbers).min(area.w * 0.6),
        };
        let side = area.h.min(area.w - list).max(0.0);
        let (radius, inner) = (side / 2.0, side * 0.3);
        let center = [area.x + side / 2.0, area.y + area.h / 2.0];
        let mut from = -0.25;
        for (i, value) in values.iter().enumerate() {
            let turn = match total > 0.0 {
                true => value / total * self.grown,
                false => 0.0,
            };
            if turn > 0.0 && radius > 0.0 {
                let ring = ring(center, radius, inner, from, turn);
                let color = self.color(i, i);
                self.path(ring, Some(color), None);
            }
            from += turn;
        }
        if chart.values && total > 0.0 {
            let text = chart.number.write(total * self.grown);
            let scale = (inner * 1.6 / self.width(&text, 1.0).max(1.0)).min(1.6);
            self.write(&text, center[0], center[1], MIDDLE, scale, 1.0);
        }
        let row = (area.h / texts.len().max(1) as f64).min(size * 1.6);
        if row < size * 0.7 {
            // Too many to be read.
            return;
        }
        let top = area.y + (area.h - row * texts.len() as f64) / 2.0;
        for (i, (name, own)) in texts.iter().enumerate() {
            let (x, y) = (area.x + side + size, top + row * (i as f64 + 0.5));
            let strength = self.part_grown(i, count);
            let chip = Area {
                x,
                y: y - size * 0.3,
                w: size * 0.6,
                h: size * 0.6,
            };
            let color = faded(self.color(i, i), strength);
            self.rectangle(chip, size * 0.12, color);
            self.write(name, x + size, y, LEFT, 0.8, strength);
            self.write(own, area.x + side + list, y, RIGHT, 0.8, strength);
        }
    }

    fn progress(&mut self, area: Area) {
        let chart = self.chart;
        let value = self.value(0, 0).unwrap_or(0.0) * self.grown;
        let (low, high) = chart.range.map_or((0.0, 100.0), |[low, high]| (low, high));
        let text = match chart.range {
            None => format!("{} %", chart.number.write(value).trim_end_matches(" %")),
            Some(_) => chart.number.write(value),
        };
        let scale = 2.0;
        let words = self.measured(&text, scale, area.w)[1];
        let thick = self.size() * 0.7;
        let gap = self.size() * 0.4;
        let top = area.y + ((area.h - words - gap - thick) / 2.0).max(0.0);
        self.write(&text, area.x, top, TOP_LEFT, scale, 1.0);
        if let Some(label) = chart.labels.first() {
            let y = top + words * 0.7;
            self.write(&short(label), area.x + area.w, y, RIGHT, 0.9, MUTED);
        }
        let track = Area {
            y: top + words + gap,
            h: thick,
            ..area
        };
        self.rectangle(track, thick / 2.0, faded(self.ink(), FAINT));
        let part = ((value - low) / (high - low)).clamp(0.0, 1.0);
        let done = Area {
            w: area.w * part,
            ..track
        };
        self.rectangle(done, thick / 2.0, chart.color(0));
    }

    fn big_number(&mut self, area: Area) {
        let chart = self.chart;
        let last = (0..chart.count())
            .rev()
            .find_map(|i| Some((i, self.value(0, i)?)));
        let Some((at, value)) = last else { return };
        let size = self.size();
        // As wide as the finished number, so that it does not jump while it counts.
        let full = self.width(&chart.number.write(value), 1.0).max(1.0);
        let scale = (area.w / full).min(area.h / size / 2.2).clamp(0.5, 5.0);
        let text = chart.number.write(value * self.grown);
        let high = self.measured(&text, scale, f64::from(u16::MAX))[1];
        self.write(&text, area.x, area.y, TOP_LEFT, scale, 1.0);
        let before = (0..at).rev().find_map(|i| Some((i, self.value(0, i)?)));
        let Some((earlier, before)) = before.filter(|(_, before)| *before != 0.0) else {
            return;
        };
        let change = (value - before) / before.abs() * 100.0;
        let strength = ((self.grown - 0.6) / 0.4).clamp(0.0, 1.0);
        let y = area.y + high + size * 0.8;
        let mut x = area.x;
        if change != 0.0 {
            let (s, up) = (size * 0.35, if change > 0.0 { -1.0 } else { 1.0 });
            let data = format!(
                "M{:.2} {:.2} L{:.2} {:.2} L{:.2} {:.2} Z",
                x,
                y - up * s * 0.8,
                x + s * 2.0,
                y - up * s * 0.8,
                x + s,
                y + up * s * 0.8
            );
            self.path(data, Some(faded(self.ink(), strength)), None);
            x += size;
        }
        let part = super::NumberFormat {
            decimals: Some(u8::from(change.abs() < 10.0)),
            decimal_comma: chart.number.decimal_comma,
            ..super::NumberFormat::default()
        };
        let since = chart.labels.get(earlier).map(|label| short(label));
        let since = since.map_or(String::new(), |label| format!(" since {label}"));
        let text = format!("{} %{since}", part.write(change.abs()));
        self.write(&text, x, y, LEFT, 0.9, strength * MUTED);
    }

    // -------------------------------------------------------------------- lists

    fn table(&mut self, area: Area) {
        let chart = self.chart;
        let (rows, size) = (chart.count(), self.size());
        let high = (area.h / (rows + 1) as f64).min(size * 1.9);
        let scale = (high / (size * 1.5)).min(0.85);
        let columns = chart.series.len();
        let names = chart
            .labels
            .iter()
            .map(|text| self.width(&short(text), scale));
        let names = names.fold(0.0, f64::max).min(area.w * 0.5) + size * 0.5;
        let column = (area.w - names) / columns as f64;
        let right = |series: usize| area.x + names + column * (series + 1) as f64;
        for (i, series) in chart.series.iter().enumerate() {
            let y = area.y + high / 2.0;
            self.write(&short(&series.name), right(i), y, RIGHT, scale, MUTED);
        }
        for i in 0..rows {
            let strength = self.part_grown(i, rows);
            let top = area.y + high * (i + 1) as f64;
            let row = Area {
                y: top,
                h: high,
                ..area
            };
            if chart.highlight == Some(i) && !self.several() {
                let color = faded(chart.color(0), 0.3 * strength);
                self.rectangle(row, size * 0.15, color);
            }
            let line = Area {
                h: self.hairline(),
                ..row
            };
            self.rectangle(line, 0.0, faded(self.ink(), FAINT * strength));
            let y = top + high / 2.0;
            if let Some(label) = chart.labels.get(i) {
                self.write(&short(label), area.x, y, LEFT, scale, strength);
            }
            for series in 0..columns {
                let value = self.value(series, i);
                let text = value.map_or("\u{2013}".into(), |v| chart.number.write(v));
                self.write(&text, right(series), y, RIGHT, scale, strength);
            }
        }
    }

    /// The place of every label when they are in order of size.
    fn ranks(&self, state: usize) -> Vec<usize> {
        let values = self.chart.in_state(state, 0);
        let value = |i: usize| values.get(i).copied().flatten().unwrap_or(f64::MIN);
        let mut order: Vec<usize> = (0..self.chart.count()).collect();
        order.sort_by(|a, b| value(*b).total_cmp(&value(*a)));
        let mut ranks = vec![0; order.len()];
        for (place, i) in order.into_iter().enumerate() {
            ranks[i] = place;
        }
        ranks
    }

    fn race(&mut self, area: Area) {
        let (chart, size) = (self.chart, self.size());
        let count = chart.count();
        let (a, b) = (self.ranks(self.from), self.ranks(self.to));
        let shown = ((area.h / (size * 1.5)) as usize)
            .clamp(1, RACERS)
            .min(count);
        let slot = area.h / shown as f64;
        let names = chart
            .labels
            .iter()
            .map(|text| self.width(&short(text), 0.8));
        let names = names.fold(0.0, f64::max).min(area.w * 0.35);
        let values: Vec<f64> = (0..count)
            .map(|i| self.value(0, i).unwrap_or(0.0).max(0.0))
            .collect();
        let most = values.iter().copied().fold(0.0, f64::max);
        let widest = self.width(&chart.number.write(most), 0.8);
        let plot = Area {
            x: area.x + names + size * 0.5,
            w: (area.w - names - widest - size).max(0.0),
            ..area
        };
        // Those that overtake are drawn over those that fall back.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|i| std::cmp::Reverse(b[*i]));
        for i in order {
            let place = a[i] as f64 + (b[i] as f64 - a[i] as f64) * self.by;
            let strength = (shown as f64 - place).clamp(0.0, 1.0) * self.part_grown(i, count);
            if strength <= 0.0 {
                continue;
            }
            let part = if most > 0.0 { values[i] / most } else { 0.0 };
            let bar = Area {
                x: plot.x,
                y: plot.y + slot * (place + 0.12),
                w: plot.w * part * self.grown,
                h: slot * 0.76,
            };
            let color = faded(self.color(i, i), strength);
            self.rectangle(bar, size * 0.15, color);
            let y = bar.y + bar.h / 2.0;
            if let Some(label) = chart.labels.get(i) {
                let x = plot.x - size * 0.35;
                self.write(&short(label), x, y, RIGHT, 0.8, strength);
            }
            let text = chart.number.write(values[i] * self.grown);
            let x = bar.x + bar.w + size * 0.3;
            self.write(&text, x, y, LEFT, 0.8, strength);
        }
        let now = if self.by < 0.5 { self.from } else { self.to };
        let name = short(chart.state_name(now));
        let corner = (Hold::End, Hold::End);
        let (x, y) = (area.x + area.w, area.y + area.h);
        self.write(&name, x, y, corner, 2.2, BEHIND * self.grown);
    }
}

fn high_enough(room: f64, text: f64) -> bool {
    room >= text * 0.75
}

/// A part of a ring, in turns from the right and clockwise.
fn ring([x, y]: [f64; 2], outer: f64, inner: f64, from: f64, turn: f64) -> String {
    let at = |radius: f64, turn: f64| {
        let (sin, cos) = (turn * TAU).sin_cos();
        (x + radius * cos, y + radius * sin)
    };
    // An arc from a point to itself is nothing, so a ring is made of pieces.
    let pieces = (turn * 3.0).ceil().max(1.0) as u32;
    let step = turn / f64::from(pieces);
    let (ox, oy) = at(outer, from);
    let mut data = format!("M{ox:.3} {oy:.3} ");
    for i in 1..=pieces {
        let (px, py) = at(outer, from + step * f64::from(i));
        let _ = write!(data, "A{outer:.3} {outer:.3} 0 0 1 {px:.3} {py:.3} ");
    }
    let (ix, iy) = at(inner, from + turn);
    let _ = write!(data, "L{ix:.3} {iy:.3} ");
    for i in (0..pieces).rev() {
        let (px, py) = at(inner, from + step * f64::from(i));
        let _ = write!(data, "A{inner:.3} {inner:.3} 0 0 0 {px:.3} {py:.3} ");
    }
    data.push('Z');
    data
}
