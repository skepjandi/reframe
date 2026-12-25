//! A device node: what is on its screen, and where the device is.

use std::sync::Arc;

use reframe_core::graphic::ImageFit;
use reframe_core::graphic::device::{Device, Screen, Touch};
use reframe_core::graphic::layout::Placed;
use reframe_core::project::{AssetKind, Id};
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_engine::{ResizeFilter, resize};
use reframe_frame::Frame;
use tiny_skia::{
    Color, FillRule, FilterQuality, Mask, Paint, PathBuilder, Pattern, Pixmap, PixmapPaint,
    SpreadMode, Stroke, Transform,
};

use super::{Area, Artist, At, far, pixmap, scale_of, shape, sk_transform, to_pixmap};
use crate::device::{self, Scene};
use crate::error::Result;
use crate::source;

/// The largest side of a whole device, in pixels. Only the part that is seen is drawn.
const LARGEST: f64 = 60_000.0;
/// Seconds in which a finger appears and leaves.
const TOUCH_IN: f64 = 0.08;
const TOUCH_OUT: f64 = 0.25;

/// The moment of a video on a screen at `rel` after the start of its clip.
pub(crate) fn screen_time(from: Ticks, speed: f64, rel: Ticks) -> Ticks {
    let passed = match speed == 1.0 {
        true => rel.0,
        false => (rel.0 as f64 * speed).round() as i64,
    };
    Ticks(from.0.saturating_add(passed).max(0))
}

/// Where a whole device is drawn: `place` maps its pixels, of which it has `size`.
struct Spot {
    place: Transform,
    size: [f64; 2],
}

impl Artist<'_> {
    pub(super) fn device(
        &mut self,
        canvas: &mut Pixmap,
        placed: &Placed<'_>,
        beside: &[Placed<'_>],
        device: &Device,
        at: At,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let node = placed.node;
        let mut now = device.now(|property| self.moment.value(node, property));
        let motion = &placed.motion;
        let dive = motion.dive.clamp(0.0, 1.0);
        now.turn += motion.turn[0];
        now.tilt += motion.turn[1];
        if dive > 0.0 {
            for angle in [&mut now.turn, &mut now.tilt, &mut now.roll] {
                // The short way to facing the viewer.
                *angle = (angle.rem_euclid(360.0) + 180.0).rem_euclid(360.0) - 180.0;
                *angle *= 1.0 - dive;
            }
            now.glare *= 1.0 - dive;
            now.shadow *= 1.0 - dive;
        }
        let Some(spot) = self.spot(placed, &now, at, dive) else {
            return Ok(());
        };
        if now.flat {
            return self.flat(canvas, &now, &spot, beside, at.alpha, mask);
        }
        let Some(back) = spot.place.invert() else {
            return Ok(());
        };
        let seen = Area([0.0, 0.0, canvas.width() as f32, canvas.height() as f32]);
        let [w, h] = spot.size;
        let [left, top, right, bottom] = seen.placed(back).grown(1.0).0.map(f64::from);
        let window = [
            left.floor().max(0.0),
            top.floor().max(0.0),
            right.ceil().min(w),
            bottom.ceil().min(h),
        ];
        if window[2] - window[0] < 1.0 || window[3] - window[1] < 1.0 {
            return Ok(());
        }
        let window = [
            window[0] as u32,
            window[1] as u32,
            (window[2] - window[0]) as u32,
            (window[3] - window[1]) as u32,
        ];
        let (width, height) = (w as u32, h as u32);
        let texture = device::screen_texture_size(&now, width, height);
        let screen = self.screen(&now, texture, beside)?;
        let scene = Scene {
            device: &now,
            screen: screen.as_ref(),
            width,
            height,
            window: Some(window),
            // While somebody scrubs or plays; a full picture follows where it rests.
            draft: self.ctx.scale < 1.0,
        };
        let Some(picture) = device::render_device(&scene) else {
            return Ok(());
        };
        let place = spot.place.pre_translate(window[0] as f32, window[1] as f32);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let upright = near(place.sx, 1.0)
            && near(place.sy, 1.0)
            && near(place.kx, 0.0)
            && near(place.ky, 0.0);
        let whole = near(place.tx, place.tx.round()) && near(place.ty, place.ty.round());
        let paint = PixmapPaint {
            opacity: at.alpha,
            quality: match upright && whole {
                true => FilterQuality::Nearest,
                false => FilterQuality::Bilinear,
            },
            ..PixmapPaint::default()
        };
        far::stamp(canvas, &picture, &paint, place, mask);
        Ok(())
    }

    /// Where the device is; on the way into its screen, between its own place and the one at which
    /// the screen covers the frame.
    fn spot(&self, placed: &Placed<'_>, now: &Device, at: At, dive: f64) -> Option<Spot> {
        let [w, h] = placed.size;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let mut place = at.place;
        if dive > 0.0 {
            let own = f64::from(scale_of(place)).max(1e-6);
            let screen = device::screen_box(now, w, h);
            let [frame_w, frame_h] = self.sizes[1];
            let frame = f64::from(scale_of(at.frame));
            // Up to where the corners of the screen are straight, and a little further, so that the
            // smooth edge of the screen is outside as well.
            let inside = |side: f64| (side * 0.985 - screen.radius).max(1e-6);
            let covers = (frame_w * frame / inside(screen.size[0]))
                .max(frame_h * frame / inside(screen.size[1]));
            let by = (covers / own).powf(dive);
            let angle = f64::from(place.ky).atan2(f64::from(place.sx)).to_degrees();
            let map = |place: Transform, [x, y]: [f64; 2]| {
                let mut point = tiny_skia::Point::from_xy(x as f32, y as f32);
                place.map_point(&mut point);
                [f64::from(point.x), f64::from(point.y)]
            };
            let from = map(place, screen.middle);
            let to = map(at.frame, [frame_w / 2.0, frame_h / 2.0]);
            let [x, y] = [0, 1].map(|i| from[i] + (to[i] - from[i]) * dive);
            let linear = Transform {
                tx: 0.0,
                ty: 0.0,
                ..place
            };
            place = Transform::from_translate(x as f32, y as f32)
                .pre_concat(Transform::from_rotate((-angle * dive) as f32))
                .pre_scale(by as f32, by as f32)
                .pre_concat(linear)
                .pre_translate(-screen.middle[0] as f32, -screen.middle[1] as f32);
        }
        let scale = f64::from(scale_of(place));
        let size = [w, h].map(|side| (side * scale).round().max(1.0));
        if !scale.is_finite() || size[0].max(size[1]) > LARGEST {
            return None;
        }
        let place = place.pre_scale((w / size[0]) as f32, (h / size[1]) as f32);
        Some(Spot { place, size })
    }

    /// What the screen shows, in the shape of the screen; `None` when it is off.
    fn screen(
        &mut self,
        device: &Device,
        (w, h): (u32, u32),
        beside: &[Placed<'_>],
    ) -> Result<Option<Pixmap>> {
        let chosen = |screen: &&Screen| !matches!(screen, Screen::Media { asset: Id(0), .. });
        let Some(screen) = device.screen.as_ref().filter(chosen) else {
            return Ok(None);
        };
        let mut picture = pixmap(w, h)?;
        picture.fill(Color::BLACK);
        let size = [f64::from(w), f64::from(h)];
        match screen {
            Screen::Media {
                asset,
                from,
                speed,
                fit,
            } => {
                let (frame, plays) = self.screen_frame(*asset, *from, *speed)?;
                self.lay(&mut picture, &frame, plays, *fit, device.scroll)?;
            }
            Screen::Node { node } => {
                let shown = beside.iter().find(|placed| placed.node.id == *node);
                let Some(shown) = shown.filter(|shown| shown.size.iter().all(|v| *v > 0.0)) else {
                    return Ok(Some(picture));
                };
                let Some(back) = shown.local.inverse() else {
                    return Ok(Some(picture));
                };
                let [sw, sh] = shown.size;
                let (by, [x, y]) = laid([sw, sh], size, ImageFit::Cover, device.scroll);
                let place =
                    Transform::from_row(by[0] as f32, 0.0, 0.0, by[1] as f32, x as f32, y as f32);
                let place = place.pre_concat(sk_transform(back));
                let at = At {
                    place,
                    frame: place,
                    alpha: 1.0,
                    moves: true,
                    grows: false,
                    drift: [0.0, 0.0],
                };
                self.node(&mut picture, shown, &[], at, None)?;
            }
        }
        for touch in &device.touches {
            finger(&mut picture, touch, self.moment.time);
        }
        Ok(Some(picture))
    }

    /// The picture of an asset on a screen, and whether it is one of a video.
    fn screen_frame(&self, asset: Id, from: Ticks, speed: f64) -> Result<(Arc<Frame>, bool)> {
        let file = self.file(asset)?;
        let time = screen_time(from, speed, self.moment.time);
        if file.kind == AssetKind::Video {
            let picture = self
                .renderer
                .screen_picture(self.ctx, self.clip, file, time);
            let reader = self.renderer.reader(self.ctx.frame, self.ctx.use_proxies);
            return Ok((reader.frame::<u8>(&picture)?, true));
        }
        let file = self.image(asset)?;
        Ok((
            source::image_frame(&self.renderer.state, &file, time)?,
            false,
        ))
    }

    /// Lays a picture out on the screen.
    fn lay(
        &self,
        screen: &mut Pixmap,
        frame: &Arc<Frame>,
        plays: bool,
        fit: ImageFit,
        scroll: f64,
    ) -> Result<()> {
        let own = [f64::from(frame.width()), f64::from(frame.height())];
        let size = [f64::from(screen.width()), f64::from(screen.height())];
        let (by, corner) = laid(own, size, fit, scroll);
        // Halved until less than twice as big as it is shown, or fine detail would flicker.
        let halvings = (-by[0].max(by[1]).log2()).floor().clamp(0.0, 14.0) as u32;
        let picture = match plays {
            // The next one is another, so it is not worth keeping.
            true if halvings == 0 => Arc::new(to_pixmap(frame)?),
            true => {
                let side = |v: u32| (v >> halvings).max(1);
                let (w, h) = (side(frame.width()), side(frame.height()));
                Arc::new(to_pixmap(&resize(frame, w, h, ResizeFilter::Area)?)?)
            }
            false => self.halved(frame, halvings)?,
        };
        let place = Transform::from_row(
            (by[0] * own[0] / f64::from(picture.width())) as f32,
            0.0,
            0.0,
            (by[1] * own[1] / f64::from(picture.height())) as f32,
            corner[0] as f32,
            corner[1] as f32,
        );
        let paint = Paint {
            shader: Pattern::new(
                (*picture).as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                place,
            ),
            anti_alias: false,
            ..Paint::default()
        };
        let shown = [0, 1].map(|i| (own[i] * by[i]) as f32);
        let area =
            tiny_skia::Rect::from_xywh(corner[0] as f32, corner[1] as f32, shown[0], shown[1]);
        if let Some(area) = area {
            screen.fill_rect(area, &paint, Transform::identity(), None);
        }
        Ok(())
    }

    fn flat(
        &mut self,
        canvas: &mut Pixmap,
        device: &Device,
        spot: &Spot,
        beside: &[Placed<'_>],
        alpha: f32,
        mask: Option<&Mask>,
    ) -> Result<()> {
        let outline = device::outline(device.model);
        let (by, corner) = device::flat_place(device, &outline, spot.size[0], spot.size[1]);
        let middle = spot.size.map(|side| (side / 2.0) as f32);
        let place = spot
            .place
            .pre_concat(Transform::from_rotate_at(
                device.roll as f32,
                middle[0],
                middle[1],
            ))
            .pre_translate(corner[0] as f32, corner[1] as f32)
            .pre_scale(by as f32, by as f32);
        let color = |[r, g, b, a]: [u8; 4]| Paint {
            shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(
                r,
                g,
                b,
                (f32::from(a) * alpha).round() as u8,
            )),
            ..Paint::default()
        };
        let part = |([x, y, w, h], radius): ([f32; 4], f32)| {
            let outline = shape::rounded_rect(w, h, radius)?;
            outline.transform(Transform::from_translate(x, y))
        };
        let finish = device.finish;
        let body = color([finish.r, finish.g, finish.b, finish.a]);
        for path in outline.body.iter().filter_map(|one| part(*one)) {
            far::fill(canvas, &path, &body, FillRule::Winding, place, mask);
        }
        let ([x, y, w, h], _) = outline.screen;
        let pixels = |side: f32| ((f64::from(side) * by).ceil() as u32).clamp(1, 4096);
        let picture = match self.screen(device, (pixels(w), pixels(h)), beside)? {
            Some(picture) => picture,
            None => {
                let mut off = pixmap(1, 1)?;
                off.fill(Color::from_rgba8(12, 12, 14, 255));
                off
            }
        };
        if let Some(path) = part(outline.screen) {
            let pattern = Transform::from_row(
                w / picture.width() as f32,
                0.0,
                0.0,
                h / picture.height() as f32,
                x,
                y,
            );
            let paint = Paint {
                shader: Pattern::new(
                    picture.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    alpha,
                    pattern,
                ),
                ..Paint::default()
            };
            far::fill(canvas, &path, &paint, FillRule::Winding, place, mask);
        }
        if let Some(path) = outline.opening.and_then(part) {
            let black = color([0, 0, 0, 255]);
            far::fill(canvas, &path, &black, FillRule::Winding, place, mask);
        }
        Ok(())
    }
}

/// Screen pixels per pixel of a picture, and where its upper left corner is. What is higher than the
/// screen is scrolled, what is wider is seen from the middle.
fn laid(own: [f64; 2], screen: [f64; 2], fit: ImageFit, scroll: f64) -> ([f64; 2], [f64; 2]) {
    let by = [screen[0] / own[0], screen[1] / own[1]];
    let by = match fit {
        ImageFit::Contain => [by[0].min(by[1]); 2],
        ImageFit::Cover => [by[0].max(by[1]); 2],
        ImageFit::Stretch => by,
    };
    let left = [0, 1].map(|i| screen[i] - own[i] * by[i]);
    let down = match left[1] < 0.0 {
        true => scroll,
        false => 0.5,
    };
    (by, [left[0] / 2.0, left[1] * down])
}

/// How strongly a finger is seen, and where, at a time after the start of the clip.
fn pressed(touch: &Touch, now: Ticks) -> Option<(f32, [f64; 2])> {
    let seconds = |ticks: i64| ticks as f64 / TICKS_PER_SECOND as f64;
    let since = seconds(now.0.saturating_sub(touch.at.0));
    let down = seconds(touch.duration.0);
    let seen = (since / TOUCH_IN).min((down + TOUCH_OUT - since) / TOUCH_OUT);
    if since < 0.0 || seen <= 0.0 {
        return None;
    }
    let part = (since / down).clamp(0.0, 1.0);
    let part = part * part * (3.0 - 2.0 * part);
    let to = touch.to.unwrap_or([touch.x, touch.y]);
    let from = [touch.x, touch.y];
    let place = [0, 1].map(|i| from[i] + (to[i] - from[i]) * part);
    Some((seen.min(1.0) as f32, place))
}

/// A light disc with a dark rim, which is seen on any picture.
fn finger(screen: &mut Pixmap, touch: &Touch, now: Ticks) {
    let Some((seen, [x, y])) = pressed(touch, now) else {
        return;
    };
    let (w, h) = (screen.width() as f32, screen.height() as f32);
    let radius = 0.07 * w.min(h) * (1.25 - 0.25 * seen);
    let (x, y) = (x as f32 * w, y as f32 * h);
    let Some(disc) = PathBuilder::from_circle(x, y, radius) else {
        return;
    };
    let ink = |value: u8, alpha: f32| Paint {
        shader: tiny_skia::Shader::SolidColor(Color::from_rgba8(
            value,
            value,
            value,
            (255.0 * alpha * seen) as u8,
        )),
        ..Paint::default()
    };
    let line = |width: f32| Stroke {
        width: radius * width,
        ..Stroke::default()
    };
    let at = Transform::identity();
    screen.stroke_path(&disc, &ink(0, 0.25), &line(0.22), at, None);
    screen.fill_path(&disc, &ink(255, 0.45), FillRule::Winding, at, None);
    screen.stroke_path(&disc, &ink(255, 0.9), &line(0.1), at, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_picture_scrolls_from_its_top_to_its_bottom() {
        let at = |scroll| laid([100.0, 400.0], [50.0, 100.0], ImageFit::Cover, scroll);
        assert_eq!(at(0.0), ([0.5, 0.5], [0.0, 0.0]));
        assert_eq!(at(1.0), ([0.5, 0.5], [0.0, -100.0]));
        // One that fits is in the middle, whatever the scroll.
        let whole = laid([100.0, 100.0], [50.0, 100.0], ImageFit::Contain, 0.0);
        assert_eq!(whole, ([0.5, 0.5], [0.0, 25.0]));
    }

    #[test]
    fn a_finger_comes_moves_and_goes() {
        let second = |s: f64| Ticks((s * TICKS_PER_SECOND as f64) as i64);
        let swipe = Touch {
            at: second(1.0),
            x: 0.5,
            y: 0.8,
            to: Some([0.5, 0.2]),
            duration: second(0.5),
        };
        assert_eq!(pressed(&swipe, second(0.9)), None);
        let (seen, place) = pressed(&swipe, second(1.25)).unwrap();
        assert_eq!(seen, 1.0);
        assert!((place[1] - 0.5).abs() < 1e-9);
        assert_eq!(pressed(&swipe, second(1.8)), None);
    }

    #[test]
    fn a_video_on_a_screen_starts_where_it_was_told() {
        assert_eq!(screen_time(Ticks(30), 1.0, Ticks(12)), Ticks(42));
        assert_eq!(screen_time(Ticks(30), 2.0, Ticks(12)), Ticks(54));
        assert_eq!(screen_time(Ticks(-30), 1.0, Ticks(12)), Ticks::ZERO);
    }
}
