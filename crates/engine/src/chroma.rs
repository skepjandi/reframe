//! Chroma key in the YCbCr chroma plane (BT.601 full range on sRGB-encoded values).
//!
//! For each pixel the distance `d` between its `(Cb, Cr)` and the key's, both in -0.5..=0.5, drives
//! the kept fraction `t`:
//!
//! ```text
//! t = 0                                 d <= similarity           (keyed out)
//! t = (d - similarity) / smoothness     similarity < d < similarity + smoothness
//! t = 1                                 beyond                    (kept)
//! ```
//!
//! (`smoothness == 0` is a hard threshold.) Output alpha is `original_alpha * t`, plus the
//! optional shadow.
//!
//! * **Spill suppression**: the component of the pixel's chroma along the key's chroma direction
//!   is reduced by `spill` (0 = none, 1 = removed completely); luma is unchanged.
//! * **Edge intensity**: in the soft edge (`0 < t < 1`) the despill amount is raised from `spill`
//!   towards 1 by `edge_intensity * (1 - t)`, cleaning the key-coloured fringe.
//! * **Shadow**: keyed-out pixels darker than the key keep a black shadow with alpha
//!   `shadow * (1 - t) * (Yk - Y) / Yk`.

use rayon::prelude::*;
use reframe_frame::{Raster, Sample};

use crate::error::EngineError;
use crate::util::{build_frame, in_range};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromaKey {
    pub key: [u8; 3],
    pub similarity: f32,
    pub smoothness: f32,
    pub spill: f32,
    pub edge_intensity: f32,
    pub shadow: f32,
}

impl ChromaKey {
    /// Defaults tuned for a typical screen: similarity 0.25, smoothness 0.1, spill 0.5.
    pub fn new(key: [u8; 3]) -> ChromaKey {
        ChromaKey {
            key,
            similarity: 0.25,
            smoothness: 0.1,
            spill: 0.5,
            edge_intensity: 0.0,
            shadow: 0.0,
        }
    }

    pub fn green() -> ChromaKey {
        ChromaKey::new([0, 255, 0])
    }

    pub fn blue() -> ChromaKey {
        ChromaKey::new([0, 0, 255])
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        in_range("similarity", self.similarity, 0.0, 1.0)?;
        in_range("smoothness", self.smoothness, 0.0, 1.0)?;
        in_range("spill", self.spill, 0.0, 1.0)?;
        in_range("edge_intensity", self.edge_intensity, 0.0, 1.0)?;
        in_range("shadow", self.shadow, 0.0, 1.0)?;
        Ok(())
    }
}

/// `(Y, Cb, Cr)` of an RGB triple. Up to white, Y is in 0..=1 and Cb/Cr in -0.5..=0.5.
pub fn rgb_to_ycbcr<S: Sample>(rgb: [S; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(Sample::unit);
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    [y, (b - y) / 1.772, (r - y) / 1.402]
}

fn ycbcr_to_rgb<S: Sample>(y: f32, cb: f32, cr: f32) -> [S; 3] {
    let r = y + 1.402 * cr;
    let b = y + 1.772 * cb;
    let g = (y - 0.299 * r - 0.114 * b) / 0.587;
    [S::from_unit(r), S::from_unit(g), S::from_unit(b)]
}

struct Prepared {
    key_y: f32,
    key_chroma: [f32; 2],
    key_dir: Option<[f32; 2]>,
    key: ChromaKey,
}

impl Prepared {
    fn new(key: ChromaKey) -> Prepared {
        let [key_y, cb, cr] = rgb_to_ycbcr(key.key);
        let mag = cb.hypot(cr);
        Prepared {
            key_y,
            key_chroma: [cb, cr],
            key_dir: (mag > 1e-4).then(|| [cb / mag, cr / mag]),
            key,
        }
    }

    fn pixel<S: Sample>(&self, p: [S; 4]) -> [S; 4] {
        let [y, cb, cr] = rgb_to_ycbcr([p[0], p[1], p[2]]);
        let d = (cb - self.key_chroma[0]).hypot(cr - self.key_chroma[1]);
        let k = &self.key;
        let t = if k.smoothness <= f32::EPSILON {
            if d > k.similarity { 1.0 } else { 0.0 }
        } else {
            ((d - k.similarity) / k.smoothness).clamp(0.0, 1.0)
        };
        let amount = (k.spill
            + (1.0 - k.spill) * k.edge_intensity * (1.0 - t) * f32::from(t < 1.0))
        .clamp(0.0, 1.0);
        let rgb = match self.key_dir {
            Some(u) if amount > 0.0 => {
                let along = (cb * u[0] + cr * u[1]).max(0.0);
                ycbcr_to_rgb(y, cb - u[0] * along * amount, cr - u[1] * along * amount)
            }
            _ => [p[0], p[1], p[2]],
        };
        let shadow = if k.shadow > 0.0 && self.key_y > 1e-4 {
            k.shadow * (1.0 - t) * ((self.key_y - y) / self.key_y).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = p[3].unit();
        let alpha = (t + shadow).min(1.0);
        let out_alpha = S::alpha_from_unit(a * alpha);
        if alpha <= 0.0 || out_alpha == S::default() {
            return [S::default(); 4];
        }
        let weight = t / alpha;
        let c = |v: S| S::from_unit(v.unit() * weight);
        [c(rgb[0]), c(rgb[1]), c(rgb[2]), out_alpha]
    }
}

/// Applies the key to every pixel; the output keeps straight alpha.
pub fn chroma_key<S: Sample>(frame: &Raster<S>, key: &ChromaKey) -> Result<Raster<S>, EngineError> {
    key.validate()?;
    let prepared = Prepared::new(*key);
    let src = frame.data();
    let row_len = frame.row_len();
    build_frame(frame.width(), frame.height(), |y, row| {
        let line = &src[y as usize * row_len..(y as usize + 1) * row_len];
        for (out, p) in row.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
            out.copy_from_slice(&prepared.pixel([p[0], p[1], p[2], p[3]]));
        }
    })
}

/// Parallel helper used by tests and callers that want only the matte (alpha) plane.
pub fn key_matte<S: Sample>(frame: &Raster<S>, key: &ChromaKey) -> Result<Vec<S>, EngineError> {
    key.validate()?;
    let prepared = Prepared::new(*key);
    Ok(frame
        .data()
        .par_chunks_exact(4)
        .map(|p| prepared.pixel([p[0], p[1], p[2], p[3]])[3])
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::{BlendMode, composite};
    use proptest::prelude::*;
    use reframe_frame::Frame;

    fn one(key: &ChromaKey, p: [u8; 4]) -> [u8; 4] {
        let f = Frame::from_rgba(1, 1, p.to_vec()).unwrap();
        chroma_key(&f, key).unwrap().pixel(0, 0).unwrap()
    }

    #[test]
    fn ycbcr_known_values() {
        let [y, cb, cr] = rgb_to_ycbcr([255u8, 255, 255]);
        assert!((y - 1.0).abs() < 1e-6 && cb.abs() < 1e-6 && cr.abs() < 1e-6);
        let [y, cb, cr] = rgb_to_ycbcr([0u8, 0, 255]);
        assert!((y - 0.114).abs() < 1e-6 && (cb - 0.5).abs() < 1e-6);
        assert!(cr < 0.0);
        let [_, _, cr] = rgb_to_ycbcr([255u8, 0, 0]);
        assert!((cr - 0.5).abs() < 1e-6);
        // round trip
        for rgb in [[10u8, 200, 30], [255, 0, 255], [0, 0, 0], [128, 128, 128]] {
            let [y, cb, cr] = rgb_to_ycbcr(rgb);
            assert_eq!(ycbcr_to_rgb::<u8>(y, cb, cr), rgb);
        }
    }

    #[test]
    fn key_colour_is_removed_and_distant_colours_kept() {
        let key = ChromaKey {
            spill: 0.0,
            ..ChromaKey::green()
        };
        assert_eq!(one(&key, [0, 255, 0, 255]), [0, 0, 0, 0]);
        assert_eq!(one(&key, [255, 0, 0, 255]), [255, 0, 0, 255]);
        assert_eq!(one(&key, [128, 128, 128, 255]), [128, 128, 128, 255]);
        assert_eq!(one(&key, [255, 255, 255, 255]), [255, 255, 255, 255]);
    }

    #[test]
    fn darker_greens_of_the_same_chroma_are_also_keyed() {
        let key = ChromaKey {
            spill: 0.0,
            ..ChromaKey::green()
        };
        // same chroma direction but a different magnitude is a different chroma point; use the
        // exact same chroma by scaling the colour towards black within tolerance
        assert_eq!(one(&key, [0, 200, 0, 255])[3], 0);
        assert_eq!(one(&key, [10, 230, 10, 255])[3], 0);
    }

    #[test]
    fn similarity_threshold_is_exact_in_chroma_distance() {
        let rgb = [200u8, 200, 60];
        let key_rgb = [0u8, 255, 0];
        let [_, kcb, kcr] = rgb_to_ycbcr(key_rgb);
        let [_, cb, cr] = rgb_to_ycbcr(rgb);
        let d = (cb - kcb).hypot(cr - kcr);
        let mk = |sim: f32| ChromaKey {
            similarity: sim,
            smoothness: 0.0,
            spill: 0.0,
            ..ChromaKey::new(key_rgb)
        };
        assert_eq!(one(&mk(d - 0.01), [rgb[0], rgb[1], rgb[2], 255])[3], 255);
        assert_eq!(one(&mk(d + 0.01), [rgb[0], rgb[1], rgb[2], 255])[3], 0);
    }

    #[test]
    fn smoothness_ramps_alpha_linearly_in_distance() {
        let key_rgb = [0u8, 255, 0];
        let [_, kcb, kcr] = rgb_to_ycbcr(key_rgb);
        let rgb = [180u8, 220, 90];
        let [_, cb, cr] = rgb_to_ycbcr(rgb);
        let d = (cb - kcb).hypot(cr - kcr);
        for frac in [0.25f32, 0.5, 0.75] {
            let smooth = 0.2;
            let key = ChromaKey {
                similarity: d - frac * smooth,
                smoothness: smooth,
                spill: 0.0,
                ..ChromaKey::new(key_rgb)
            };
            let a = one(&key, [rgb[0], rgb[1], rgb[2], 255])[3];
            let expected = (frac * 255.0).round() as u8;
            assert!(a.abs_diff(expected) <= 1, "frac {frac}: {a} vs {expected}");
        }
    }

    #[test]
    fn original_alpha_is_multiplied() {
        let key = ChromaKey {
            spill: 0.0,
            ..ChromaKey::green()
        };
        assert_eq!(one(&key, [255, 0, 0, 100]), [255, 0, 0, 100]);
        assert_eq!(one(&key, [0, 255, 0, 100]), [0, 0, 0, 0]);
        assert_eq!(one(&key, [255, 0, 0, 0]), [0, 0, 0, 0]);
    }

    #[test]
    fn despill_removes_the_key_component_and_keeps_luma() {
        let key = ChromaKey {
            similarity: 0.05,
            smoothness: 0.0,
            spill: 1.0,
            ..ChromaKey::green()
        };
        // a greenish skin tone: kept (far enough from green), but with spill
        let px = [200u8, 180, 150, 255];
        let out = one(&key, px);
        let [y0, cb0, cr0] = rgb_to_ycbcr([px[0], px[1], px[2]]);
        let [y1, cb1, cr1] = rgb_to_ycbcr([out[0], out[1], out[2]]);
        assert!((y0 - y1).abs() < 0.01, "luma {y0} -> {y1}");
        let [_, kcb, kcr] = rgb_to_ycbcr([0u8, 255, 0]);
        let mag = kcb.hypot(kcr);
        let along0 = (cb0 * kcb + cr0 * kcr) / mag;
        let along1 = (cb1 * kcb + cr1 * kcr) / mag;
        assert!(along0 > 0.0, "test pixel must have spill");
        assert!(along1.abs() < 0.01, "spill {along0} -> {along1}");
        assert_eq!(out[3], 255);
    }

    #[test]
    fn despill_amount_scales_and_ignores_pixels_without_spill() {
        let base = ChromaKey {
            similarity: 0.05,
            smoothness: 0.0,
            ..ChromaKey::green()
        };
        let px = [200u8, 180, 150, 255];
        let none = one(&ChromaKey { spill: 0.0, ..base }, px);
        assert_eq!(&none[..3], &px[..3]);
        let half = one(&ChromaKey { spill: 0.5, ..base }, px);
        let full = one(&ChromaKey { spill: 1.0, ..base }, px);
        assert!(half[1] < px[1] || half[0] > px[0]);
        assert!(i32::from(full[1]) <= i32::from(half[1]));
        // magenta is opposite the key: no spill component, unchanged
        let magenta = [200u8, 50, 200, 255];
        assert_eq!(one(&ChromaKey { spill: 1.0, ..base }, magenta), magenta);
    }

    #[test]
    fn gray_key_has_no_despill_direction() {
        let key = ChromaKey {
            spill: 1.0,
            ..ChromaKey::new([128, 128, 128])
        };
        let key = ChromaKey {
            similarity: 0.05,
            ..key
        };
        assert_eq!(one(&key, [200, 40, 40, 255]), [200, 40, 40, 255]);
        assert_eq!(one(&key, [128, 128, 128, 255])[3], 0);
    }

    #[test]
    fn shadow_keeps_darkness_of_keyed_pixels() {
        let [ky, _, _] = rgb_to_ycbcr([0u8, 255, 0]);
        let key = ChromaKey {
            shadow: 1.0,
            spill: 0.0,
            ..ChromaKey::green()
        };
        // a dark green of the same chroma but lower luma: chroma distance to key differs, so use
        // a smooth wide similarity to key it out while it is darker
        let key = ChromaKey {
            similarity: 0.5,
            ..key
        };
        let px = [0u8, 100, 0, 255];
        let [y, _, _] = rgb_to_ycbcr([0u8, 100, 0]);
        let out = one(&key, px);
        let expected_alpha = ((ky - y) / ky * 255.0).round() as u8;
        assert!(
            out[3].abs_diff(expected_alpha) <= 1,
            "{out:?} vs {expected_alpha}"
        );
        assert_eq!(&out[..3], &[0, 0, 0], "shadow is black");
        // a brighter-than-key pixel adds no shadow
        let bright = one(&key, [0, 255, 0, 255]);
        assert_eq!(bright, [0, 0, 0, 0]);
        let none = one(&ChromaKey { shadow: 0.0, ..key }, px);
        assert_eq!(none, [0, 0, 0, 0]);
    }

    #[test]
    fn edge_intensity_strengthens_despill_in_the_soft_edge_only() {
        let key_rgb = [0u8, 255, 0];
        let [_, kcb, kcr] = rgb_to_ycbcr(key_rgb);
        let rgb = [160u8, 200, 100];
        let [_, cb, cr] = rgb_to_ycbcr(rgb);
        let d = (cb - kcb).hypot(cr - kcr);
        let soft = ChromaKey {
            similarity: d - 0.05,
            smoothness: 0.2,
            spill: 0.0,
            edge_intensity: 0.0,
            ..ChromaKey::new(key_rgb)
        };
        let a = one(&soft, [rgb[0], rgb[1], rgb[2], 255]);
        let b = one(
            &ChromaKey {
                edge_intensity: 1.0,
                ..soft
            },
            [rgb[0], rgb[1], rgb[2], 255],
        );
        assert!(b[1] < a[1] || b[0] > a[0], "{a:?} vs {b:?}");
        assert_eq!(a[3], b[3]);
        // fully kept pixel (t == 1): edge intensity has no effect
        let far = [255u8, 0, 0, 255];
        assert_eq!(
            one(&soft, far),
            one(
                &ChromaKey {
                    edge_intensity: 1.0,
                    ..soft
                },
                far
            )
        );
    }

    #[test]
    fn synthetic_green_screen_composite() {
        // 16x16 green screen with a 6x6 red square subject, composited over blue
        let mut screen = Frame::filled(16, 16, [0, 255, 0, 255]).unwrap();
        for y in 5..11 {
            for x in 5..11 {
                screen.set_pixel(x, y, [220, 30, 30, 255]);
            }
        }
        let keyed = chroma_key(
            &screen,
            &ChromaKey {
                spill: 0.0,
                ..ChromaKey::green()
            },
        )
        .unwrap();
        let mut out = Frame::filled(16, 16, [0, 0, 255, 255]).unwrap();
        composite(&mut out, &keyed, BlendMode::Normal, 1.0, None).unwrap();
        for y in 0..16 {
            for x in 0..16 {
                let expected = if (5..11).contains(&x) && (5..11).contains(&y) {
                    [220, 30, 30, 255]
                } else {
                    [0, 0, 255, 255]
                };
                assert_eq!(out.pixel(x, y).unwrap(), expected, "({x},{y})");
            }
        }
        let matte = key_matte(
            &screen,
            &ChromaKey {
                spill: 0.0,
                ..ChromaKey::green()
            },
        )
        .unwrap();
        assert_eq!(matte.iter().filter(|a| **a == 255).count(), 36);
        assert_eq!(matte.iter().filter(|a| **a == 0).count(), 256 - 36);
    }

    #[test]
    fn blue_screen_preset() {
        let key = ChromaKey {
            spill: 0.0,
            ..ChromaKey::blue()
        };
        assert_eq!(one(&key, [0, 0, 255, 255])[3], 0);
        assert_eq!(one(&key, [0, 255, 0, 255])[3], 255);
    }

    #[test]
    fn invalid_parameters_are_rejected() {
        let f = Frame::new(1, 1).unwrap();
        let base = ChromaKey::green();
        for bad in [
            ChromaKey {
                similarity: f32::NAN,
                ..base
            },
            ChromaKey {
                smoothness: -0.1,
                ..base
            },
            ChromaKey { spill: 1.1, ..base },
            ChromaKey {
                edge_intensity: f32::INFINITY,
                ..base
            },
            ChromaKey {
                shadow: 2.0,
                ..base
            },
        ] {
            assert!(chroma_key(&f, &bad).is_err());
            assert!(key_matte(&f, &bad).is_err());
        }
    }

    proptest! {
        #[test]
        fn never_panics_and_alpha_never_exceeds_input(
            p in any::<[u8; 4]>(), key in any::<[u8; 3]>(),
            sim in 0.0f32..=1.0, smooth in 0.0f32..=1.0, spill in 0.0f32..=1.0,
            edge in 0.0f32..=1.0, shadow in 0.0f32..=1.0
        ) {
            let k = ChromaKey { key, similarity: sim, smoothness: smooth, spill, edge_intensity: edge, shadow: 0.0 };
            let out = one(&k, p);
            prop_assert!(out[3] <= p[3]);
            let with_shadow = one(&ChromaKey { shadow, ..k }, p);
            prop_assert!(with_shadow[3] <= p[3]);
            prop_assert!(with_shadow[3] >= out[3].saturating_sub(1));
        }

        #[test]
        fn larger_similarity_never_increases_alpha(p in any::<[u8; 3]>(), s1 in 0.0f32..=1.0, s2 in 0.0f32..=1.0) {
            let (lo, hi) = if s1 <= s2 { (s1, s2) } else { (s2, s1) };
            let mk = |sim| ChromaKey { similarity: sim, smoothness: 0.1, spill: 0.0, ..ChromaKey::green() };
            let a_lo = one(&mk(lo), [p[0], p[1], p[2], 255])[3];
            let a_hi = one(&mk(hi), [p[0], p[1], p[2], 255])[3];
            prop_assert!(a_hi <= a_lo);
        }
    }
}
