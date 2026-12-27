//! A still picture part by part, for files that keep shapes and text as such. What such a file cannot
//! say is asked for here as a picture.

use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::layout::{Moment, Placed};
use reframe_core::graphic::{Graphic, NodeKind};
use reframe_core::motion::Motions;
use reframe_core::project::Project;
use reframe_core::time::Ticks;
use reframe_frame::Frame;

use super::{Area, Artist, At, measured, pixmap, sk_transform, to_frame};
use crate::error::{RenderError, Result};
use crate::renderer::{Quality, Renderer};
use crate::source;

/// Pixels for each of the canvas, of what is not a photo.
const FINE: f64 = 3.0;
/// The finest a photo is kept: as many of its own pixels as it has, up to this many for one of the canvas.
const FINEST: f64 = 8.0;
/// The largest picture of one part.
const MOST_PIXELS: f64 = 7680.0 * 4320.0;

/// A part as a picture.
#[derive(Debug, Clone)]
pub struct Drawn {
    /// Left, top, width and height, where the box of the part is placed: in the units of its parent.
    pub area: [f64; 4],
    pub frame: Frame,
}

/// The parts of a graphic at rest.
pub struct Parts<'a> {
    pub(super) artist: Artist<'a>,
    pub placed: &'a [Placed<'a>],
    /// How large the graphic is, in its own units.
    pub units: [f64; 2],
    /// Pixels of the canvas for one of them.
    pub scale: f64,
}

impl Renderer {
    /// Hands the parts of the only graphic of `project` to `write`.
    pub fn parts<T>(
        &self,
        project: &Project,
        write: impl FnOnce(&mut Parts<'_>) -> Result<T>,
    ) -> Result<T> {
        let clip = project.timeline.main.clips.first();
        let graphic: Option<(_, &Graphic)> = clip.and_then(|clip| match &clip.kind {
            reframe_core::ClipKind::Graphic(graphic) => Some((clip, &**graphic)),
            _ => None,
        });
        let (clip, graphic) = graphic.ok_or(RenderError::NoPicture)?;
        let quality = Quality {
            scale: 1.0,
            use_proxies: false,
        };
        let ctx = self.ctx(project, quality, self.next_render());
        let canvas = [
            f64::from(project.canvas.width),
            f64::from(project.canvas.height),
        ];
        let (units, scale) = graphic.frame(canvas);
        let rest = Motions::rest();
        let moment = Moment {
            keyframes: &clip.keyframes,
            time: Ticks::ZERO,
            motions: &rest,
        };
        let placed = graphic.layout(canvas, moment, &measured);
        let artist = Artist {
            renderer: self,
            ctx: &ctx,
            clip,
            moment,
            moving: Default::default(),
            sizes: [[graphic.width, graphic.height], units],
            // A file is made once, and nothing may be missing in it.
            allowance: f64::INFINITY,
            close: false,
            shadow_of: None,
        };
        write(&mut Parts {
            artist,
            placed: &placed,
            units,
            scale,
        })
    }
}

impl Parts<'_> {
    /// How many pixels for one unit of its parent a part needs.
    fn density(&self, placed: &Placed<'_>, scale: f64) -> Result<f64> {
        let NodeKind::Image { asset, fit, .. } = &placed.node.kind else {
            return Ok(FINE * scale);
        };
        if asset.0 == 0 {
            return Ok(scale);
        }
        let file = self.artist.image(*asset)?;
        let frame = source::image_frame(&self.artist.renderer.state, &file, Ticks::ZERO)?;
        let native = [f64::from(frame.width()), f64::from(frame.height())];
        let photo = placed.node.photo.as_deref().cloned().unwrap_or_default();
        let own = photo.lie(native, placed.size, *fit).place;
        let shown = own.a.hypot(own.b).min(own.c.hypot(own.d)).max(1e-9);
        Ok((1.0 / shown).clamp(scale, FINEST * scale))
    }

    /// A part with everything in it and what cuts it, as a picture; `None` when there is nothing to see.
    /// `beside` are the parts next to it. `place` goes from the units of its parent to the canvas: what
    /// lies outside of that is left out. The part's own blend mode is not in it.
    pub fn picture(
        &mut self,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        place: Option<Affine>,
        only_shadow: bool,
    ) -> Result<Option<Drawn>> {
        let scale = place.map_or(self.scale, |place| {
            (place.a * place.d - place.b * place.c).abs().sqrt()
        });
        if !scale.is_finite() || scale <= 0.0 {
            return Ok(None);
        }
        let mut density = self.density(placed, scale)?;
        let ink = self.artist.ink(placed, sk_transform(Affine::IDENTITY));
        let Some(mut ink) = ink else {
            return Ok(None);
        };
        let canvas = &self.artist.ctx.project.canvas;
        if let Some(back) = place.and_then(Affine::inverse) {
            let page = [canvas.width as f32, canvas.height as f32];
            let page = Area([0.0, 0.0, page[0], page[1]]).placed(sk_transform(back));
            ink = ink.within(page);
        }
        let [left, top, right, bottom] = ink.0.map(f64::from);
        let (wide, high) = (right - left, bottom - top);
        if !(wide > 0.0 && high > 0.0) {
            return Ok(None);
        }
        density = density.min((MOST_PIXELS / (wide * high)).sqrt());
        density = density.min(16_000.0 / wide.max(high));
        let side = |long: f64| ((long * density).ceil()).max(1.0) as u32;
        let (width, height) = (side(wide), side(high));
        let to_pixels = Affine::scale(density, density).after(Affine::translate(-left, -top));
        let to_pixels = sk_transform(to_pixels);
        let at = At {
            place: to_pixels,
            frame: to_pixels,
            alpha: 1.0,
            moves: false,
            grows: false,
            drift: [0.0, 0.0],
        };
        let mut picture = pixmap(width, height)?;
        self.artist.shadow_of = only_shadow.then_some(placed.node.id);
        let drawn = self.artist.node(&mut picture, placed, beside, at, None);
        self.artist.shadow_of = None;
        drawn?;
        let area = [
            left,
            top,
            f64::from(width) / density,
            f64::from(height) / density,
        ];
        trimmed(&to_frame(picture)?, area)
    }
}

/// Left, top, width and height of what can be seen of a picture.
pub fn visible_part(picture: &Frame) -> Option<[u32; 4]> {
    let rows = || picture.data().chunks_exact(picture.row_len());
    let seen = |row: &[u8]| row.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0);
    let top = rows().position(seen)?;
    let bottom = rows().rposition(seen)?;
    let (mut left, mut right) = (usize::MAX, 0);
    for row in rows().take(bottom + 1).skip(top) {
        let pixels = row.as_chunks::<4>().0;
        let from = pixels.iter().position(|pixel| pixel[3] > 0);
        let to = pixels.iter().rposition(|pixel| pixel[3] > 0);
        left = left.min(from.unwrap_or(left));
        right = right.max(to.unwrap_or(right));
    }
    let side = |from: usize, to: usize| (to + 1).saturating_sub(from) as u32;
    Some([
        left as u32,
        top as u32,
        side(left, right),
        side(top, bottom),
    ])
}

/// This part of a picture, which has to lie in it.
pub fn part_of(picture: &Frame, [left, top, width, height]: [u32; 4]) -> Result<Frame> {
    let rows = picture.data().chunks_exact(picture.row_len());
    let rows = rows.skip(top as usize).take(height as usize);
    let columns = left as usize * 4..(left as usize + width as usize) * 4;
    let data = rows.flat_map(|row| row.get(columns.clone()).unwrap_or_default());
    Ok(Frame::from_rgba(width, height, data.copied().collect())?)
}

/// Without the empty edges.
fn trimmed(frame: &Frame, [left, top, wide, high]: [f64; 4]) -> Result<Option<Drawn>> {
    let Some(part) = visible_part(frame) else {
        return Ok(None);
    };
    let pixel = [
        wide / f64::from(frame.width()),
        high / f64::from(frame.height()),
    ];
    let [x, y, w, h] = part.map(f64::from);
    Ok(Some(Drawn {
        area: [
            left + x * pixel[0],
            top + y * pixel[1],
            w * pixel[0],
            h * pixel[1],
        ],
        frame: part_of(frame, part)?,
    }))
}
