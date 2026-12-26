//! A part of a still picture, as large as it is looked at.
//!
//! Only what can be seen is drawn, straight at the size it has on the screen: outlines and letters are
//! sharp at every zoom, and the pixels of a photo can be told apart.

use reframe_core::canvas::Background;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::graphic::layout::Moment;
use reframe_core::graphic::{Fit, Graphic, Place};
use reframe_core::motion::Motions;
use reframe_core::project::Project;
use reframe_core::text::TextContent;
use reframe_core::time::Ticks;
use reframe_frame::Frame;
use reframe_fx::text::{Letters, Step, text_letters};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, LineJoin, Mask, Path, PathBuilder, Pixmap,
    PixmapPaint, Rect, Stroke, Transform,
};

use super::{Artist, At, LAYER_ALLOWANCE, Placed, far, measured, part_along, part_down, pixmap};
use super::{scale_of, shape, styled, to_frame, to_pixmap};
use crate::error::Result;
use crate::options::MIN_PREVIEW_SCALE;
use crate::renderer::{Quality, Renderer};

/// From this many pixels for one of a photo on, it shows its pixels.
pub(super) const SEPARATE: f64 = 4.0;
/// The size letters are laid out at when they are drawn as outlines.
const OUTLINED: f64 = 1024.0;
/// Smaller letters are drawn as everywhere else, with the hints of their font.
const LARGE: f64 = 128.0;

/// Which part of a picture, and how large.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// The left top corner, in pixels of the project's canvas. It may lie outside.
    pub x: f64,
    pub y: f64,
    /// Pixels to draw for each of the canvas.
    pub scale: f64,
    /// In pixels to draw.
    pub width: u32,
    pub height: u32,
}

/// The graphic, when the project is nothing but it at rest.
fn only_graphic(project: &Project) -> Option<(&Clip, &Graphic)> {
    let timeline = &project.timeline;
    let [clip] = timeline.main.clips.as_slice() else {
        return None;
    };
    let ClipKind::Graphic(graphic) = &clip.kind else {
        return None;
    };
    // Nothing is done to it as a whole.
    let plain = Clip {
        extensions: clip.extensions.clone(),
        ..Clip::new(
            clip.id,
            clip.kind.clone(),
            clip.start,
            clip.duration,
            clip.trim_in,
        )
    };
    let alone = timeline.overlay.is_empty() && project.captions.is_empty();
    (*clip == plain && alone && graphic.fit == Fit::Canvas).then_some((clip, graphic))
}

impl Renderer {
    /// The part of the project's first picture that `window` shows. See-through where there is none.
    pub fn render_window(&self, project: &Project, window: &Window) -> Result<Frame> {
        let mut picture = pixmap(window.width, window.height)?;
        let scale = window.scale as f32;
        let left = (-window.x * window.scale) as f32;
        let top = (-window.y * window.scale) as f32;
        let place = Transform::from_row(scale, 0.0, 0.0, scale, left, top);
        let canvas = [
            f64::from(project.canvas.width),
            f64::from(project.canvas.height),
        ];
        let quality = Quality {
            scale: window.scale.clamp(MIN_PREVIEW_SCALE, 1.0),
            use_proxies: false,
        };
        let known = only_graphic(project);
        let (Some((clip, graphic)), Background::Solid(ground)) =
            (known, &project.canvas.background)
        else {
            // Effects and the like go by all of the picture: a part of that.
            let whole = to_pixmap(&self.render_frame_with(project, Ticks::ZERO, quality)?)?;
            let look = PixmapPaint {
                opacity: 1.0,
                blend_mode: BlendMode::SourceOver,
                quality: match window.scale >= SEPARATE {
                    true => FilterQuality::Nearest,
                    false => FilterQuality::Bilinear,
                },
            };
            let place = place.pre_scale(
                (canvas[0] / f64::from(whole.width())) as f32,
                (canvas[1] / f64::from(whole.height())) as f32,
            );
            far::stamp(&mut picture, &whole, &look, place, None);
            return to_frame(picture);
        };
        if let Some(paper) = Rect::from_xywh(0.0, 0.0, canvas[0] as f32, canvas[1] as f32) {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color(Color::from_rgba8(ground.r, ground.g, ground.b, ground.a));
            let paper = PathBuilder::from_rect(paper);
            far::fill(&mut picture, &paper, &paint, FillRule::Winding, place, None);
        }
        let ctx = self.ctx(project, quality, self.next_render());
        let (units, _) = graphic.frame(canvas);
        let rest = Motions::rest();
        let mut artist = Artist {
            renderer: self,
            ctx: &ctx,
            clip,
            moment: Moment {
                keyframes: &clip.keyframes,
                time: Ticks::ZERO,
                motions: &rest,
            },
            moving: Default::default(),
            sizes: [[graphic.width, graphic.height], units],
            allowance: LAYER_ALLOWANCE * f64::from(window.width) * f64::from(window.height),
            close: true,
            shadow_of: None,
        };
        let placed = graphic.layout(canvas, artist.moment, &measured);
        let to_canvas = [canvas[0] / units[0], canvas[1] / units[1]].map(|by| by as f32);
        let place = place.pre_scale(to_canvas[0], to_canvas[1]);
        let at = At {
            place,
            frame: place,
            alpha: 1.0,
            moves: false,
            grows: false,
            drift: [0.0, 0.0],
        };
        // What reaches beyond the picture is not part of it.
        let paper = shape::rounded_rect(units[0] as f32, units[1] as f32, 0.0);
        let inside = Rect::from_xywh(0.0, 0.0, units[0] as f32, units[1] as f32)
            .and_then(|paper| paper.transform(place));
        let whole = inside.is_some_and(|paper| {
            paper.left() <= 0.0
                && paper.top() <= 0.0
                && paper.right() >= window.width as f32
                && paper.bottom() >= window.height as f32
        });
        let mask = match paper.filter(|_| !whole) {
            Some(paper) => Some(artist.within(&picture, None, &paper, place)?),
            None => None,
        };
        artist.nodes(&mut picture, &placed, at, mask.as_ref())?;
        to_frame(picture)
    }
}

pub(super) fn path(steps: &[Step]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for step in steps {
        match *step {
            Step::Move([x, y]) => path.move_to(x, y),
            Step::Line([x, y]) => path.line_to(x, y),
            Step::Quad([a, b], [x, y]) => path.quad_to(a, b, x, y),
            Step::Curve([a, b], [c, d], [x, y]) => path.cubic_to(a, b, c, d, x, y),
            Step::Close => path.close(),
        }
    }
    path.finish()
}

impl Artist<'_> {
    /// Draws large letters as shapes; `false` when they have to be drawn as a picture.
    pub(super) fn letters(
        &self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        content: &TextContent,
        vertical: Place,
        at: At,
        mask: Option<&Mask>,
    ) -> Result<bool> {
        let size = content.size * placed.text_scale;
        if size * f64::from(scale_of(at.place)) < LARGE || content.char_animation.is_some() {
            return Ok(false);
        }
        let by = OUTLINED / size;
        let style = styled(content, placed.text_scale * by, placed.wrap * by);
        let lines: Vec<_> = style.stroke.iter().chain(&style.outlines).collect();
        // An outline lies under its letters, which would show through.
        let covers = at.alpha >= 1.0 && style.color[3] == 255 && content.fill.is_none();
        if !lines.is_empty() && !covers {
            return Ok(false);
        }
        let Some(Letters {
            letters,
            width,
            height,
        }) = text_letters(&style, &content.text)?
        else {
            return Ok(false);
        };
        let x = (placed.size[0] * by - f64::from(width)) * part_along(content.align);
        let y = (placed.size[1] * by - f64::from(height)) * part_down(vertical);
        let small = (1.0 / by) as f32;
        let place = at.place.pre_scale(small, small);
        let place = place.pre_translate(x as f32, y as f32);
        let paths: Vec<(Path, Option<[u8; 4]>)> = letters
            .iter()
            .filter_map(|letter| Some((path(&letter.steps)?, letter.color)))
            .collect();
        let plain = |[r, g, b, a]: [u8; 4]| {
            let paint = reframe_core::graphic::Paint::solid(reframe_core::Rgba::new(r, g, b, a));
            shape::paint_of(&paint, None, [1.0, 1.0], at.alpha)
        };
        let reaches: Vec<f32> = lines
            .iter()
            .scan(0.0, |reach, line| {
                *reach += line.width;
                Some(*reach)
            })
            .collect();
        for (line, reach) in lines.iter().zip(reaches).rev() {
            let stroke = Stroke {
                width: 2.0 * reach,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            for (path, _) in &paths {
                far::stroke(canvas, path, &plain(line.color), &stroke, place, mask);
            }
        }
        let ink = match &content.fill {
            Some(fill) => {
                let size = [f64::from(width), f64::from(height)];
                shape::paint_of(fill, None, size, at.alpha)
            }
            None => plain(style.color),
        };
        for (path, color) in &paths {
            let own = color.map(plain);
            let paint = own.as_ref().unwrap_or(&ink);
            far::fill(canvas, path, paint, FillRule::Winding, place, mask);
        }
        Ok(true)
    }
}

/// The outline of a text in its box, as SVG path data. `None` when it is more than plain letters in one
/// colour: with an outline, a shadow, a box, an emoji, or letters of several colours.
pub fn text_outline(
    content: &TextContent,
    text_scale: f64,
    wrap: f64,
    size: [f64; 2],
    vertical: Place,
) -> Option<String> {
    let plain = content.stroke.is_none()
        && content.outlines.is_empty()
        && content.shadow.is_none()
        && content.background.is_none()
        && content.char_animation.is_none()
        && content.spans.iter().all(|span| span.color.is_none());
    plain
        .then(|| letters(content, text_scale, wrap, size, vertical))
        .flatten()
}

/// The shape of the letters alone, whatever else the text looks like. `None` when some are pictures.
pub fn letters(
    content: &TextContent,
    text_scale: f64,
    wrap: f64,
    size: [f64; 2],
    vertical: Place,
) -> Option<String> {
    let by = OUTLINED / (content.size * text_scale);
    let mut style = styled(content, text_scale * by, wrap * by);
    (style.stroke, style.shadow, style.background) = (None, None, None);
    style.outlines.clear();
    for span in &mut style.spans {
        span.highlight = None;
    }
    let found = text_letters(&style, &content.text).ok()??;
    let x = (size[0] * by - f64::from(found.width)) * part_along(content.align);
    let y = (size[1] * by - f64::from(found.height)) * part_down(vertical);
    let at = |[px, py]: [f32; 2]| {
        let (px, py) = ((f64::from(px) + x) / by, (f64::from(py) + y) / by);
        format!("{px:.4} {py:.4} ")
    };
    let steps = found.letters.iter().flat_map(|letter| &letter.steps);
    let steps = steps.map(|step| match *step {
        Step::Move(p) => format!("M{}", at(p)),
        Step::Line(p) => format!("L{}", at(p)),
        Step::Quad(a, p) => format!("Q{}{}", at(a), at(p)),
        Step::Curve(a, b, p) => format!("C{}{}{}", at(a), at(b), at(p)),
        Step::Close => "Z".to_owned(),
    });
    Some(steps.collect())
}
