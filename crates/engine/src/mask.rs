//! Shape masks rendered to an 8-bit alpha plane.
//!
//! Every shape reduces to a signed distance function in pixels (negative inside). Hard edges
//! (`feather == 0`) are anti-aliased by 8x8 supersampling of the inside test on edge pixels;
//! feathered edges use a smoothstep ramp of width `feather` pixels centred on the edge, so the
//! covered area is preserved. `expansion` moves the edge outward (positive) or inward
//! (negative) in pixels before feathering; `invert` flips the result last.
//!
//! Point coordinates are normalised (0..1 of width and height). Scalar lengths are noted per
//! shape: relative to the smaller frame side unless they say otherwise.

use rayon::prelude::*;

use crate::error::EngineError;
use crate::util::{check_dims, finite, in_range};

const SUPERSAMPLE: u32 = 8;
const MAX_COORD: f32 = 100.0;
const MAX_POINTS: usize = 100_000;
const MAX_SEGMENTS: usize = 10_000;
const CURVE_STEPS: usize = 32;
const HEART_STEPS: usize = 128;

/// An 8-bit alpha plane the size of a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Mask {
    pub fn from_alpha(width: u32, height: u32, data: Vec<u8>) -> Result<Mask, EngineError> {
        check_dims(width, height)?;
        let expected = width as usize * height as usize;
        if data.len() != expected {
            return Err(reframe_frame::FrameError::BadFrameLength {
                width,
                height,
                expected,
                got: data.len(),
            }
            .into());
        }
        Ok(Mask {
            width,
            height,
            data,
        })
    }

    /// A uniform mask.
    pub fn filled(width: u32, height: u32, alpha: u8) -> Result<Mask, EngineError> {
        check_dims(width, height)?;
        Ok(Mask {
            width,
            height,
            data: vec![alpha; width as usize * height as usize],
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Alpha at `(x, y)`, or `None` outside.
    pub fn get(&self, x: u32, y: u32) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(self.data[y as usize * self.width as usize + x as usize])
    }

    /// Covered area in pixels (sum of alpha / 255).
    pub fn area(&self) -> f64 {
        self.data.iter().map(|v| u64::from(*v)).sum::<u64>() as f64 / 255.0
    }

    pub fn inverted(&self) -> Mask {
        Mask {
            width: self.width,
            height: self.height,
            data: self.data.iter().map(|v| 255 - v).collect(),
        }
    }

    /// Per-pixel product of two masks (intersection).
    pub fn multiply(&self, other: &Mask) -> Result<Mask, EngineError> {
        if (self.width, self.height) != (other.width, other.height) {
            return Err(EngineError::SizeMismatch {
                expected_w: self.width,
                expected_h: self.height,
                got_w: other.width,
                got_h: other.height,
            });
        }
        let data = self
            .data
            .iter()
            .zip(&other.data)
            .map(|(a, b)| ((u32::from(*a) * u32::from(*b) + 127) / 255) as u8)
            .collect();
        Ok(Mask {
            width: self.width,
            height: self.height,
            data,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillRule {
    #[default]
    EvenOdd,
    NonZero,
}

/// One cubic Bezier segment of a [`MaskShape::Path`]: from the previous point through two
/// control points to `end` (normalised coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicSegment {
    pub control1: [f32; 2],
    pub control2: [f32; 2],
    pub end: [f32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaskShape {
    /// Opaque on the side of the line through `point` that faces away from direction
    /// `angle_deg` (clockwise from +x, screen coordinates), transparent on the other side.
    Linear { point: [f32; 2], angle_deg: f32 },
    /// Opaque band centred on the line through `center` at `angle_deg`; `half_width` relative to
    /// the smaller side.
    Mirror {
        center: [f32; 2],
        angle_deg: f32,
        half_width: f32,
    },
    /// Radii are fractions of the width and height respectively.
    Ellipse { center: [f32; 2], radius: [f32; 2] },
    /// `radius` relative to the smaller side.
    Circle { center: [f32; 2], radius: f32 },
    /// `half_size` as fractions of width and height; `corner_radius` relative to the smaller side.
    Rectangle {
        center: [f32; 2],
        half_size: [f32; 2],
        corner_radius: f32,
    },
    /// Heart scaled so its larger bounding-box side is `size` of the smaller frame side.
    Heart { center: [f32; 2], size: f32 },
    /// Regular star: `outer_radius` relative to the smaller side, `inner_ratio` of the outer
    /// radius (0..=1), `points` 3 to 1000, first point up before `rotation_deg` (clockwise).
    Star {
        center: [f32; 2],
        outer_radius: f32,
        inner_ratio: f32,
        points: u32,
        rotation_deg: f32,
    },
    Polygon {
        points: Vec<[f32; 2]>,
        fill: FillRule,
    },
    /// Closed path of cubic Beziers starting at `start`; the last segment is closed back to
    /// `start` with a straight edge.
    Path {
        start: [f32; 2],
        segments: Vec<CubicSegment>,
        fill: FillRule,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskSpec {
    pub shape: MaskShape,
    /// Edge softness in pixels (0 = hard, anti-aliased).
    pub feather: f32,
    /// Pixels the edge moves outward (positive) or inward (negative).
    pub expansion: f32,
    pub invert: bool,
}

impl MaskSpec {
    pub fn new(shape: MaskShape) -> MaskSpec {
        MaskSpec {
            shape,
            feather: 0.0,
            expansion: 0.0,
            invert: false,
        }
    }

    /// Rasterises the mask for a `width` x `height` frame.
    pub fn render(&self, width: u32, height: u32) -> Result<Mask, EngineError> {
        check_dims(width, height)?;
        in_range("feather", self.feather, 0.0, 1e5)?;
        in_range("expansion", self.expansion, -1e5, 1e5)?;
        let geometry = Geometry::build(&self.shape, width, height)?;
        let feather = f64::from(self.feather);
        let expansion = f64::from(self.expansion);
        let invert = self.invert;
        let mut data = vec![0u8; width as usize * height as usize];
        data.par_chunks_mut(width as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, out) in row.iter_mut().enumerate() {
                    let a = coverage(&geometry, x as f64, y as f64, feather, expansion);
                    let byte = (a * 255.0 + 0.5) as u8;
                    *out = if invert { 255 - byte } else { byte };
                }
            });
        Ok(Mask {
            width,
            height,
            data,
        })
    }
}

fn coverage(g: &Geometry, x: f64, y: f64, feather: f64, expansion: f64) -> f64 {
    let d = g.sdf(x + 0.5, y + 0.5) - expansion;
    if feather > 0.0 {
        let t = (0.5 - d / feather).clamp(0.0, 1.0);
        return t * t * (3.0 - 2.0 * t);
    }
    if d < -1.0 {
        return 1.0;
    }
    if d > 1.0 {
        return 0.0;
    }
    let mut inside = 0u32;
    let step = 1.0 / f64::from(SUPERSAMPLE);
    for j in 0..SUPERSAMPLE {
        for i in 0..SUPERSAMPLE {
            let sx = x + (f64::from(i) + 0.5) * step;
            let sy = y + (f64::from(j) + 0.5) * step;
            if g.sdf(sx, sy) - expansion < 0.0 {
                inside += 1;
            }
        }
    }
    f64::from(inside) / f64::from(SUPERSAMPLE * SUPERSAMPLE)
}

enum Geometry {
    Linear {
        point: [f64; 2],
        normal: [f64; 2],
    },
    Mirror {
        center: [f64; 2],
        normal: [f64; 2],
        half_width: f64,
    },
    Ellipse {
        center: [f64; 2],
        radius: [f64; 2],
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    RoundRect {
        center: [f64; 2],
        half: [f64; 2],
        corner: f64,
    },
    Polygon {
        points: Vec<[f64; 2]>,
        fill: FillRule,
    },
}

fn coord(field: &'static str, v: f32) -> Result<f64, EngineError> {
    Ok(f64::from(in_range(field, v, -MAX_COORD, MAX_COORD)?))
}

fn length(field: &'static str, v: f32) -> Result<f64, EngineError> {
    Ok(f64::from(in_range(field, v, 0.0, MAX_COORD)?))
}

fn to_px(p: [f32; 2], w: f64, h: f64) -> Result<[f64; 2], EngineError> {
    Ok([coord("point", p[0])? * w, coord("point", p[1])? * h])
}

fn direction(angle_deg: f32) -> Result<[f64; 2], EngineError> {
    finite("angle_deg", angle_deg)?;
    let (s, c) = f64::from(angle_deg).to_radians().sin_cos();
    Ok([c, s])
}

fn flatten_path(start: [f64; 2], segments: &[[[f64; 2]; 3]]) -> Vec<[f64; 2]> {
    let mut points = vec![start];
    let mut p0 = start;
    for [c1, c2, end] in segments {
        for i in 1..=CURVE_STEPS {
            let t = i as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            let b = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            points.push([
                b[0] * p0[0] + b[1] * c1[0] + b[2] * c2[0] + b[3] * end[0],
                b[0] * p0[1] + b[1] * c1[1] + b[2] * c2[1] + b[3] * end[1],
            ]);
        }
        p0 = *end;
    }
    points
}

fn heart_points(center: [f64; 2], size: f64) -> Vec<[f64; 2]> {
    let raw: Vec<[f64; 2]> = (0..HEART_STEPS)
        .map(|i| {
            let t = i as f64 / HEART_STEPS as f64 * std::f64::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            [x, -y]
        })
        .collect();
    let (mut min, mut max) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in &raw {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let extent = (max[0] - min[0]).max(max[1] - min[1]);
    let mid = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    let scale = size / extent;
    raw.iter()
        .map(|p| {
            [
                center[0] + (p[0] - mid[0]) * scale,
                center[1] + (p[1] - mid[1]) * scale,
            ]
        })
        .collect()
}

impl Geometry {
    fn build(shape: &MaskShape, width: u32, height: u32) -> Result<Geometry, EngineError> {
        let (w, h) = (f64::from(width), f64::from(height));
        let side = w.min(h);
        Ok(match shape {
            MaskShape::Linear { point, angle_deg } => Geometry::Linear {
                point: to_px(*point, w, h)?,
                normal: direction(*angle_deg)?,
            },
            MaskShape::Mirror {
                center,
                angle_deg,
                half_width,
            } => Geometry::Mirror {
                center: to_px(*center, w, h)?,
                normal: direction(*angle_deg)?,
                half_width: length("half_width", *half_width)? * side,
            },
            MaskShape::Ellipse { center, radius } => Geometry::Ellipse {
                center: to_px(*center, w, h)?,
                radius: [
                    length("radius", radius[0])? * w,
                    length("radius", radius[1])? * h,
                ],
            },
            MaskShape::Circle { center, radius } => Geometry::Circle {
                center: to_px(*center, w, h)?,
                radius: length("radius", *radius)? * side,
            },
            MaskShape::Rectangle {
                center,
                half_size,
                corner_radius,
            } => {
                let half = [
                    length("half_size", half_size[0])? * w,
                    length("half_size", half_size[1])? * h,
                ];
                let corner = (length("corner_radius", *corner_radius)? * side)
                    .min(half[0])
                    .min(half[1]);
                Geometry::RoundRect {
                    center: to_px(*center, w, h)?,
                    half,
                    corner,
                }
            }
            MaskShape::Heart { center, size } => {
                let c = to_px(*center, w, h)?;
                Geometry::Polygon {
                    points: heart_points(c, length("size", *size)? * side),
                    fill: FillRule::NonZero,
                }
            }
            MaskShape::Star {
                center,
                outer_radius,
                inner_ratio,
                points,
                rotation_deg,
            } => {
                if !(3..=1000).contains(points) {
                    return Err(EngineError::InvalidShape("star needs 3 to 1000 points"));
                }
                let c = to_px(*center, w, h)?;
                let outer = length("outer_radius", *outer_radius)? * side;
                let inner = outer * f64::from(in_range("inner_ratio", *inner_ratio, 0.0, 1.0)?);
                finite("rotation_deg", *rotation_deg)?;
                let start = f64::from(*rotation_deg).to_radians() - std::f64::consts::FRAC_PI_2;
                let n = *points as usize * 2;
                let pts = (0..n)
                    .map(|i| {
                        let a = start + i as f64 * std::f64::consts::PI / f64::from(*points);
                        let r = if i % 2 == 0 { outer } else { inner };
                        [c[0] + r * a.cos(), c[1] + r * a.sin()]
                    })
                    .collect();
                Geometry::Polygon {
                    points: pts,
                    fill: FillRule::NonZero,
                }
            }
            MaskShape::Polygon { points, fill } => {
                if points.len() < 3 {
                    return Err(EngineError::InvalidShape("polygon needs at least 3 points"));
                }
                if points.len() > MAX_POINTS {
                    return Err(EngineError::InvalidShape("polygon has too many points"));
                }
                let pts = points
                    .iter()
                    .map(|p| to_px(*p, w, h))
                    .collect::<Result<Vec<_>, _>>()?;
                Geometry::Polygon {
                    points: pts,
                    fill: *fill,
                }
            }
            MaskShape::Path {
                start,
                segments,
                fill,
            } => {
                if segments.is_empty() {
                    return Err(EngineError::InvalidShape("path needs at least one segment"));
                }
                if segments.len() > MAX_SEGMENTS {
                    return Err(EngineError::InvalidShape("path has too many segments"));
                }
                let segs = segments
                    .iter()
                    .map(|s| {
                        Ok([
                            to_px(s.control1, w, h)?,
                            to_px(s.control2, w, h)?,
                            to_px(s.end, w, h)?,
                        ])
                    })
                    .collect::<Result<Vec<_>, EngineError>>()?;
                Geometry::Polygon {
                    points: flatten_path(to_px(*start, w, h)?, &segs),
                    fill: *fill,
                }
            }
        })
    }

    /// Signed distance (pixels) from `(px, py)` to the shape edge; negative inside.
    fn sdf(&self, px: f64, py: f64) -> f64 {
        match self {
            Geometry::Linear { point, normal } => {
                (px - point[0]) * normal[0] + (py - point[1]) * normal[1]
            }
            Geometry::Mirror {
                center,
                normal,
                half_width,
            } => ((px - center[0]) * normal[0] + (py - center[1]) * normal[1]).abs() - half_width,
            Geometry::Circle { center, radius } => (px - center[0]).hypot(py - center[1]) - radius,
            Geometry::Ellipse { center, radius } => {
                ellipse_sdf(px - center[0], py - center[1], *radius)
            }
            Geometry::RoundRect {
                center,
                half,
                corner,
            } => {
                let qx = (px - center[0]).abs() - (half[0] - corner);
                let qy = (py - center[1]).abs() - (half[1] - corner);
                qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner
            }
            Geometry::Polygon { points, fill } => polygon_sdf(points, *fill, px, py),
        }
    }
}

fn ellipse_sdf(dx: f64, dy: f64, r: [f64; 2]) -> f64 {
    if r[0] <= 0.0 || r[1] <= 0.0 {
        return dx.hypot(dy) + r[0].max(r[1]).max(1.0);
    }
    let k = (dx / r[0]).hypot(dy / r[1]);
    let grad = (dx / (r[0] * r[0])).hypot(dy / (r[1] * r[1]));
    if grad < 1e-12 {
        return -r[0].min(r[1]);
    }
    k * (k - 1.0) / grad
}

fn polygon_sdf(points: &[[f64; 2]], fill: FillRule, px: f64, py: f64) -> f64 {
    let n = points.len();
    let mut best = f64::MAX;
    let mut winding = 0i32;
    let mut crossings = 0u32;
    let mut a = points[n - 1];
    for &b in points {
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let (wx, wy) = (px - a[0], py - a[1]);
        let len2 = ex * ex + ey * ey;
        let t = if len2 > 0.0 {
            ((wx * ex + wy * ey) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dy) = (wx - ex * t, wy - ey * t);
        best = best.min(dx * dx + dy * dy);
        let cross = ex * wy - ey * wx;
        if a[1] <= py {
            if b[1] > py && cross > 0.0 {
                winding += 1;
            }
        } else if b[1] <= py && cross < 0.0 {
            winding -= 1;
        }
        if (a[1] > py) != (b[1] > py) && px < a[0] + (py - a[1]) / (b[1] - a[1]) * ex {
            crossings += 1;
        }
        a = b;
    }
    let inside = match fill {
        FillRule::NonZero => winding != 0,
        FillRule::EvenOdd => crossings % 2 == 1,
    };
    let d = best.sqrt();
    if inside { -d } else { d }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn render(shape: MaskShape, w: u32, h: u32) -> Mask {
        MaskSpec::new(shape).render(w, h).unwrap()
    }

    fn rel_err(actual: f64, expected: f64) -> f64 {
        (actual - expected).abs() / expected
    }

    #[test]
    fn mask_basics() {
        let m = Mask::from_alpha(2, 2, vec![0, 64, 128, 255]).unwrap();
        assert_eq!((m.width(), m.height()), (2, 2));
        assert_eq!(m.get(1, 1), Some(255));
        assert_eq!(m.get(2, 0), None);
        assert_eq!(m.get(0, 2), None);
        assert_eq!(m.inverted().data(), &[255, 191, 127, 0]);
        assert!((m.area() - (447.0 / 255.0)).abs() < 1e-12);
        assert!(Mask::from_alpha(2, 2, vec![0; 3]).is_err());
        assert!(Mask::from_alpha(0, 2, vec![]).is_err());
        assert_eq!(Mask::filled(2, 1, 9).unwrap().data(), &[9, 9]);
        assert!(Mask::filled(0, 1, 9).is_err());
    }

    #[test]
    fn multiply_intersects() {
        let a = Mask::from_alpha(2, 1, vec![255, 128]).unwrap();
        let b = Mask::from_alpha(2, 1, vec![255, 255]).unwrap();
        assert_eq!(a.multiply(&b).unwrap(), a);
        let z = Mask::filled(2, 1, 0).unwrap();
        assert_eq!(a.multiply(&z).unwrap().data(), &[0, 0]);
        let other = Mask::filled(1, 1, 0).unwrap();
        assert!(a.multiply(&other).is_err());
    }

    #[test]
    fn circle_area_matches_pi_r_squared() {
        for radius_px in [10.0f64, 37.5, 90.0] {
            let m = render(
                MaskShape::Circle {
                    center: [0.5, 0.5],
                    radius: (radius_px / 200.0) as f32,
                },
                200,
                200,
            );
            let expected = PI * radius_px * radius_px;
            assert!(
                rel_err(m.area(), expected) < 0.003,
                "r={radius_px}: {} vs {expected}",
                m.area()
            );
        }
    }

    #[test]
    fn circle_pixels_inside_outside_and_edge() {
        let m = render(
            MaskShape::Circle {
                center: [0.5, 0.5],
                radius: 0.255,
            },
            100,
            100,
        );
        assert_eq!(m.get(50, 50), Some(255));
        assert_eq!(m.get(2, 2), Some(0));
        assert_eq!(m.get(99, 50), Some(0));
        let edge = m.get(75, 50).unwrap();
        assert!(edge > 0 && edge < 255, "edge {edge}");
    }

    #[test]
    fn ellipse_area_matches_pi_a_b() {
        let m = render(
            MaskShape::Ellipse {
                center: [0.5, 0.5],
                radius: [0.4, 0.2],
            },
            300,
            200,
        );
        let expected = PI * 120.0 * 40.0;
        assert!(
            rel_err(m.area(), expected) < 0.01,
            "{} vs {expected}",
            m.area()
        );
        assert_eq!(m.get(150, 100), Some(255));
        assert_eq!(m.get(5, 5), Some(0));
    }

    #[test]
    fn degenerate_ellipse_is_empty_and_rectangle_exact_area() {
        let m = render(
            MaskShape::Ellipse {
                center: [0.5, 0.5],
                radius: [0.0, 0.2],
            },
            20,
            20,
        );
        assert_eq!(m.area(), 0.0);
        let r = render(
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [0.25, 0.125],
                corner_radius: 0.0,
            },
            64,
            64,
        );
        assert!((r.area() - 32.0 * 16.0).abs() < 1e-9, "{}", r.area());
    }

    #[test]
    fn rectangle_off_grid_has_fractional_area() {
        // x edges at 10.25 and 20.75 (10.5 wide), y edges at 4.0 and 8.0 (4 tall)
        let r = render(
            MaskShape::Rectangle {
                center: [15.5 / 40.0, 6.0 / 20.0],
                half_size: [5.25 / 40.0, 2.0 / 20.0],
                corner_radius: 0.0,
            },
            40,
            20,
        );
        assert!((r.area() - 42.0).abs() < 0.15, "{}", r.area());
    }

    #[test]
    fn rounded_rectangle_loses_corner_area() {
        let sharp = render(
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [0.4, 0.4],
                corner_radius: 0.0,
            },
            100,
            100,
        );
        let rounded = render(
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [0.4, 0.4],
                corner_radius: 0.1,
            },
            100,
            100,
        );
        let lost = (4.0 - PI) * 10.0 * 10.0;
        assert!((sharp.area() - rounded.area() - lost).abs() < 1.0);
        assert_eq!(rounded.get(10, 10), Some(0));
        assert_eq!(sharp.get(10, 10), Some(255));
        // a corner radius larger than the half size is clamped, giving a pill/circle
        let big = render(
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [0.4, 0.2],
                corner_radius: 5.0,
            },
            100,
            100,
        );
        assert!(big.area() > 0.0);
    }

    #[test]
    fn linear_mask_splits_plane() {
        // direction +x (angle 0): opaque left of x = 0.5
        let m = render(
            MaskShape::Linear {
                point: [0.5, 0.5],
                angle_deg: 0.0,
            },
            40,
            10,
        );
        assert_eq!(m.get(0, 3), Some(255));
        assert_eq!(m.get(19, 3), Some(255));
        assert_eq!(m.get(20, 3), Some(0));
        assert_eq!(m.get(39, 3), Some(0));
        assert!((m.area() - 200.0).abs() < 1e-9);
        // angle 90: direction +y, opaque above y = 0.5
        let v = render(
            MaskShape::Linear {
                point: [0.5, 0.5],
                angle_deg: 90.0,
            },
            10,
            10,
        );
        assert_eq!(v.get(3, 0), Some(255));
        assert_eq!(v.get(3, 9), Some(0));
    }

    #[test]
    fn mirror_mask_is_symmetric_band() {
        let m = render(
            MaskShape::Mirror {
                center: [0.5, 0.5],
                angle_deg: 0.0,
                half_width: 0.1,
            },
            100,
            100,
        );
        assert!((m.area() - 20.0 * 100.0).abs() < 1.0, "{}", m.area());
        assert_eq!(m.get(50, 5), Some(255));
        assert_eq!(m.get(5, 5), Some(0));
        for x in 0..50 {
            assert_eq!(m.get(x, 10), m.get(99 - x, 10));
        }
    }

    #[test]
    fn star_area_matches_formula() {
        let (n, outer, ratio) = (5u32, 0.4f32, 0.4f32);
        let m = render(
            MaskShape::Star {
                center: [0.5, 0.5],
                outer_radius: outer,
                inner_ratio: ratio,
                points: n,
                rotation_deg: 0.0,
            },
            400,
            400,
        );
        let (r_out, r_in) = (160.0f64, 64.0f64);
        let expected = f64::from(n) * r_out * r_in * (PI / f64::from(n)).sin();
        assert!(
            rel_err(m.area(), expected) < 0.005,
            "{} vs {expected}",
            m.area()
        );
        // first point is up: just below the top tip is inside, left of centre at tip height is not
        assert_eq!(m.get(200, 60), Some(255));
        assert_eq!(m.get(100, 60), Some(0));
        assert_eq!(m.get(200, 200), Some(255));
    }

    #[test]
    fn star_rotation_rotates_the_tip() {
        let spec = |rot| MaskShape::Star {
            center: [0.5, 0.5],
            outer_radius: 0.4,
            inner_ratio: 0.3,
            points: 4,
            rotation_deg: rot,
        };
        let a = render(spec(0.0), 100, 100);
        let b = render(spec(90.0), 100, 100);
        assert_eq!(a, b, "4 points repeat every 90 degrees");
        let c = render(spec(45.0), 100, 100);
        assert_ne!(a, c);
    }

    #[test]
    fn heart_is_centred_symmetric_with_plausible_area() {
        let m = render(
            MaskShape::Heart {
                center: [0.5, 0.5],
                size: 0.8,
            },
            200,
            200,
        );
        assert_eq!(m.get(100, 100), Some(255));
        assert_eq!(m.get(2, 2), Some(0));
        let a = m.area();
        assert!(a > 0.4 * 160.0 * 160.0 * 0.5 && a < 160.0 * 160.0, "{a}");
        for y in (0..200).step_by(7) {
            for x in 0..100 {
                let (l, r) = (m.get(x, y).unwrap(), m.get(199 - x, y).unwrap());
                assert!(l.abs_diff(r) <= 24, "({x},{y}) {l} vs {r}");
            }
        }
        // the cleft: top centre is empty while a lobe above it is filled
        let cleft_top = (0..100u32).find(|y| m.get(100, *y) == Some(255)).unwrap();
        let lobe_top = (0..100u32).find(|y| m.get(70, *y) == Some(255)).unwrap();
        assert!(lobe_top < cleft_top);
    }

    #[test]
    fn polygon_triangle_area_and_rules() {
        let tri = |fill| MaskShape::Polygon {
            points: vec![[0.1, 0.1], [0.9, 0.1], [0.5, 0.9]],
            fill,
        };
        let m = render(tri(FillRule::EvenOdd), 100, 100);
        let expected = 0.5 * 80.0 * 80.0;
        assert!(rel_err(m.area(), expected) < 0.003, "{}", m.area());
        assert_eq!(render(tri(FillRule::NonZero), 100, 100), m);
    }

    #[test]
    fn even_odd_versus_non_zero_on_a_pentagram() {
        let pts: Vec<[f32; 2]> = (0..5)
            .map(|i| {
                let a = (i * 2) as f64 * 2.0 * PI / 5.0 - PI / 2.0;
                [0.5 + 0.4 * a.cos() as f32, 0.5 + 0.4 * a.sin() as f32]
            })
            .collect();
        let eo = render(
            MaskShape::Polygon {
                points: pts.clone(),
                fill: FillRule::EvenOdd,
            },
            200,
            200,
        );
        let nz = render(
            MaskShape::Polygon {
                points: pts,
                fill: FillRule::NonZero,
            },
            200,
            200,
        );
        assert_eq!(
            eo.get(100, 100),
            Some(0),
            "even-odd leaves the pentagon hole"
        );
        assert_eq!(nz.get(100, 100), Some(255), "non-zero fills it");
        assert!(nz.area() > eo.area());
    }

    #[test]
    fn bezier_circle_area() {
        let k = 0.552_284_8f32;
        let (cx, cy, r) = (0.5f32, 0.5f32, 0.3f32);
        let seg = |c1: [f32; 2], c2: [f32; 2], end: [f32; 2]| CubicSegment {
            control1: c1,
            control2: c2,
            end,
        };
        let path = MaskShape::Path {
            start: [cx + r, cy],
            segments: vec![
                seg([cx + r, cy + k * r], [cx + k * r, cy + r], [cx, cy + r]),
                seg([cx - k * r, cy + r], [cx - r, cy + k * r], [cx - r, cy]),
                seg([cx - r, cy - k * r], [cx - k * r, cy - r], [cx, cy - r]),
                seg([cx + k * r, cy - r], [cx + r, cy - k * r], [cx + r, cy]),
            ],
            fill: FillRule::NonZero,
        };
        let m = render(path, 300, 300);
        let expected = PI * 90.0 * 90.0;
        assert!(
            rel_err(m.area(), expected) < 0.004,
            "{} vs {expected}",
            m.area()
        );
    }

    #[test]
    fn feather_is_symmetric_and_preserves_area() {
        let hard = render(
            MaskShape::Circle {
                center: [0.5, 0.5],
                radius: 0.3,
            },
            200,
            200,
        );
        let soft = MaskSpec {
            feather: 20.0,
            ..MaskSpec::new(MaskShape::Circle {
                center: [0.5, 0.5],
                radius: 0.3,
            })
        }
        .render(200, 200)
        .unwrap();
        assert!(
            rel_err(soft.area(), hard.area()) < 0.01,
            "{} vs {}",
            soft.area(),
            hard.area()
        );
        // on the edge (radius 60): half alpha; inside by feather/2 full; outside by feather/2 empty
        let (inner, outer) = (soft.get(159, 100).unwrap(), soft.get(160, 100).unwrap());
        assert!(inner > outer);
        assert!(
            (u16::from(inner) + u16::from(outer)).abs_diff(255) <= 3,
            "{inner} {outer}"
        );
        assert_eq!(soft.get(100 + 49, 100), Some(255));
        assert_eq!(soft.get(100 + 71, 100), Some(0));
        // monotone falloff along a radius
        let mut last = 255;
        for x in 100..200 {
            let v = soft.get(x, 100).unwrap();
            assert!(v <= last);
            last = v;
        }
    }

    #[test]
    fn expansion_and_contraction_change_radius() {
        let r = |exp: f32| {
            MaskSpec {
                expansion: exp,
                ..MaskSpec::new(MaskShape::Circle {
                    center: [0.5, 0.5],
                    radius: 0.25,
                })
            }
            .render(200, 200)
            .unwrap()
        };
        assert!(rel_err(r(10.0).area(), PI * 60.0 * 60.0) < 0.004);
        assert!(rel_err(r(-10.0).area(), PI * 40.0 * 40.0) < 0.006);
        assert_eq!(r(-60.0).area(), 0.0);
    }

    #[test]
    fn invert_complements_exactly() {
        let spec = MaskSpec::new(MaskShape::Circle {
            center: [0.5, 0.5],
            radius: 0.3,
        });
        let m = spec.render(50, 50).unwrap();
        let inv = MaskSpec {
            invert: true,
            ..spec
        }
        .render(50, 50)
        .unwrap();
        assert_eq!(inv, m.inverted());
        assert!((m.area() + inv.area() - 2500.0).abs() < 1e-9);
    }

    #[test]
    fn hostile_shapes_are_typed_errors() {
        let bad: Vec<MaskShape> = vec![
            MaskShape::Circle {
                center: [f32::NAN, 0.5],
                radius: 0.1,
            },
            MaskShape::Circle {
                center: [0.5, 0.5],
                radius: -0.1,
            },
            MaskShape::Circle {
                center: [0.5, f32::INFINITY],
                radius: 0.1,
            },
            MaskShape::Linear {
                point: [0.5, 0.5],
                angle_deg: f32::NAN,
            },
            MaskShape::Mirror {
                center: [0.5, 0.5],
                angle_deg: 0.0,
                half_width: f32::NAN,
            },
            MaskShape::Ellipse {
                center: [0.5, 0.5],
                radius: [0.1, f32::NAN],
            },
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [-1.0, 0.1],
                corner_radius: 0.0,
            },
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [0.1, 0.1],
                corner_radius: f32::NAN,
            },
            MaskShape::Heart {
                center: [0.5, 0.5],
                size: f32::NAN,
            },
            MaskShape::Star {
                center: [0.5, 0.5],
                outer_radius: 0.3,
                inner_ratio: 0.5,
                points: 2,
                rotation_deg: 0.0,
            },
            MaskShape::Star {
                center: [0.5, 0.5],
                outer_radius: 0.3,
                inner_ratio: 1.5,
                points: 5,
                rotation_deg: 0.0,
            },
            MaskShape::Star {
                center: [0.5, 0.5],
                outer_radius: 0.3,
                inner_ratio: 0.5,
                points: 5,
                rotation_deg: f32::NAN,
            },
            MaskShape::Polygon {
                points: vec![[0.0, 0.0], [1.0, 1.0]],
                fill: FillRule::EvenOdd,
            },
            MaskShape::Polygon {
                points: vec![[0.0, 0.0], [1.0, f32::NAN], [0.0, 1.0]],
                fill: FillRule::EvenOdd,
            },
            MaskShape::Polygon {
                points: vec![[0.0, 0.0]; MAX_POINTS + 1],
                fill: FillRule::EvenOdd,
            },
            MaskShape::Path {
                start: [0.0, 0.0],
                segments: vec![],
                fill: FillRule::EvenOdd,
            },
            MaskShape::Path {
                start: [0.0, 0.0],
                segments: vec![
                    CubicSegment {
                        control1: [0.0; 2],
                        control2: [0.0; 2],
                        end: [0.0; 2],
                    };
                    MAX_SEGMENTS + 1
                ],
                fill: FillRule::EvenOdd,
            },
            MaskShape::Path {
                start: [0.0, 0.0],
                segments: vec![CubicSegment {
                    control1: [f32::NAN, 0.0],
                    control2: [0.0; 2],
                    end: [0.0; 2],
                }],
                fill: FillRule::EvenOdd,
            },
        ];
        for (i, shape) in bad.into_iter().enumerate() {
            assert!(MaskSpec::new(shape).render(8, 8).is_err(), "case {i}");
        }
        let ok = MaskShape::Circle {
            center: [0.5, 0.5],
            radius: 0.1,
        };
        for spec in [
            MaskSpec {
                feather: f32::NAN,
                ..MaskSpec::new(ok.clone())
            },
            MaskSpec {
                feather: -1.0,
                ..MaskSpec::new(ok.clone())
            },
            MaskSpec {
                expansion: f32::INFINITY,
                ..MaskSpec::new(ok.clone())
            },
        ] {
            assert!(spec.render(8, 8).is_err());
        }
        assert!(MaskSpec::new(ok.clone()).render(0, 8).is_err());
        assert!(MaskSpec::new(ok).render(8, 20000).is_err());
    }

    #[test]
    fn one_by_one_and_degenerate_polygons_do_not_panic() {
        let spec = MaskSpec::new(MaskShape::Circle {
            center: [0.5, 0.5],
            radius: 0.4,
        });
        assert_eq!(spec.render(1, 1).unwrap().data().len(), 1);
        // all points identical (zero-length edges)
        let poly = MaskShape::Polygon {
            points: vec![[0.5, 0.5]; 4],
            fill: FillRule::NonZero,
        };
        assert_eq!(render(poly, 8, 8).area(), 0.0);
    }

    #[test]
    fn mask_is_deterministic_across_thread_counts() {
        let spec = MaskSpec {
            feather: 3.0,
            ..MaskSpec::new(MaskShape::Heart {
                center: [0.5, 0.5],
                size: 0.7,
            })
        };
        let render_in = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| spec.render(120, 90).unwrap())
        };
        assert_eq!(render_in(1), render_in(4));
    }
}
