//! Per-character, per-word and per-line text animation as pure functions of progress.
//!
//! [`element_state`] maps `(element index, element count, progress 0..=1)` to an
//! [`ElementState`]. Every effect is neutral at progress 1 (the finished text) and typewriter,
//! fade, bounce, slide, pop and glitch start hidden or displaced at progress 0; wave is a loop
//! effect that is neutral at both ends.

use std::f32::consts::{PI, TAU};

use crate::color::hash01;
use crate::error::{FxError, check_range};

/// Which pieces of text animate independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Elements appear one after another, no easing.
    Typewriter,
    /// Elements fade in.
    Fade,
    /// Elements drop from above and bounce to rest.
    Bounce,
    /// Elements slide in from the left while fading in.
    Slide,
    /// Elements scale up from nothing with a slight overshoot.
    Pop,
    /// Elements ride a travelling sine wave that fades in and out with progress.
    Wave,
    /// Elements jitter and flicker, settling as progress approaches 1.
    Glitch,
}

impl Effect {
    pub const ALL: [Effect; 7] = [
        Effect::Typewriter,
        Effect::Fade,
        Effect::Bounce,
        Effect::Slide,
        Effect::Pop,
        Effect::Wave,
        Effect::Glitch,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Effect::Typewriter => "Typewriter",
            Effect::Fade => "Fade",
            Effect::Bounce => "Bounce",
            Effect::Slide => "Slide",
            Effect::Pop => "Pop",
            Effect::Wave => "Wave",
            Effect::Glitch => "Glitch",
        }
    }
}

/// Largest accepted stagger: below 1 so every element keeps a non-empty animation window.
pub const MAX_STAGGER: f32 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextAnimation {
    pub unit: Unit,
    pub effect: Effect,
    /// Fraction of the timeline spent staggering element starts, `0.0..=0.95`.
    pub stagger: f32,
    pub seed: u64,
}

impl TextAnimation {
    pub fn new(unit: Unit, effect: Effect) -> TextAnimation {
        TextAnimation {
            unit,
            effect,
            stagger: 0.5,
            seed: 0,
        }
    }

    pub fn validate(&self) -> Result<(), FxError> {
        check_range(
            "stagger",
            f64::from(self.stagger),
            0.0,
            f64::from(MAX_STAGGER),
        )
    }
}

/// How one element is drawn. Offsets are in ems (multiples of the font size).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElementState {
    pub alpha: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
}

impl ElementState {
    /// The same for text of this size, to be combined with other movements.
    pub fn piece(self, size: f32) -> super::Piece {
        super::Piece {
            alpha: self.alpha,
            offset: [self.dx * size, self.dy * size],
            scale: self.scale,
            ..super::Piece::REST
        }
    }

    pub const REST: ElementState = ElementState {
        alpha: 1.0,
        dx: 0.0,
        dy: 0.0,
        scale: 1.0,
    };
}

pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_out_back(t: f32) -> f32 {
    const C1: f32 = 1.701_58;
    const C3: f32 = C1 + 1.0;
    1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
}

pub fn ease_out_bounce(t: f32) -> f32 {
    const N: f32 = 7.5625;
    const D: f32 = 2.75;
    if t >= 1.0 {
        1.0
    } else if t < 1.0 / D {
        N * t * t
    } else if t < 2.0 / D {
        let t = t - 1.5 / D;
        N * t * t + 0.75
    } else if t < 2.5 / D {
        let t = t - 2.25 / D;
        N * t * t + 0.9375
    } else {
        let t = t - 2.625 / D;
        N * t * t + 0.984_375
    }
}

/// State of element `index` of `count` at overall `progress`. Out-of-range progress is clamped
/// to `0..=1` and NaN counts as 0; an `index` at or beyond `count` is treated as the last one.
pub fn element_state(
    anim: &TextAnimation,
    index: usize,
    count: usize,
    progress: f32,
) -> ElementState {
    let p = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let count = count.max(1);
    let index = index.min(count - 1);
    let stagger = if anim.stagger.is_finite() {
        anim.stagger.clamp(0.0, MAX_STAGGER)
    } else {
        0.0
    };
    let start = if count > 1 {
        stagger * index as f32 / (count - 1) as f32
    } else {
        0.0
    };
    let t = ((p - start) / (1.0 - stagger)).clamp(0.0, 1.0);
    match anim.effect {
        Effect::Typewriter => {
            let shown = p * count as f32 >= (index + 1) as f32 - 1.0e-4;
            ElementState {
                alpha: if shown { 1.0 } else { 0.0 },
                ..ElementState::REST
            }
        }
        Effect::Fade => ElementState {
            alpha: t,
            ..ElementState::REST
        },
        Effect::Bounce => ElementState {
            alpha: (t * 4.0).min(1.0),
            dy: -(1.0 - ease_out_bounce(t)),
            ..ElementState::REST
        },
        Effect::Slide => {
            let e = ease_out_cubic(t);
            ElementState {
                alpha: e,
                dx: -(1.0 - e),
                ..ElementState::REST
            }
        }
        Effect::Pop => ElementState {
            alpha: (t * 5.0).min(1.0),
            scale: ease_out_back(t).max(0.0),
            ..ElementState::REST
        },
        Effect::Wave => {
            if p == 0.0 || p == 1.0 {
                return ElementState::REST;
            }
            let phase = TAU * (2.0 * p - index as f32 / count as f32);
            ElementState {
                dy: -0.25 * phase.sin() * (PI * p).sin(),
                ..ElementState::REST
            }
        }
        Effect::Glitch => {
            let amount = 1.0 - t;
            let bucket = (p * 24.0).floor() as u32;
            let jitter = |axis: u32| (hash01(anim.seed, index as u32, bucket, axis) - 0.5) * 2.0;
            let flicker = hash01(anim.seed, index as u32, bucket, 2) > 0.5;
            ElementState {
                alpha: if flicker { 1.0 - 0.7 * amount } else { 1.0 },
                dx: jitter(0) * 0.3 * amount,
                dy: jitter(1) * 0.1 * amount,
                scale: 1.0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anim(effect: Effect) -> TextAnimation {
        TextAnimation {
            unit: Unit::Character,
            effect,
            stagger: 0.5,
            seed: 9,
        }
    }

    #[test]
    fn every_effect_is_neutral_when_finished() {
        for e in Effect::ALL {
            for i in 0..5 {
                assert_eq!(
                    element_state(&anim(e), i, 5, 1.0),
                    ElementState::REST,
                    "{e:?} {i}"
                );
            }
        }
    }

    #[test]
    fn entrance_effects_start_hidden_or_displaced() {
        for e in [Effect::Typewriter, Effect::Fade, Effect::Slide, Effect::Pop] {
            for i in 0..4 {
                assert_eq!(element_state(&anim(e), i, 4, 0.0).alpha, 0.0, "{e:?}");
            }
        }
        assert_eq!(element_state(&anim(Effect::Pop), 0, 4, 0.0).scale, 0.0);
        assert_eq!(element_state(&anim(Effect::Bounce), 0, 4, 0.0).dy, -1.0);
        assert_eq!(element_state(&anim(Effect::Slide), 0, 4, 0.0).dx, -1.0);
        assert_eq!(
            element_state(&anim(Effect::Wave), 2, 4, 0.0),
            ElementState::REST
        );
        let g = element_state(&anim(Effect::Glitch), 1, 4, 0.0);
        assert!(g.dx.abs() <= 0.3 && g.dy.abs() <= 0.1);
    }

    #[test]
    fn typewriter_reveals_one_element_at_a_time() {
        let a = anim(Effect::Typewriter);
        let visible = |p: f32| {
            (0..4)
                .filter(|&i| element_state(&a, i, 4, p).alpha > 0.0)
                .count()
        };
        assert_eq!(visible(0.0), 0);
        assert_eq!(visible(0.24), 0);
        assert_eq!(visible(0.25), 1);
        assert_eq!(visible(0.6), 2);
        assert_eq!(visible(0.99), 3);
        assert_eq!(visible(1.0), 4);
        let shown: Vec<bool> = (0..4)
            .map(|i| element_state(&a, i, 4, 0.6).alpha > 0.0)
            .collect();
        assert_eq!(shown, [true, true, false, false], "left to right");
    }

    #[test]
    fn stagger_delays_later_elements() {
        let a = anim(Effect::Fade);
        let first = element_state(&a, 0, 5, 0.3).alpha;
        let last = element_state(&a, 4, 5, 0.3).alpha;
        assert!(first > last, "{first} {last}");
        assert_eq!(element_state(&a, 4, 5, 0.5).alpha, 0.0);
        let flat = TextAnimation { stagger: 0.0, ..a };
        assert_eq!(
            element_state(&flat, 0, 5, 0.3),
            element_state(&flat, 4, 5, 0.3)
        );
    }

    #[test]
    fn alpha_is_monotone_for_fade_slide_and_pop() {
        for e in [Effect::Fade, Effect::Slide, Effect::Pop] {
            let mut last = -1.0;
            for step in 0..=100 {
                let a = element_state(&anim(e), 1, 3, step as f32 / 100.0).alpha;
                assert!(a >= last - 1e-6, "{e:?} at {step}");
                last = a;
            }
        }
    }

    #[test]
    fn pop_overshoots_then_settles() {
        let a = TextAnimation {
            stagger: 0.0,
            ..anim(Effect::Pop)
        };
        let peak = (0..=100)
            .map(|s| element_state(&a, 0, 1, s as f32 / 100.0).scale)
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.05 && peak < 1.3, "{peak}");
    }

    #[test]
    fn bounce_rests_with_a_rebound() {
        let a = TextAnimation {
            stagger: 0.0,
            ..anim(Effect::Bounce)
        };
        let dys: Vec<f32> = (0..=100)
            .map(|s| element_state(&a, 0, 1, s as f32 / 100.0).dy)
            .collect();
        assert!(dys.iter().all(|&d| (-1.0..=0.0).contains(&d)));
        assert!(
            dys.windows(2).any(|w| w[1] < w[0]),
            "rises again after first impact"
        );
    }

    #[test]
    fn wave_moves_the_middle_and_neighbours_differ() {
        let a = anim(Effect::Wave);
        let mid: Vec<_> = (0..6).map(|i| element_state(&a, i, 6, 0.3).dy).collect();
        assert!(mid.iter().any(|d| d.abs() > 0.01));
        assert_ne!(mid[0], mid[1]);
        assert!(mid.iter().all(|d| d.abs() <= 0.25));
        assert_eq!(element_state(&a, 0, 6, 0.3).alpha, 1.0);
    }

    #[test]
    fn glitch_is_seeded_and_decays() {
        let a = anim(Effect::Glitch);
        assert_eq!(element_state(&a, 2, 5, 0.2), element_state(&a, 2, 5, 0.2));
        let b = TextAnimation { seed: 10, ..a };
        let differs = (0..5).any(|i| element_state(&a, i, 5, 0.2) != element_state(&b, i, 5, 0.2));
        assert!(differs);
        let early = (0..5)
            .map(|i| element_state(&a, i, 5, 0.1).dx.abs())
            .sum::<f32>();
        let late = (0..5)
            .map(|i| element_state(&a, i, 5, 0.95).dx.abs())
            .sum::<f32>();
        assert!(late < early + 1e-6 || late < 0.2);
    }

    #[test]
    fn hostile_inputs_never_panic_and_stay_bounded() {
        for e in Effect::ALL {
            let a = TextAnimation {
                unit: Unit::Word,
                effect: e,
                stagger: f32::NAN,
                seed: u64::MAX,
            };
            for p in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -3.0, 9.0, 0.5] {
                for (i, n) in [(0, 0), (7, 3), (usize::MAX, usize::MAX), (0, 1)] {
                    let s = element_state(&a, i, n, p);
                    assert!(
                        s.alpha.is_finite() && (0.0..=1.0).contains(&s.alpha),
                        "{e:?} {s:?}"
                    );
                    assert!(
                        s.dx.is_finite()
                            && s.dy.is_finite()
                            && s.scale.is_finite()
                            && s.scale >= 0.0
                    );
                }
            }
            let huge = TextAnimation { stagger: 50.0, ..a };
            assert!(element_state(&huge, 3, 4, 0.5).alpha.is_finite());
        }
    }

    #[test]
    fn validation_and_labels() {
        assert!(
            TextAnimation::new(Unit::Line, Effect::Fade)
                .validate()
                .is_ok()
        );
        for bad in [-0.1, 0.96, f32::NAN, f32::INFINITY] {
            assert!(
                TextAnimation {
                    stagger: bad,
                    ..anim(Effect::Fade)
                }
                .validate()
                .is_err()
            );
        }
        assert!(Effect::ALL.iter().all(|e| !e.label().is_empty()));
    }

    #[test]
    fn easings_hit_their_endpoints() {
        for f in [ease_out_cubic, ease_out_back, ease_out_bounce] {
            assert!(f(0.0).abs() < 1e-5);
            assert!((f(1.0) - 1.0).abs() < 1e-5);
        }
    }
}
