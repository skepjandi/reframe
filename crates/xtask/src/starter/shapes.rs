//! The sticker pack: six shapes authored here as flat-colour vector geometry (polygons with a
//! nonzero-winding fill, so a ring is one layer with two opposite windings). The generator
//! rasterizes the same geometry to 512x512 straight-alpha PNG — the format the media image
//! path loads — and writes the SVG master beside it with identical polygons.

use image::ImageEncoder;

use crate::error::XtaskError;

/// Rendered edge length in pixels.
pub const SIZE: usize = 512;
/// Supersampling factor per axis for antialiased edges.
const SS: usize = 4;

type Pt = (f64, f64);

pub struct Shape {
    pub key: &'static str,
    pub name: &'static str,
    /// Drawn in order; each layer is polygons plus a straight RGBA colour.
    pub layers: Vec<(Vec<Vec<Pt>>, [u8; 4])>,
}

const WHITE: [u8; 4] = [246, 243, 236, 255];
const LIME: [u8; 4] = [163, 216, 99, 255];
const GOLD: [u8; 4] = [255, 203, 92, 255];
const RED: [u8; 4] = [233, 84, 84, 255];
const INK: [u8; 4] = [43, 46, 52, 255];

/// Signed area; positive is counter-clockwise in the y-down pixel space.
fn winding(polygon: &[Pt]) -> f64 {
    let mut sum = 0.0;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        sum += a.0 * b.1 - b.0 * a.1;
    }
    sum
}

/// The polygon with its winding direction forced.
fn forced(polygon: &[Pt], ccw: bool) -> Vec<Pt> {
    let w = winding(polygon);
    if (w > 0.0) == ccw || w == 0.0 {
        polygon.to_vec()
    } else {
        polygon.iter().rev().copied().collect()
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// A rectangle with corners of radius `r`, approximated by 12-point arcs.
fn rounded(x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> Vec<Pt> {
    let corners = [
        (x1 - r, y0 + r, -std::f64::consts::FRAC_PI_2),
        (x1 - r, y1 - r, 0.0),
        (x0 + r, y1 - r, std::f64::consts::FRAC_PI_2),
        (x0 + r, y0 + r, std::f64::consts::PI),
    ];
    let mut pts = Vec::with_capacity(52);
    for (cx, cy, start) in corners {
        for step in 0..13 {
            let a = start + f64::from(step) * std::f64::consts::FRAC_PI_2 / 12.0;
            pts.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

fn circle(cx: f64, cy: f64, r: f64) -> Vec<Pt> {
    (0..36)
        .map(|i| {
            let a = f64::from(i) * std::f64::consts::TAU / 36.0;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// A five-point star, points up.
fn star(cx: f64, cy: f64, outer: f64, inner: f64) -> Vec<Pt> {
    (0..10)
        .map(|i| {
            let top = i % 2 == 0;
            let r = if top { outer } else { inner };
            let a = -std::f64::consts::FRAC_PI_2 + f64::from(i) * std::f64::consts::PI / 5.0;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// The classic parametric heart, scaled onto the canvas.
fn heart(cx: f64, cy: f64, scale: f64) -> Vec<Pt> {
    (0..160)
        .map(|i| {
            let t = f64::from(i) * std::f64::consts::TAU / 160.0;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            (cx + x * scale, cy - y * scale)
        })
        .collect()
}

/// A sparkle burst: `spikes` alternating long and short rays.
fn burst(cx: f64, cy: f64, spikes: usize, long: f64, short: f64) -> Vec<Pt> {
    (0..spikes * 2)
        .map(|i| {
            let r = if i % 2 == 0 { long } else { short };
            let a = i as f64 * std::f64::consts::TAU / (spikes * 2) as f64;
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn arrow() -> Shape {
    // A bold block arrow pointing right, with a lime chevron in the shaft.
    let head = vec![(300.0, 128.0), (452.0, 256.0), (300.0, 384.0)];
    let shaft = rect(60.0, 196.0, 330.0, 316.0);
    let chevron = vec![(150.0, 256.0), (220.0, 216.0), (220.0, 296.0)];
    Shape {
        key: "arrow",
        name: "Arrow",
        layers: vec![(vec![shaft, head], INK), (vec![chevron], LIME)],
    }
}

fn star_sticker() -> Shape {
    Shape {
        key: "star",
        name: "Star",
        layers: vec![(vec![star(256.0, 268.0, 220.0, 92.0)], GOLD)],
    }
}

fn heart_sticker() -> Shape {
    Shape {
        key: "heart",
        name: "Heart",
        layers: vec![
            (vec![heart(256.0, 246.0, 13.0)], RED),
            (vec![circle(196.0, 178.0, 34.0)], WHITE),
        ],
    }
}

fn burst_sticker() -> Shape {
    Shape {
        key: "burst",
        name: "Burst",
        layers: vec![
            (vec![burst(256.0, 256.0, 8, 236.0, 84.0)], GOLD),
            (vec![circle(256.0, 256.0, 64.0)], WHITE),
        ],
    }
}

fn frame_sticker() -> Shape {
    // One layer, two windings: the inner rounded rectangle runs against the outer one, so
    // the nonzero rule leaves a ring.
    let outer = forced(&rounded(36.0, 36.0, 476.0, 476.0, 64.0), true);
    let inner = forced(&rounded(92.0, 92.0, 420.0, 420.0, 40.0), false);
    Shape {
        key: "frame",
        name: "Frame",
        layers: vec![(vec![outer, inner], WHITE)],
    }
}

fn bubble_sticker() -> Shape {
    // A rounded speech bubble with a tail, plus three ink dots.
    let body = forced(&rounded(56.0, 88.0, 456.0, 320.0, 48.0), true);
    let tail = forced(&[(140.0, 300.0), (108.0, 420.0), (246.0, 312.0)], true);
    let dots: Vec<Vec<Pt>> = (0..3)
        .map(|i| circle(176.0 + f64::from(i) * 80.0, 204.0, 15.0))
        .collect();
    Shape {
        key: "speech-bubble",
        name: "Speech bubble",
        layers: vec![(vec![body, tail], LIME), (dots, INK)],
    }
}

pub fn shapes() -> Vec<Shape> {
    vec![
        arrow(),
        star_sticker(),
        heart_sticker(),
        burst_sticker(),
        frame_sticker(),
        bubble_sticker(),
    ]
}

// ------------------------------------------------------------ rasterizing

/// Adds one subsample run `[x0, x1)` on subsample row `row` to the coverage grid.
fn mark(coverage: &mut [u16], row: usize, x0: f64, x1: f64) {
    let first = (x0 * SS as f64).floor().max(0.0) as usize;
    let last = (x1 * SS as f64).ceil().min((SIZE * SS) as f64) as usize;
    for sub in first..last {
        let x = (sub as f64 + 0.5) / SS as f64;
        if x < x0 || x >= x1 {
            continue;
        }
        let pixel = (row / SS) * SIZE + sub / SS;
        coverage[pixel] = coverage[pixel].saturating_add(1);
    }
}

/// Fills `coverage` (one u16 per pixel) with the layer's nonzero-winding coverage.
fn cover(coverage: &mut [u16], polygons: &[Vec<Pt>]) {
    let rows = SIZE * SS;
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for row in 0..rows {
        let y = (row as f64 + 0.5) / SS as f64;
        crossings.clear();
        for polygon in polygons {
            let n = polygon.len();
            for i in 0..n {
                let a = polygon[i];
                let b = polygon[(i + 1) % n];
                let (above, below) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                if above.1 <= y && y < below.1 {
                    let x = above.0 + (y - above.1) * (below.0 - above.0) / (below.1 - above.1);
                    let wind = if b.1 > a.1 { 1 } else { -1 };
                    crossings.push((x, wind));
                }
            }
        }
        if crossings.is_empty() {
            continue;
        }
        crossings.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut wind = 0i32;
        let mut open_x = 0.0;
        for &(x, w) in crossings.iter() {
            if wind == 0 {
                open_x = x;
            }
            wind += w;
            if wind == 0 {
                mark(coverage, row, open_x, x);
            }
        }
        debug_assert_eq!(wind, 0, "a polygon is not closed");
    }
}

/// Blends a straight-alpha colour over the buffer.
fn blend(dst: &mut [u8], index: usize, color: [u8; 4], alpha: f64) {
    let a = ((alpha * color[3] as f64).round().clamp(0.0, 255.0)) as u32;
    if a == 0 {
        return;
    }
    let base = index * 4;
    let out_a = a + u32::from(dst[base + 3]) * (255 - a) / 255;
    if out_a == 0 {
        dst[base..base + 4].fill(0);
        return;
    }
    for c in 0..3 {
        let src = u32::from(color[c]) * a;
        let under = u32::from(dst[base + c]) * u32::from(dst[base + 3]) * (255 - a) / 255;
        dst[base + c] = ((src + under) / out_a).clamp(0, 255) as u8;
    }
    dst[base + 3] = out_a.clamp(0, 255) as u8;
}

/// Straight-alpha RGBA8 pixels for the shape, antialiased by 4x4 supersampling.
pub fn rgba(shape: &Shape) -> Vec<u8> {
    let mut out = vec![0u8; SIZE * SIZE * 4];
    for (polygons, color) in &shape.layers {
        let mut coverage = vec![0u16; SIZE * SIZE];
        cover(&mut coverage, &polygons[..]);
        for (i, hits) in coverage.iter().enumerate() {
            blend(&mut out, i, *color, f64::from(*hits) / (SS * SS) as f64);
        }
    }
    out
}

/// PNG bytes for the shape.
pub fn png_bytes(shape: &Shape) -> Result<Vec<u8>, XtaskError> {
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    encoder
        .write_image(
            &rgba(shape),
            SIZE as u32,
            SIZE as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| XtaskError::Starter(e.to_string()))?;
    Ok(out)
}

// ------------------------------------------------------------ SVG master

fn hex(color: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

/// SVG text for the shape: the same polygons, the same layer order.
pub fn svg_text(shape: &Shape) -> String {
    let mut out = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"512\" height=\"512\" viewBox=\"0 0 512 512\">\n",
    );
    for (polygons, color) in &shape.layers {
        for polygon in polygons {
            out.push_str("  <polygon points=\"");
            for (i, (x, y)) in polygon.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                out.push_str(&format!("{x:.2},{y:.2}"));
            }
            out.push_str(&format!("\" fill=\"{}\"/>\n", hex(*color)));
        }
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    type Pixel = (usize, usize);
    type ProbeCase = (&'static str, &'static [Pixel], &'static [Pixel]);

    #[test]
    fn every_shape_is_drawn_and_transparent_where_it_should_be() {
        let cases: &[ProbeCase] = &[
            ("arrow", &[(240, 250)], &[(4, 4)]),
            ("star", &[(256, 268)], &[(20, 20)]),
            ("heart", &[(256, 300)], &[(4, 4)]),
            ("burst", &[(256, 256)], &[(10, 10)]),
            // The frame's centre sits in the hole; the ring is what is drawn.
            ("frame", &[(56, 256)], &[(256, 256)]),
            ("speech-bubble", &[(256, 204)], &[(40, 60)]),
        ];
        let all = shapes();
        for (key, opaque, empty) in cases {
            let shape = all
                .iter()
                .find(|s| s.key == *key)
                .unwrap_or_else(|| panic!("no shape {key}"));
            let px = rgba(shape);
            for (x, y) in *opaque {
                assert_eq!(
                    px[4 * (y * SIZE + x) + 3],
                    255,
                    "{key} is hollow at {x},{y}"
                );
            }
            for (x, y) in *empty {
                assert_eq!(px[4 * (y * SIZE + x) + 3], 0, "{key} bleeds at {x},{y}");
            }
        }
    }

    #[test]
    fn corners_stay_transparent() {
        for shape in shapes() {
            let px = rgba(&shape);
            assert_eq!(px[3], 0, "{} bleeds into the corner", shape.key);
        }
    }

    #[test]
    fn every_polygon_is_closed_and_finite() {
        for shape in shapes() {
            for (polygons, _) in shape.layers {
                for polygon in polygons {
                    assert!(polygon.len() >= 3, "{} has a degenerate polygon", shape.key);
                    assert!(
                        polygon.iter().all(|(x, y)| x.is_finite() && y.is_finite()),
                        "{} has a non-finite point",
                        shape.key
                    );
                }
            }
        }
    }

    #[test]
    fn svg_masters_wrap_the_same_geometry() {
        for shape in shapes() {
            let svg = svg_text(&shape);
            assert!(svg.starts_with("<svg "), "{}", shape.key);
            assert!(svg.ends_with("</svg>\n"), "{}", shape.key);
            let polygons = svg.matches("<polygon").count();
            let total: usize = shape.layers.iter().map(|(p, _)| p.len()).sum();
            assert_eq!(polygons, total, "{} svg lost a polygon", shape.key);
        }
    }
}
