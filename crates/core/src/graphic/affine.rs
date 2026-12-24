//! 2D affine maps for placing nodes. Ported from OpenDesigner (MPL-2.0, the same owner).

/// `x' = a x + c y + e`, `y' = b x + d y + f`: the layout of `tiny_skia::Transform::from_row`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITY: Affine = Affine {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn translate(x: f64, y: f64) -> Affine {
        Affine {
            e: x,
            f: y,
            ..Affine::IDENTITY
        }
    }

    pub fn scale(x: f64, y: f64) -> Affine {
        Affine {
            a: x,
            d: y,
            ..Affine::IDENTITY
        }
    }

    /// A turn of `degrees` clockwise on a screen whose y axis points down.
    pub fn rotate(degrees: f64) -> Affine {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Affine {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    /// The map that applies `self` after `first`.
    pub fn after(self, first: Affine) -> Affine {
        Affine {
            a: self.a * first.a + self.c * first.b,
            b: self.b * first.a + self.d * first.b,
            c: self.a * first.c + self.c * first.d,
            d: self.b * first.c + self.d * first.d,
            e: self.a * first.e + self.c * first.f + self.e,
            f: self.b * first.e + self.d * first.f + self.f,
        }
    }

    /// `self`, with `point` staying where it is.
    pub fn about(self, point: [f64; 2]) -> Affine {
        Affine::translate(point[0], point[1])
            .after(self)
            .after(Affine::translate(-point[0], -point[1]))
    }

    pub fn apply(self, point: [f64; 2]) -> [f64; 2] {
        let [x, y] = point;
        [
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        ]
    }

    /// The map back, when there is one.
    pub fn inverse(self) -> Option<Affine> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Some(Affine {
            a,
            b,
            c,
            d,
            e: -(a * self.e + c * self.f),
            f: -(b * self.e + d * self.f),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9,
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn rotation_is_clockwise_on_a_screen() {
        near(Affine::rotate(90.0).apply([1.0, 0.0]), [0.0, 1.0]);
        near(
            Affine::rotate(90.0).about([1.0, 1.0]).apply([1.0, 1.0]),
            [1.0, 1.0],
        );
    }

    #[test]
    fn after_applies_the_right_map_first_and_inverse_undoes_it() {
        let m = Affine::translate(10.0, 0.0).after(Affine::scale(2.0, 3.0));
        near(m.apply([1.0, 1.0]), [12.0, 3.0]);
        near(m.inverse().unwrap().apply([12.0, 3.0]), [1.0, 1.0]);
        assert!(Affine::scale(0.0, 1.0).inverse().is_none());
    }
}
