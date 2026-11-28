//! Pyramidal Lucas-Kanade point tracking and Shi-Tomasi feature selection.

use crate::gray::Gray;

#[derive(Debug, Clone)]
pub struct Pyramid {
    levels: Vec<Gray>,
    grads: Vec<(Gray, Gray)>,
}

impl Pyramid {
    /// Builds up to `levels` levels, stopping before a side would drop under 16 pixels.
    pub fn build(base: &Gray, levels: usize) -> Pyramid {
        let mut pyramid = vec![base.clone()];
        while pyramid.len() < levels.max(1) {
            let Some(last) = pyramid.last() else { break };
            if last.width() < 32 || last.height() < 32 {
                break;
            }
            let next = last.blur(0.8).downsample();
            pyramid.push(next);
        }
        let grads = pyramid.iter().map(Gray::gradients).collect();
        Pyramid {
            levels: pyramid,
            grads,
        }
    }

    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    pub fn base(&self) -> &Gray {
        &self.levels[0]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LkConfig {
    /// Half-size of the square integration window.
    pub radius: usize,
    pub iterations: usize,
    pub epsilon: f32,
    /// Minimum smallest eigenvalue of the window gradient matrix per pixel.
    pub min_eigen: f32,
}

impl Default for LkConfig {
    fn default() -> LkConfig {
        LkConfig {
            radius: 6,
            iterations: 25,
            epsilon: 0.01,
            min_eigen: 1.0,
        }
    }
}

/// Tracks `point` (pixel coordinates in the base image of `prev`) into `next`. Returns the new
/// position, or `None` when the window lacks texture or the point leaves the image.
pub fn track_point(
    prev: &Pyramid,
    next: &Pyramid,
    point: (f32, f32),
    cfg: &LkConfig,
) -> Option<(f32, f32)> {
    let levels = prev.level_count().min(next.level_count());
    let (mut dx, mut dy) = (0.0f32, 0.0f32);
    let r = cfg.radius as isize;
    let area = ((2 * r + 1) * (2 * r + 1)) as f32;
    for level in (0..levels).rev() {
        let scale = (1u32 << level) as f32;
        let (px, py) = (point.0 / scale, point.1 / scale);
        let img = &prev.levels[level];
        let jmg = &next.levels[level];
        let (gx, gy) = &prev.grads[level];
        let (mut gxx, mut gxy, mut gyy) = (0.0f32, 0.0f32, 0.0f32);
        for j in -r..=r {
            for i in -r..=r {
                let (x, y) = (px + i as f32, py + j as f32);
                let (ix, iy) = (gx.sample(x, y), gy.sample(x, y));
                gxx += ix * ix;
                gxy += ix * iy;
                gyy += iy * iy;
            }
        }
        let tr = gxx + gyy;
        let det = gxx * gyy - gxy * gxy;
        let min_eig = 0.5 * (tr - (tr * tr - 4.0 * det).max(0.0).sqrt());
        let textured = min_eig / area >= cfg.min_eigen && det > 1e-9;
        if textured {
            for _ in 0..cfg.iterations {
                let (mut bx, mut by) = (0.0f32, 0.0f32);
                for j in -r..=r {
                    for i in -r..=r {
                        let (x, y) = (px + i as f32, py + j as f32);
                        let diff = img.sample(x, y) - jmg.sample(x + dx, y + dy);
                        bx += diff * gx.sample(x, y);
                        by += diff * gy.sample(x, y);
                    }
                }
                let sx = (gyy * bx - gxy * by) / det;
                let sy = (-gxy * bx + gxx * by) / det;
                dx += sx;
                dy += sy;
                if sx.abs() < cfg.epsilon && sy.abs() < cfg.epsilon {
                    break;
                }
                if !(dx.is_finite() && dy.is_finite()) {
                    return None;
                }
            }
        } else if level == 0 {
            return None;
        }
        if level > 0 {
            dx *= 2.0;
            dy *= 2.0;
        }
    }
    let (nx, ny) = (point.0 + dx, point.1 + dy);
    let base = prev.base();
    let inside = nx >= 0.0
        && ny >= 0.0
        && nx <= (base.width() - 1) as f32
        && ny <= (base.height() - 1) as f32;
    (inside && nx.is_finite() && ny.is_finite()).then_some((nx, ny))
}

/// Tracks forward, then back, and keeps only points that return within `max_error` pixels.
pub fn track_checked(
    prev: &Pyramid,
    next: &Pyramid,
    point: (f32, f32),
    max_error: f32,
    cfg: &LkConfig,
) -> Option<(f32, f32)> {
    let fwd = track_point(prev, next, point, cfg)?;
    let back = track_point(next, prev, fwd, cfg)?;
    ((back.0 - point.0).hypot(back.1 - point.1) <= max_error).then_some(fwd)
}

/// An integer pixel rectangle `[x0, x1) x [y0, y1)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

/// Shi-Tomasi corners (smallest structure-tensor eigenvalue) inside `region`, strongest first,
/// at least `min_distance` apart, at least `border` away from the image edge and with response
/// at least `quality` times the strongest.
pub fn good_features(
    g: &Gray,
    region: Region,
    max: usize,
    min_distance: usize,
    quality: f32,
    border: usize,
) -> Vec<(f32, f32)> {
    let (w, h) = (g.width(), g.height());
    let x0 = region.x0.max(border);
    let y0 = region.y0.max(border);
    let x1 = region.x1.min(w.saturating_sub(border));
    let y1 = region.y1.min(h.saturating_sub(border));
    if x1 <= x0 || y1 <= y0 || max == 0 {
        return Vec::new();
    }
    let (gx, gy) = g.blur(1.0).gradients();
    let product = |a: &Gray, b: &Gray| {
        let data = a.data().iter().zip(b.data()).map(|(p, q)| p * q).collect();
        Gray::from_vec(w, h, data).map(|m| m.blur(1.5))
    };
    let (Ok(sxx), Ok(sxy), Ok(syy)) = (product(&gx, &gx), product(&gx, &gy), product(&gy, &gy))
    else {
        return Vec::new();
    };
    let mut scored: Vec<(f32, usize, usize)> = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = y * w + x;
            let (a, b, c) = (sxx.data()[i], sxy.data()[i], syy.data()[i]);
            let tr = a + c;
            let eig = 0.5 * (tr - ((a - c) * (a - c) + 4.0 * b * b).sqrt());
            scored.push((eig, x, y));
        }
    }
    scored.sort_by(|p, q| q.0.total_cmp(&p.0).then(p.2.cmp(&q.2)).then(p.1.cmp(&q.1)));
    let best = scored.first().map_or(0.0, |s| s.0);
    if best <= 1e-6 {
        return Vec::new();
    }
    let mut picked: Vec<(f32, f32)> = Vec::new();
    let md2 = (min_distance * min_distance) as f32;
    for &(eig, x, y) in &scored {
        if eig < quality * best || picked.len() >= max {
            break;
        }
        let (fx, fy) = (x as f32, y as f32);
        if picked
            .iter()
            .all(|p| (p.0 - fx).powi(2) + (p.1 - fy).powi(2) >= md2)
        {
            picked.push((fx, fy));
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{texture, view};

    #[test]
    fn pyramid_levels() {
        let g = Gray::new(128, 96, 1.0).unwrap();
        assert_eq!(Pyramid::build(&g, 4).level_count(), 3);
        assert_eq!(Pyramid::build(&g, 0).level_count(), 1);
        assert_eq!(Pyramid::build(&g, 2).base().width(), 128);
        let small = Gray::new(20, 20, 1.0).unwrap();
        assert_eq!(Pyramid::build(&small, 5).level_count(), 1);
    }

    #[test]
    fn tracks_subpixel_and_large_shifts() {
        let big = texture(300, 240, 11, 3.0);
        let a = view(&big, 40.0, 40.0, 160, 120);
        let pa = Pyramid::build(&a, 4);
        for (sx, sy) in [(1.3f32, -0.7f32), (6.0, 4.0), (-7.0, 6.0)] {
            let b = view(&big, 40.0 + sx, 40.0 + sy, 160, 120);
            let pb = Pyramid::build(&b, 4);
            let p = (80.0, 60.0);
            let q = track_point(&pa, &pb, p, &LkConfig::default()).unwrap();
            // content moved by -s in the new frame
            assert!(
                (q.0 - (p.0 - sx)).abs() < 0.1 && (q.1 - (p.1 - sy)).abs() < 0.1,
                "{sx},{sy}: {q:?}"
            );
        }
    }

    #[test]
    fn flat_and_outside_points_fail() {
        let flat = Gray::new(64, 64, 10.0).unwrap();
        let p = Pyramid::build(&flat, 3);
        assert!(track_point(&p, &p, (32.0, 32.0), &LkConfig::default()).is_none());
        let big = texture(120, 90, 3, 2.0);
        let a = Pyramid::build(&big, 3);
        let moved = view(&big, 30.0, 0.0, 120, 90);
        let b = Pyramid::build(&moved, 3);
        assert!(track_point(&a, &b, (5.0, 40.0), &LkConfig::default()).is_none());
    }

    #[test]
    fn forward_backward_check_accepts_good_points() {
        let big = texture(200, 160, 5, 2.0);
        let a = Pyramid::build(&view(&big, 20.0, 20.0, 128, 96), 3);
        let b = Pyramid::build(&view(&big, 22.0, 21.0, 128, 96), 3);
        assert!(track_checked(&a, &b, (64.0, 48.0), 0.5, &LkConfig::default()).is_some());
        assert!(track_checked(&a, &b, (64.0, 48.0), -1.0, &LkConfig::default()).is_none());
    }

    #[test]
    fn features_prefer_corners_and_respect_spacing() {
        let mut g = Gray::new(64, 64, 20.0).unwrap();
        for y in 20..40 {
            for x in 20..40 {
                g.data_mut()[y * 64 + x] = 200.0;
            }
        }
        let r = Region {
            x0: 0,
            y0: 0,
            x1: 64,
            y1: 64,
        };
        let f = good_features(&g, r, 4, 8, 0.1, 4);
        assert_eq!(f.len(), 4);
        for (x, y) in &f {
            let near = |c: f32| (c - 20.0).abs() <= 3.0 || (c - 39.0).abs() <= 3.0;
            assert!(near(*x) && near(*y), "{x},{y}");
        }
        for i in 0..f.len() {
            for j in 0..i {
                assert!((f[i].0 - f[j].0).hypot(f[i].1 - f[j].1) >= 8.0);
            }
        }
        assert!(good_features(&Gray::new(64, 64, 5.0).unwrap(), r, 4, 4, 0.1, 4).is_empty());
        assert!(
            good_features(
                &g,
                Region {
                    x0: 30,
                    y0: 30,
                    x1: 30,
                    y1: 40
                },
                4,
                4,
                0.1,
                0
            )
            .is_empty()
        );
        assert!(good_features(&g, r, 0, 4, 0.1, 4).is_empty());
    }
}
