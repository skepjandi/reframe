//! Tone curves: monotone cubic (Fritsch-Carlson PCHIP) splines through control points, baked to
//! 256-entry tables.

use crate::error::FxError;

pub const MIN_POINTS: usize = 2;
pub const MAX_POINTS: usize = 32;
pub const LUT_LEN: usize = 256;

/// A curve through control points `(input, output)`, both in 0..=1, strictly increasing in
/// input. Inputs outside the first and last point hold the end values. If the outputs are
/// non-decreasing the curve is monotone (no overshoot between points).
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    points: Vec<(f32, f32)>,
}

impl Default for Curve {
    fn default() -> Curve {
        Curve::identity()
    }
}

impl Curve {
    pub fn identity() -> Curve {
        Curve {
            points: vec![(0.0, 0.0), (1.0, 1.0)],
        }
    }

    pub fn new(points: &[(f32, f32)]) -> Result<Curve, FxError> {
        let name = "curve";
        if !(MIN_POINTS..=MAX_POINTS).contains(&points.len()) {
            return Err(FxError::bad_param(
                name,
                format!(
                    "needs {MIN_POINTS}..={MAX_POINTS} points, got {}",
                    points.len()
                ),
            ));
        }
        let mut last_x = f32::NEG_INFINITY;
        for &(x, y) in points {
            if !x.is_finite()
                || !y.is_finite()
                || !(0.0..=1.0).contains(&x)
                || !(0.0..=1.0).contains(&y)
            {
                return Err(FxError::bad_param(
                    name,
                    format!("point ({x}, {y}) is outside 0..=1"),
                ));
            }
            if x <= last_x {
                return Err(FxError::bad_param(
                    name,
                    "point inputs must be strictly increasing",
                ));
            }
            last_x = x;
        }
        Ok(Curve {
            points: points.to_vec(),
        })
    }

    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    /// True when every control point lies on `y = x`.
    pub fn is_identity(&self) -> bool {
        self.points.iter().all(|&(x, y)| x == y)
    }

    fn slopes(&self) -> Vec<f32> {
        let p = &self.points;
        let n = p.len();
        let h: Vec<f32> = p.windows(2).map(|w| w[1].0 - w[0].0).collect();
        let d: Vec<f32> = p
            .windows(2)
            .zip(&h)
            .map(|(w, h)| (w[1].1 - w[0].1) / h)
            .collect();
        if n == 2 {
            return vec![d[0]; 2];
        }
        let mut m = vec![0.0f32; n];
        for k in 1..n - 1 {
            if d[k - 1] * d[k] > 0.0 {
                let w1 = 2.0 * h[k] + h[k - 1];
                let w2 = h[k] + 2.0 * h[k - 1];
                m[k] = (w1 + w2) / (w1 / d[k - 1] + w2 / d[k]);
            }
        }
        m[0] = end_slope(h[0], h[1], d[0], d[1]);
        m[n - 1] = end_slope(h[n - 2], h[n - 3], d[n - 2], d[n - 3]);
        m
    }

    /// Output for `x`, clamped to 0..=1.
    pub fn eval(&self, x: f32) -> f32 {
        self.eval_with(x, &self.slopes())
    }

    fn eval_with(&self, x: f32, m: &[f32]) -> f32 {
        let p = &self.points;
        let last = p.len() - 1;
        if x.partial_cmp(&p[0].0) != Some(std::cmp::Ordering::Greater) {
            return p[0].1;
        }
        if x >= p[last].0 {
            return p[last].1;
        }
        let k = p.partition_point(|&(px, _)| px <= x) - 1;
        let (x0, y0) = p[k];
        let (x1, y1) = p[k + 1];
        let h = x1 - x0;
        let t = (x - x0) / h;
        let (t2, t3) = (t * t, t * t * t);
        let v = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * h * m[k]
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * h * m[k + 1];
        v.clamp(0.0, 1.0)
    }

    /// The curve sampled at `i / 255` for `i in 0..256`.
    pub fn lut(&self) -> [f32; LUT_LEN] {
        let m = self.slopes();
        let mut out = [0.0; LUT_LEN];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.eval_with(i as f32 / 255.0, &m);
        }
        out
    }

    pub fn lut_u8(&self) -> [u8; LUT_LEN] {
        self.lut().map(crate::color::to_byte)
    }
}

/// Fritsch-Carlson three-point end slope, limited to keep monotonicity.
fn end_slope(h0: f32, h1: f32, d0: f32, d1: f32) -> f32 {
    let m = ((2.0 * h0 + h1) * d0 - h0 * d1) / (h0 + h1);
    if m.signum() != d0.signum() {
        0.0
    } else if d0.signum() != d1.signum() && m.abs() > 3.0 * d0.abs() {
        3.0 * d0
    } else {
        m
    }
}

/// Reads a baked table at a continuous value in 0..1.
pub fn lookup(lut: &[f32; LUT_LEN], v: f32) -> f32 {
    let pos = v.clamp(0.0, 1.0) * 255.0;
    let i = (pos as usize).min(LUT_LEN - 2);
    let t = pos - i as f32;
    lut[i] + (lut[i + 1] - lut[i]) * t
}

/// Master, per-channel and luma curves. All identity by default.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Curves {
    pub master: Curve,
    pub red: Curve,
    pub green: Curve,
    pub blue: Curve,
    pub luma: Curve,
}

impl Curves {
    pub fn is_identity(&self) -> bool {
        self.master.is_identity()
            && self.red.is_identity()
            && self.green.is_identity()
            && self.blue.is_identity()
            && self.luma.is_identity()
    }

    pub(crate) fn compile(&self) -> CompiledCurves {
        let opt = |c: &Curve| (!c.is_identity()).then(|| Box::new(c.lut()));
        CompiledCurves {
            master: opt(&self.master),
            channels: [opt(&self.red), opt(&self.green), opt(&self.blue)],
            luma: opt(&self.luma),
        }
    }
}

type Table = Box<[f32; LUT_LEN]>;

#[derive(Debug, Clone)]
pub(crate) struct CompiledCurves {
    master: Option<Table>,
    channels: [Option<Table>; 3],
    luma: Option<Table>,
}

impl CompiledCurves {
    /// Master, then per channel, then luma (which shifts all channels by the luma change).
    pub(crate) fn apply(&self, mut rgb: [f32; 3]) -> [f32; 3] {
        if let Some(t) = &self.master {
            rgb = rgb.map(|v| lookup(t, v));
        }
        for (v, t) in rgb.iter_mut().zip(&self.channels) {
            if let Some(t) = t {
                *v = lookup(t, *v);
            }
        }
        if let Some(t) = &self.luma {
            let l = crate::color::luma(rgb);
            let delta = lookup(t, l) - l;
            rgb = rgb.map(|v| v + delta);
        }
        rgb
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_lut_is_a_ramp() {
        let lut = Curve::identity().lut();
        for (i, v) in lut.iter().enumerate() {
            assert!((v - i as f32 / 255.0).abs() < 1e-6);
        }
        assert_eq!(Curve::identity().lut_u8()[..3], [0, 1, 2]);
        assert!(Curve::default().is_identity());
        assert!(
            Curve::new(&[(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)])
                .unwrap()
                .is_identity()
        );
        assert!(Curves::default().is_identity());
    }

    #[test]
    fn spline_passes_through_control_points() {
        let pts = [(0.0, 0.0), (0.25, 0.1), (0.5, 0.6), (0.75, 0.9), (1.0, 1.0)];
        let c = Curve::new(&pts).unwrap();
        for (x, y) in pts {
            assert!((c.eval(x) - y).abs() < 1e-6, "{x}");
        }
        assert_eq!(c.points().len(), 5);
    }

    #[test]
    fn monotone_points_give_monotone_lut() {
        for pts in [
            vec![(0.0, 0.0), (0.1, 0.5), (0.2, 0.52), (1.0, 1.0)],
            vec![(0.0, 0.2), (0.5, 0.2), (1.0, 0.9)],
            vec![(0.3, 0.1), (0.4, 0.9)],
            vec![(0.0, 0.0), (0.9, 0.05), (0.95, 1.0), (1.0, 1.0)],
        ] {
            let lut = Curve::new(&pts).unwrap().lut();
            assert!(lut.windows(2).all(|w| w[1] >= w[0] - 1e-6), "{pts:?}");
            assert!(lut.iter().all(|v| (0.0..=1.0).contains(v)));
        }
    }

    #[test]
    fn extrapolation_holds_end_values() {
        let c = Curve::new(&[(0.2, 0.3), (0.8, 0.7)]).unwrap();
        assert_eq!(c.eval(0.0), 0.3);
        assert_eq!(c.eval(1.0), 0.7);
        assert_eq!(c.eval(f32::NAN), 0.3);
    }

    #[test]
    fn s_curve_darkens_shadows_and_lifts_highlights() {
        let c = Curve::new(&[(0.0, 0.0), (0.25, 0.15), (0.75, 0.85), (1.0, 1.0)]).unwrap();
        assert!(c.eval(0.25) < 0.25 && c.eval(0.75) > 0.75);
    }

    #[test]
    fn validation_rejects_bad_points() {
        for pts in [
            vec![],
            vec![(0.0, 0.0)],
            vec![(0.0, 0.0), (0.0, 1.0)],
            vec![(0.5, 0.0), (0.2, 1.0)],
            vec![(0.0, 0.0), (1.5, 1.0)],
            vec![(0.0, -0.1), (1.0, 1.0)],
            vec![(0.0, f32::NAN), (1.0, 1.0)],
            vec![(0.0, 0.0), (f32::INFINITY, 1.0)],
            (0..33).map(|i| (i as f32 / 40.0, 0.5)).collect(),
        ] {
            assert!(
                matches!(Curve::new(&pts), Err(FxError::BadParam { .. })),
                "{pts:?}"
            );
        }
    }

    #[test]
    fn compiled_curves_apply_in_order() {
        let mut curves = Curves::default();
        let inv = Curve::new(&[(0.0, 1.0), (1.0, 0.0)]).unwrap();
        curves.master = inv.clone();
        let c = curves.compile();
        let out = c.apply([0.0, 0.5, 1.0]);
        assert!((out[0] - 1.0).abs() < 1e-6 && out[2].abs() < 1e-6);
        curves.red = inv;
        let out = curves.compile().apply([0.0, 0.5, 1.0]);
        assert!(out[0].abs() < 1e-6);
        let luma = Curves {
            luma: Curve::new(&[(0.0, 0.2), (1.0, 1.0)]).unwrap(),
            ..Curves::default()
        };
        assert!(!luma.is_identity());
        let out = luma.compile().apply([0.0, 0.0, 0.0]);
        assert!((out[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn lookup_interpolates_and_clamps() {
        let lut = Curve::identity().lut();
        assert!((lookup(&lut, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(lookup(&lut, 2.0), 1.0);
        assert_eq!(lookup(&lut, -2.0), 0.0);
    }

    proptest::proptest! {
        #[test]
        fn eval_is_bounded_for_any_valid_curve(
            ys in proptest::collection::vec(0.0f32..=1.0, 2..12), x in -1.0f32..2.0
        ) {
            let n = ys.len();
            let pts: Vec<(f32, f32)> = ys.iter().enumerate().map(|(i, &y)| (i as f32 / (n - 1) as f32, y)).collect();
            let c = Curve::new(&pts).unwrap();
            let v = c.eval(x);
            proptest::prop_assert!((0.0..=1.0).contains(&v));
        }

        #[test]
        fn sorted_outputs_stay_monotone(mut ys in proptest::collection::vec(0.0f32..=1.0, 2..12)) {
            ys.sort_by(|a, b| a.total_cmp(b));
            let n = ys.len();
            let pts: Vec<(f32, f32)> = ys.iter().enumerate().map(|(i, &y)| (i as f32 / (n - 1) as f32, y)).collect();
            let lut = Curve::new(&pts).unwrap().lut();
            proptest::prop_assert!(lut.windows(2).all(|w| w[1] >= w[0] - 1e-5));
        }
    }
}
