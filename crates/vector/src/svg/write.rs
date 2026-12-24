//! Writes path data in the form the core reads: absolute commands, numbers rounded to a hundredth
//! of a unit so that a shape with many points stays within the core's byte limit.

use reframe_core::graphic::path::{MAX_BYTES, MAX_COORD, MAX_SEGMENTS, Seg};
use std::fmt::Write;

/// Path data with every point moved by `-(x, y)`, so that it is relative to its node's box.
/// `None` when a number is not finite or too large, or the path is over the core's limits.
pub fn path_data(segs: &[Seg], x: f64, y: f64) -> Option<String> {
    if segs.len() > MAX_SEGMENTS {
        return None;
    }
    let mut out = String::new();
    for seg in segs {
        match seg {
            Seg::MoveTo(p) => {
                out.push('M');
                point(&mut out, *p, x, y)?;
            }
            Seg::LineTo(p) => {
                out.push('L');
                point(&mut out, *p, x, y)?;
            }
            Seg::QuadTo(a, b) => {
                out.push('Q');
                point(&mut out, *a, x, y)?;
                out.push(' ');
                point(&mut out, *b, x, y)?;
            }
            Seg::CubicTo(a, b, c) => {
                out.push('C');
                point(&mut out, *a, x, y)?;
                out.push(' ');
                point(&mut out, *b, x, y)?;
                out.push(' ');
                point(&mut out, *c, x, y)?;
            }
            Seg::Close => out.push('Z'),
        }
        if out.len() > MAX_BYTES {
            return None;
        }
    }
    Some(out)
}

fn point(out: &mut String, p: [f64; 2], x: f64, y: f64) -> Option<()> {
    number(out, p[0] - x)?;
    out.push(' ');
    number(out, p[1] - y)
}

fn number(out: &mut String, v: f64) -> Option<()> {
    if !v.is_finite() || v.abs() > MAX_COORD {
        return None;
    }
    let rounded = (v * 100.0).round() / 100.0;
    // Writing -0 would cost a byte and mean nothing.
    if rounded == 0.0 {
        out.push('0');
    } else {
        write!(out, "{rounded}").ok()?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_points_and_rounds() {
        let segs = [
            Seg::MoveTo([10.004, 5.0]),
            Seg::LineTo([30.0, 5.0]),
            Seg::Close,
        ];
        assert_eq!(path_data(&segs, 10.0, 5.0).as_deref(), Some("M0 0L20 0Z"));
    }

    #[test]
    fn refuses_numbers_that_are_not_finite_or_too_large() {
        assert_eq!(path_data(&[Seg::MoveTo([f64::NAN, 0.0])], 0.0, 0.0), None);
        assert_eq!(path_data(&[Seg::MoveTo([2.0e6, 0.0])], 0.0, 0.0), None);
    }
}
