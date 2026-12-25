//! What the presets do.

use std::f64::consts::{PI, TAU};

use super::{Animation, AnimationSlot, Morph, Motion, Pieces, Side, Wipe, hash};
use crate::graphic::path::Path;
use crate::graphic::trace;

impl Pieces<'_> {
    /// `u` runs from 0, at rest, to 1, away; it may pass both.
    pub(super) fn away(&self, u: f64, begun: bool) -> Motion {
        let a = self.animation;
        let s = a.strength;
        let n = Motion {
            opacity: (1.0 - u).clamp(0.0, 1.0),
            ..Motion::REST
        };
        let shift = |x: f64, y: f64| Motion {
            shift: [x * u * s, y * u * s],
            ..n
        };
        let wipe = |from| Motion {
            wipe: Some(Wipe {
                from,
                shown: (1.0 - u).clamp(0.0, 1.0),
            }),
            ..Motion::REST
        };
        match a.preset.as_str() {
            "fade" => n,
            "slide_left" => shift(-0.5, 0.0),
            "slide_right" => shift(0.5, 0.0),
            "slide_up" => shift(0.0, -0.5),
            "slide_down" => shift(0.0, 0.5),
            "rise" => shift(0.0, 0.06),
            "fall" => shift(0.0, -0.06),
            "zoom" => Motion {
                scale: (1.0 - 0.99 * u * s).max(0.0),
                ..n
            },
            "grow" => Motion {
                scale: (1.0 + 0.5 * u * s).max(0.0),
                ..n
            },
            "spin" => Motion {
                rotation: -180.0 * u * s,
                scale: (1.0 - 0.5 * u).max(0.0),
                ..n
            },
            "pop" => Motion {
                scale: (1.0 - u * s).max(0.0),
                opacity: ((1.0 - u) * 5.0).clamp(0.0, 1.0),
                ..n
            },
            "blur" => Motion {
                blur: (0.03 * u * s).max(0.0),
                ..n
            },
            "wipe_left" => wipe(Side::Left),
            "wipe_right" => wipe(Side::Right),
            "wipe_up" => wipe(Side::Top),
            "wipe_down" => wipe(Side::Bottom),
            "type" => Motion {
                opacity: if begun { 1.0 } else { 0.0 },
                ..Motion::REST
            },
            "draw" => Motion {
                drawn: (1.0 - u).clamp(0.0, 1.0),
                ..Motion::REST
            },
            "count" => Motion {
                count: (1.0 - u).max(0.0),
                ..Motion::REST
            },
            "reveal" => Motion {
                turn: [-65.0 * u * s, 14.0 * u * s],
                scale: (1.0 - 0.2 * u * s).max(0.0),
                opacity: ((1.0 - u) * 3.0).clamp(0.0, 1.0),
                ..n
            },
            "dive" => Motion {
                dive: u.clamp(0.0, 1.0),
                ..Motion::REST
            },
            "path" => match a.slot {
                AnimationSlot::In => self.follow(1.0 - u, 1.0),
                _ => self.follow(u, 0.0),
            },
            "morph" => self.shape(u),
            _ => Motion::REST,
        }
    }

    /// `p` runs from 0 to 1, `eased` as well.
    pub(super) fn once(&self, p: f64, eased: f64) -> Motion {
        let a = self.animation;
        let s = a.strength;
        let swell = (PI * p).sin();
        match a.preset.as_str() {
            "pulse" => Motion {
                scale: (1.0 + 0.12 * swell * s).max(0.0),
                ..Motion::REST
            },
            "shake" => Motion {
                shift: [0.015 * (4.0 * TAU * p).sin() * (1.0 - p) * s, 0.0],
                ..Motion::REST
            },
            "highlight" => Motion {
                scale: (1.0 + 0.04 * swell * s).max(0.0),
                glow: (swell * s).clamp(0.0, 1.0),
                ..Motion::REST
            },
            "spin" => Motion {
                rotation: 360.0 * eased * s,
                ..Motion::REST
            },
            "path" => self.follow(eased, 0.0),
            "morph" => self.shape(swell),
            _ => Motion::REST,
        }
    }

    /// `phase` runs from 0 to 1 in every round, `rounds` goes on.
    pub(super) fn round(&self, phase: f64, rounds: f64, part: usize) -> Motion {
        let a = self.animation;
        let s = a.strength;
        let wave = (TAU * phase).sin();
        let noise = |axis: u64| {
            let salt = (u64::from(a.seed) << 32) ^ ((part as u64) << 8) ^ axis;
            // Starts at rest and is wide awake after one round.
            smooth_noise(salt, rounds) * rounds.min(1.0)
        };
        match a.preset.as_str() {
            "pulse" => Motion {
                scale: (1.0 + 0.05 * wave * s).max(0.0),
                ..Motion::REST
            },
            "sway" => Motion {
                rotation: 5.0 * wave * s,
                ..Motion::REST
            },
            "float" => Motion {
                shift: [0.0, 0.02 * wave * s],
                ..Motion::REST
            },
            "spin" => Motion {
                rotation: 360.0 * phase * s,
                ..Motion::REST
            },
            "shake" => Motion {
                shift: [0.01 * (4.0 * TAU * phase).sin() * s, 0.0],
                ..Motion::REST
            },
            "blink" => Motion {
                opacity: 0.5 + 0.5 * (TAU * phase).cos(),
                ..Motion::REST
            },
            "turntable" => Motion {
                turn: [360.0 * phase * s, 0.0],
                ..Motion::REST
            },
            "hover" => Motion {
                shift: [0.0, 0.012 * wave * s],
                turn: [7.0 * wave * s, 3.0 * (2.0 * TAU * phase).sin() * s],
                ..Motion::REST
            },
            // A lying eight.
            "drift" => Motion {
                shift: [0.02 * wave * s, 0.01 * (2.0 * TAU * phase).sin() * s],
                ..Motion::REST
            },
            "wiggle" => Motion {
                shift: [0.01 * noise(0) * s, 0.01 * noise(1) * s],
                rotation: 2.0 * noise(2) * s,
                ..Motion::REST
            },
            "path" => {
                let there = self.animation.ease().progress(phase);
                self.follow(there, 0.0)
            }
            "morph" => self.shape((1.0 - (TAU * phase).cos()) / 2.0),
            _ => Motion::REST,
        }
    }

    /// How far a point on the path is from where the thing rests, which is at `rest`.
    fn follow(&self, fraction: f64, rest: f64) -> Motion {
        let path = self.animation.path.as_deref();
        let Some(path) = path.and_then(|data| Path::parse(data).ok()) else {
            return Motion::REST;
        };
        let lines = trace::flatten(path.segments().iter().copied());
        let ends = trace::along(&lines, fraction).zip(trace::along(&lines, rest));
        let Some(((point, direction), (home, _))) = ends else {
            return Motion::REST;
        };
        Motion {
            along: [0, 1].map(|i| (point[i] - home[i]) * self.animation.strength),
            rotation: if self.animation.turn { direction } else { 0.0 },
            ..Motion::REST
        }
    }

    fn shape(&self, amount: f64) -> Motion {
        let amount = (amount * self.animation.strength).clamp(0.0, 1.0);
        Motion {
            morph: (amount > 0.0).then_some(Morph {
                animation: self.index,
                amount,
            }),
            ..Motion::REST
        }
    }
}

pub(super) fn heard(animation: &Animation, level: f64) -> Motion {
    let level = level.clamp(0.0, 1.0);
    let s = animation.strength;
    match animation.preset.as_str() {
        "sound_size" => Motion {
            scale: (1.0 + 0.25 * level * s).max(0.0),
            ..Motion::REST
        },
        "sound_glow" => Motion {
            glow: (level * s).clamp(0.0, 1.0),
            ..Motion::REST
        },
        "sound_move" => Motion {
            shift: [0.0, -0.05 * level * s],
            ..Motion::REST
        },
        "sound_opacity" => Motion {
            opacity: (1.0 - (1.0 - level) * s).clamp(0.0, 1.0),
            ..Motion::REST
        },
        _ => Motion::REST,
    }
}

/// Random values from -1 to 1 at whole numbers, joined smoothly.
pub(crate) fn smooth_noise(salt: u64, at: f64) -> f64 {
    let whole = at.floor();
    let value = |i: f64| hash(salt ^ hash(i as i64 as u64)) as f64 / u64::MAX as f64 * 2.0 - 1.0;
    let t = at - whole;
    let (a, b) = (value(whole), value(whole + 1.0));
    a + (b - a) * t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}
