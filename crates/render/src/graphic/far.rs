//! Painting shapes that may reach far beyond the picture.
//!
//! `tiny-skia` works out edges in numbers that overflow at about 8,192 pixels, and what it draws
//! from there on is undefined. A shape that reaches further is cut to a margin around the picture
//! first, which changes nothing inside it.

use tiny_skia::{
    FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, PathStroker, Pattern, Pixmap,
    PixmapPaint, Point, Rect, SpreadMode, Stroke, Transform,
};

use super::Area;
use super::shape::Line;

/// The coordinate that is still safe.
const LIMIT: f32 = 8_000.0;
/// Curves of a shape that is cut are first made of this many straight pieces, enough for a circle a
/// hundred thousand pixels wide.
const PIECES: usize = 1024;

enum Reach {
    /// It can be painted as it is.
    Near,
    /// What is left of it, in pixels.
    Cut(Path),
    Outside,
}

fn margins(width: u32, height: u32) -> (Area, Area) {
    let picture = Area([0.0, 0.0, width as f32, height as f32]);
    let margin = |side: u32| (LIMIT - side as f32).clamp(256.0, 2_048.0);
    let (x, y) = (margin(width), margin(height));
    let around = Area([-x, -y, width as f32 + x, height as f32 + y]);
    (picture, around)
}

fn reach(path: &Path, more: f32, place: Transform, (width, height): (u32, u32)) -> Reach {
    let bounds = path.bounds();
    let bounds = Area([bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]);
    let bounds = bounds.grown(more).placed(place);
    let (picture, around) = margins(width, height);
    if !bounds.meets(picture) {
        return Reach::Outside;
    }
    if around.holds(bounds) {
        return Reach::Near;
    }
    let Some(path) = path.clone().transform(place) else {
        return Reach::Outside;
    };
    let mut builder = PathBuilder::new();
    for contour in Line::new(&path, 0.5, PIECES).contours {
        let Some((first, rest)) = cut(contour, around)
            .split_first()
            .map(|(f, r)| (*f, r.to_vec()))
        else {
            continue;
        };
        builder.move_to(first.x, first.y);
        for point in rest {
            builder.line_to(point.x, point.y);
        }
        builder.close();
    }
    builder.finish().map_or(Reach::Outside, Reach::Cut)
}

/// The part of a filled outline inside an upright box, one side of it after the other
/// (Sutherland and Hodgman). What was outside runs along the border.
fn cut(mut outline: Vec<Point>, to: Area) -> Vec<Point> {
    let [left, top, right, bottom] = to.0;
    type Side = (fn(Point) -> f32, f32, f32);
    let sides: [Side; 4] = [
        (|p| p.x, left, 1.0),
        (|p| p.x, right, -1.0),
        (|p| p.y, top, 1.0),
        (|p| p.y, bottom, -1.0),
    ];
    for (of, limit, sign) in sides {
        let depth = |p: Point| (of(p) - limit) * sign;
        let mut kept = Vec::with_capacity(outline.len());
        for (i, &to) in outline.iter().enumerate() {
            let from = outline[(i + outline.len() - 1) % outline.len()];
            let (before, now) = (depth(from), depth(to));
            if (before >= 0.0) != (now >= 0.0) {
                let t = before / (before - now);
                kept.push(Point::from_xy(
                    from.x + (to.x - from.x) * t,
                    from.y + (to.y - from.y) * t,
                ));
            }
            if now >= 0.0 {
                kept.push(to);
            }
        }
        outline = kept;
    }
    outline
}

pub fn fill(
    canvas: &mut Pixmap,
    path: &Path,
    paint: &Paint<'_>,
    rule: FillRule,
    place: Transform,
    mask: Option<&Mask>,
) {
    match reach(path, 0.0, place, (canvas.width(), canvas.height())) {
        Reach::Near => canvas.fill_path(path, paint, rule, place, mask),
        Reach::Cut(path) => {
            let mut paint = paint.clone();
            paint.shader.transform(place);
            canvas.fill_path(&path, &paint, rule, Transform::identity(), mask);
        }
        Reach::Outside => {}
    }
}

pub fn stroke(
    canvas: &mut Pixmap,
    path: &Path,
    paint: &Paint<'_>,
    stroke: &Stroke,
    place: Transform,
    mask: Option<&Mask>,
) {
    // A sharp corner reaches up to four times half the width.
    let more = stroke.width * 2.0;
    match reach(path, more, place, (canvas.width(), canvas.height())) {
        Reach::Near => canvas.stroke_path(path, paint, stroke, place, mask),
        Reach::Cut(_) => {
            let scale = PathStroker::compute_resolution_scale(&place);
            let dashed = match &stroke.dash {
                Some(dash) => path.dash(dash, scale),
                None => None,
            };
            let path = dashed.as_ref().unwrap_or(path);
            if let Some(shape) = path.stroke(stroke, scale) {
                fill(canvas, &shape, paint, FillRule::Winding, place, mask);
            }
        }
        Reach::Outside => {}
    }
}

/// Keeps of `mask` what is inside the shape.
pub fn intersect(mask: &mut Mask, path: &Path, place: Transform) {
    match reach(path, 0.0, place, (mask.width(), mask.height())) {
        Reach::Near => mask.intersect_path(path, FillRule::Winding, true, place),
        Reach::Cut(path) => {
            mask.intersect_path(&path, FillRule::Winding, true, Transform::identity());
        }
        Reach::Outside => mask.clear(),
    }
}

/// `mask`, or everything, inside or outside of a shape.
pub fn side(
    mask: Option<&Mask>,
    (width, height): (u32, u32),
    path: &Path,
    rule: FillRule,
    place: Transform,
    inside: bool,
) -> Option<Mask> {
    let mut own = Mask::new(width, height)?;
    match reach(path, 0.0, place, (width, height)) {
        Reach::Near => own.fill_path(path, rule, true, place),
        Reach::Cut(path) => own.fill_path(&path, rule, true, Transform::identity()),
        Reach::Outside => {}
    }
    if !inside {
        own.invert();
    }
    if let Some(mask) = mask {
        for (own, other) in own.data_mut().iter_mut().zip(mask.data()) {
            *own = ((u16::from(*own) * u16::from(*other) + 127) / 255) as u8;
        }
    }
    Some(own)
}

/// `tiny-skia` rounds a picture that is only moved, and not scaled, to whole pixels: what moves slowly
/// would jerk. With a scale that is off by nothing one can see it does not.
pub fn between_pixels(place: Transform) -> Transform {
    let only_moved = place.sx == 1.0 && place.sy == 1.0 && place.kx == 0.0 && place.ky == 0.0;
    match only_moved && (place.tx.fract() != 0.0 || place.ty.fract() != 0.0) {
        true => place.pre_scale(1.0 + 1e-5, 1.0 + 1e-5),
        false => place,
    }
}

/// Draws a picture.
pub fn stamp(
    canvas: &mut Pixmap,
    picture: &Pixmap,
    look: &PixmapPaint,
    place: Transform,
    mask: Option<&Mask>,
) {
    let place = match look.quality {
        FilterQuality::Nearest => place,
        _ => between_pixels(place),
    };
    let size = [picture.width() as f32, picture.height() as f32];
    let Some(whole) = Rect::from_xywh(0.0, 0.0, size[0], size[1]) else {
        return;
    };
    let whole = PathBuilder::from_rect(whole);
    match reach(&whole, 0.0, place, (canvas.width(), canvas.height())) {
        Reach::Near => canvas.draw_pixmap(0, 0, picture.as_ref(), look, place, mask),
        Reach::Cut(part) => {
            let shader = Pattern::new(
                picture.as_ref(),
                SpreadMode::Pad,
                look.quality,
                look.opacity,
                place,
            );
            let paint = Paint {
                shader,
                blend_mode: look.blend_mode,
                ..Paint::default()
            };
            canvas.fill_path(
                &part,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                mask,
            );
        }
        Reach::Outside => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::Color;

    fn white() -> Paint<'static> {
        let mut paint = Paint::default();
        paint.set_color(Color::WHITE);
        paint
    }

    #[test]
    fn a_shape_much_larger_than_the_picture_has_its_edge_in_the_right_place() {
        // A circle of 60,000 pixels whose left edge is at 50.
        let radius = 60_000.0;
        let circle = PathBuilder::from_circle(50.0 + radius, 50.0, radius).unwrap();
        let mut canvas = Pixmap::new(100, 100).unwrap();
        let rule = FillRule::Winding;
        fill(
            &mut canvas,
            &circle,
            &white(),
            rule,
            Transform::identity(),
            None,
        );
        for y in [0, 50, 99] {
            assert_eq!(canvas.pixel(47, y).unwrap().alpha(), 0, "{y}");
            assert_eq!(canvas.pixel(52, y).unwrap().alpha(), 255, "{y}");
        }
    }

    #[test]
    fn a_hole_stays_a_hole() {
        let mut builder = PathBuilder::new();
        builder.push_rect(Rect::from_ltrb(-1e5, -1e5, 1e5, 1e5).unwrap());
        builder.push_rect(Rect::from_ltrb(20.0, 20.0, 80.0, 1e5).unwrap());
        let mut canvas = Pixmap::new(100, 100).unwrap();
        let (path, rule) = (builder.finish().unwrap(), FillRule::EvenOdd);
        fill(
            &mut canvas,
            &path,
            &white(),
            rule,
            Transform::identity(),
            None,
        );
        assert_eq!(canvas.pixel(50, 50).unwrap().alpha(), 0);
        assert_eq!(canvas.pixel(50, 10).unwrap().alpha(), 255);
        assert_eq!(canvas.pixel(90, 50).unwrap().alpha(), 255);
    }

    #[test]
    fn what_does_not_touch_the_picture_is_left_out() {
        let path = PathBuilder::from_rect(Rect::from_ltrb(1e6, 1e6, 2e6, 2e6).unwrap());
        let at = Transform::identity();
        assert!(matches!(reach(&path, 0.0, at, (100, 100)), Reach::Outside));
        let mut mask = Mask::new(10, 10).unwrap();
        mask.data_mut().fill(255);
        intersect(&mut mask, &path, at);
        assert!(mask.data().iter().all(|v| *v == 0));
    }
}
