//! From laid out letters to a picture.

use reframe_frame::Frame;

use super::layout::{Item, Mark};
use super::pieces::{self, Moved, Piece, Pieces};
use super::raster::Mask;
use super::{
    Background, Gradient, MAX_CANVAS_PIXELS, MAX_CANVAS_SIDE, MAX_TEXT_BYTES, Rect, RenderedText,
    TextAnimation, TextEngine, TextStyle, element_state,
};
use crate::error::{FxError, check_range};
use crate::pixels::unpremultiply;

#[derive(Clone, Copy)]
pub(super) struct Extent {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Extent {
    pub fn empty() -> Extent {
        Extent {
            x0: f32::MAX,
            y0: f32::MAX,
            x1: f32::MIN,
            y1: f32::MIN,
        }
    }

    fn of([x0, y0, x1, y1]: [f32; 4]) -> Extent {
        Extent { x0, y0, x1, y1 }
    }

    /// Whether a picture of it, with room for outlines and shadows, can be made.
    fn fits(&self) -> bool {
        let (w, h) = (f64::from(self.x1 - self.x0), f64::from(self.y1 - self.y0));
        let sides = w <= MAX_CANVAS_SIDE / 2.0 && h <= MAX_CANVAS_SIDE / 2.0;
        sides && w * h <= MAX_CANVAS_PIXELS as f64 / 4.0
    }

    fn is_empty(&self) -> bool {
        self.x0 > self.x1 || self.y0 > self.y1
    }

    pub fn add(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.x0 = self.x0.min(x0);
        self.y0 = self.y0.min(y0);
        self.x1 = self.x1.max(x1);
        self.y1 = self.y1.max(y1);
    }

    fn union(&mut self, o: Extent) {
        if !o.is_empty() {
            self.add(o.x0, o.y0, o.x1, o.y1);
        }
    }

    fn grown(self, by: f32) -> Extent {
        if self.is_empty() {
            return self;
        }
        Extent {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }

    fn shifted(self, dx: f32, dy: f32) -> Extent {
        if self.is_empty() {
            return self;
        }
        Extent {
            x0: self.x0 + dx,
            y0: self.y0 + dy,
            x1: self.x1 + dx,
            y1: self.y1 + dy,
        }
    }
}

/// What the letters are filled with, unless they have a colour of their own.
enum Ink<'a> {
    Plain([u8; 4]),
    Gradient(&'a Gradient, Extent),
}

impl Ink<'_> {
    /// The colour at a pixel of the layout.
    fn at(&self, x: f32, y: f32) -> [u8; 4] {
        match self {
            Ink::Plain(color) => *color,
            Ink::Gradient(gradient, area) => gradient.at(
                (x - area.x0) / (area.x1 - area.x0).max(1.0),
                (y - area.y0) / (area.y1 - area.y0).max(1.0),
            ),
        }
    }
}

type Canvas = Vec<[f32; 4]>;

/// Composites one colour over a premultiplied pixel (0..255 scale).
fn put(px: &mut [f32; 4], color: [u8; 4], coverage: f32) {
    let alpha = coverage * f32::from(color[3]) / 255.0;
    if alpha <= 0.0 {
        return;
    }
    let rest = 1.0 - alpha;
    for c in 0..3 {
        px[c] = f32::from(color[c]) * alpha + px[c] * rest;
    }
    px[3] = 255.0 * alpha + px[3] * rest;
}

fn over(canvas: &mut Canvas, mask: &Mask, color: [u8; 4]) {
    for (px, coverage) in canvas.iter_mut().zip(&mask.a) {
        put(px, color, *coverage);
    }
}

pub(super) fn check_text(text: &str) -> Result<(), FxError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(FxError::bad_param(
            "text",
            format!("is {} bytes; the limit is {MAX_TEXT_BYTES}", text.len()),
        ));
    }
    Ok(())
}

/// How strongly the letters on a mark are shown, on average.
fn strength(mark: &Mark, items: &[Item], moved: &[Moved]) -> f32 {
    let on = |item: &&Item| mark.letters.contains(&item.letter);
    let count = items.iter().filter(on).count();
    let shown = moved.iter().filter(|m| mark.letters.contains(&m.letter));
    shown.map(|m| m.alpha).sum::<f32>() / count.max(1) as f32
}

impl TextEngine {
    /// Renders with per-element animation at `progress` (`0.0..=1.0`). The canvas is padded for
    /// the largest possible displacement, so its size is the same at every progress value.
    pub fn render_animated(
        &mut self,
        style: &TextStyle,
        text: &str,
        animation: &TextAnimation,
        progress: f32,
    ) -> Result<RenderedText, FxError> {
        animation.validate()?;
        check_range("progress", f64::from(progress), 0.0, 1.0)?;
        let at = |index: usize, count: usize| -> Piece {
            element_state(animation, index, count, progress).piece(style.size)
        };
        let moving = Pieces {
            unit: animation.unit,
            at: &at,
        };
        self.draw(style, text, &[moving], true)
    }

    /// `padded` makes room for every movement of a [`TextAnimation`], not only for those now.
    pub(super) fn draw(
        &mut self,
        style: &TextStyle,
        text: &str,
        moving: &[Pieces<'_>],
        padded: bool,
    ) -> Result<RenderedText, FxError> {
        style.validate()?;
        check_text(text)?;
        let lay = self.layout(style, text)?;
        let m = lay.metrics;
        let moved = pieces::place(&lay, moving);

        let mut rest = Extent::empty();
        if m.lines > 0 {
            rest.add(0.0, 0.0, m.width, m.height);
        }
        for item in &lay.items {
            rest.union(pieces::extent(&item.bm, item.matrix));
        }
        for mark in &lay.marks {
            let padding = style
                .highlight_of(mark.span)
                .map_or(0.0, |box_| box_.padding);
            rest.union(Extent::of(mark.place).grown(padding.ceil()));
        }
        let mut content = rest;
        if !padded {
            for letter in &moved {
                content.union(letter.extent());
            }
            if !content.fits() {
                // Letters that fly this far are cut off.
                content = rest;
            }
        }
        let strokes = || style.stroke.iter().chain(&style.outlines);
        let wide: f32 = strokes().map(|s| s.width.max(0.0)).sum();
        let around = |content: Extent| {
            let mut outer = content;
            let mut shape = content;
            if wide > 0.0 {
                shape = shape.grown(wide.ceil() + 1.0);
                outer.union(shape);
            }
            if let Some(s) = style.shadow {
                let reach = (s.blur * 3.0).ceil() + 1.0;
                outer.union(shape.shifted(s.dx.round(), s.dy.round()).grown(reach));
            }
            if let Some(b) = style.background {
                let text_box = Extent::of([0.0, 0.0, m.width, m.height]);
                outer.union(text_box.grown(b.padding.ceil()));
            }
            outer
        };
        let mut outer = around(content);
        if padded {
            outer = outer.grown((style.size + 0.25 * m.width).ceil());
        }
        if outer.is_empty() {
            outer.add(0.0, 0.0, 1.0, 1.0);
        }
        let (x0, y0) = (f64::from(outer.x0.floor()), f64::from(outer.y0.floor()));
        let (x1, y1) = (f64::from(outer.x1.ceil()), f64::from(outer.y1.ceil()));
        let (cw, ch) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        if cw > MAX_CANVAS_SIDE
            || ch > MAX_CANVAS_SIDE
            || (cw as u64) * (ch as u64) > MAX_CANVAS_PIXELS
        {
            return Err(FxError::bad_param(
                "text",
                format!("renders to {cw} x {ch} pixels, over the limit"),
            ));
        }
        let (w, h) = (cw as usize, ch as usize);
        let origin = ((-x0) as i32, (-y0) as i32);
        let at_rest = match padded || moving.is_empty() {
            true => outer,
            false => around(rest),
        };
        let at_rest = Rect {
            x: at_rest.x0.floor() as i32 + origin.0,
            y: at_rest.y0.floor() as i32 + origin.1,
            width: (at_rest.x1.ceil() - at_rest.x0.floor()).max(1.0) as u32,
            height: (at_rest.y1.ceil() - at_rest.y0.floor()).max(1.0) as u32,
        };

        let mut fill = Mask::new(w, h);
        for letter in &moved {
            fill.draw(letter, origin);
        }
        let ink_box = fill.bounds(0.0).map(|(a, b, c, d)| Rect {
            x: a as i32,
            y: b as i32,
            width: (c - a) as u32,
            height: (d - b) as u32,
        });

        // Back to front: background, highlights, shadow, outlines from the widest, letters.
        let mut canvas: Canvas = vec![[0.0; 4]; w * h];
        let text_box = Extent::of([0.0, 0.0, m.width, m.height]);
        let mut boxed = |place: Extent, look: &Background, strength: f32| {
            let place = place.grown(look.padding);
            let (ox, oy) = (origin.0 as f32, origin.1 as f32);
            let place = (place.x0 + ox, place.y0 + oy, place.x1 + ox, place.y1 + oy);
            let mut color = look.color;
            color[3] = (f32::from(color[3]) * strength).round() as u8;
            let shape = Mask::rounded_rect(w, h, place, look.radius);
            over(&mut canvas, &shape, color);
        };
        if let Some(look) = &style.background {
            boxed(text_box, look, 1.0);
        }
        for mark in &lay.marks {
            if let Some(look) = style.highlight_of(mark.span) {
                let shown = match moving.is_empty() {
                    true => 1.0,
                    false => strength(mark, &lay.items, &moved),
                };
                boxed(Extent::of(mark.place), look, shown);
            }
        }
        let mut reach = 0.0;
        let mut outlines = Vec::new();
        for stroke in strokes().filter(|s| s.width > 0.0) {
            reach += stroke.width;
            outlines.push((fill.outline(reach), stroke.color));
        }
        if let Some(s) = style.shadow {
            let source = outlines.last().map_or(&fill, |(mask, _)| mask);
            let shadow = source
                .shifted(s.dx.round() as i64, s.dy.round() as i64)
                .blurred(s.blur);
            over(&mut canvas, &shadow, s.color);
        }
        for (mask, color) in outlines.iter().rev() {
            over(&mut canvas, mask, *color);
        }
        let ink = match &style.fill {
            Some(gradient) => Ink::Gradient(gradient, text_box),
            None => Ink::Plain(style.color),
        };
        let place = |i: usize| ((i % w) as i32 - origin.0, (i / w) as i32 - origin.1);
        let own = |letter: &Moved| letter.color.is_some() || letter.bm.picture.is_some();
        if moved.iter().any(own) {
            for letter in &moved {
                letter.each_pixel(origin, (w, h), |index, coverage, picture| {
                    let (x, y) = place(index);
                    let mut color = letter
                        .color
                        .unwrap_or_else(|| ink.at(x as f32 + 0.5, y as f32 + 0.5));
                    if let Some([r, g, b]) = picture {
                        color = [r, g, b, 255];
                    }
                    put(&mut canvas[index], color, coverage);
                });
            }
        } else if let Ink::Plain(color) = ink {
            over(&mut canvas, &fill, color);
        } else {
            for (index, coverage) in fill.a.iter().enumerate().filter(|(_, c)| **c > 0.0) {
                let (x, y) = place(index);
                put(
                    &mut canvas[index],
                    ink.at(x as f32 + 0.5, y as f32 + 0.5),
                    *coverage,
                );
            }
        }

        let data: Vec<u8> = canvas.iter().flat_map(|&p| unpremultiply(p)).collect();
        Ok(RenderedText {
            frame: Frame::from_rgba(w as u32, h as u32, data)?,
            text_box: Rect {
                x: origin.0,
                y: origin.1,
                width: m.width.ceil() as u32,
                height: m.height.ceil() as u32,
            },
            at_rest,
            ink: ink_box,
            metrics: m,
        })
    }
}
