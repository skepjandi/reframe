//! Clip animation presets (in, out and loop) as pure functions of progress.
//!
//! A preset is a small displacement of the clip's resolved transform and opacity, applied after
//! keyframes: `position += (dx * canvas_width, dy * canvas_height)`, `scale *= scale`,
//! `rotation += rotation`, `opacity *= opacity`. The catalogs below are the complete set of ids
//! the renderer accepts; an unknown id is a typed error, never a silent no-op.

use reframe_core::time::Ticks;
use reframe_core::visual::Animation;

use crate::error::{RenderError, Result};

/// What an animation does to the clip at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delta {
    /// Horizontal offset as a fraction of the canvas width.
    pub dx: f64,
    /// Vertical offset as a fraction of the canvas height.
    pub dy: f64,
    pub scale: f64,
    /// Degrees, clockwise.
    pub rotation: f64,
    pub opacity: f64,
}

impl Delta {
    pub const NEUTRAL: Delta = Delta {
        dx: 0.0,
        dy: 0.0,
        scale: 1.0,
        rotation: 0.0,
        opacity: 1.0,
    };

    /// Combines two deltas: offsets and rotations add, scales and opacities multiply.
    pub fn then(self, other: Delta) -> Delta {
        Delta {
            dx: self.dx + other.dx,
            dy: self.dy + other.dy,
            scale: self.scale * other.scale,
            rotation: self.rotation + other.rotation,
            opacity: self.opacity * other.opacity,
        }
    }
}

/// Ids of the in and out animations. `u` runs from 0 (the clip at rest) to 1 (fully away).
pub const IN_OUT: [&str; 8] = [
    "fade",
    "slide_left",
    "slide_right",
    "slide_up",
    "slide_down",
    "zoom",
    "grow",
    "spin",
];

/// Ids of the loop animations: periodic with the animation's duration as the period.
pub const LOOPS: [&str; 6] = ["pulse", "sway", "float", "spin", "shake", "blink"];

/// Which of the three slots an animation sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    In,
    Out,
    Loop,
}

/// Distance the slide presets travel, as a fraction of the canvas side.
const SLIDE: f64 = 0.5;

fn away(id: &str, u: f64) -> Option<Delta> {
    let n = Delta::NEUTRAL;
    Some(match id {
        "fade" => Delta {
            opacity: 1.0 - u,
            ..n
        },
        "slide_left" => Delta {
            dx: -SLIDE * u,
            opacity: 1.0 - u,
            ..n
        },
        "slide_right" => Delta {
            dx: SLIDE * u,
            opacity: 1.0 - u,
            ..n
        },
        "slide_up" => Delta {
            dy: -SLIDE * u,
            opacity: 1.0 - u,
            ..n
        },
        "slide_down" => Delta {
            dy: SLIDE * u,
            opacity: 1.0 - u,
            ..n
        },
        "zoom" => Delta {
            scale: 1.0 - 0.99 * u,
            opacity: 1.0 - u,
            ..n
        },
        "grow" => Delta {
            scale: 1.0 + 0.5 * u,
            opacity: 1.0 - u,
            ..n
        },
        "spin" => Delta {
            rotation: -180.0 * u,
            scale: 1.0 - 0.5 * u,
            opacity: 1.0 - u,
            ..n
        },
        _ => return None,
    })
}

fn periodic(id: &str, phase: f64) -> Option<Delta> {
    let n = Delta::NEUTRAL;
    let s = (std::f64::consts::TAU * phase).sin();
    Some(match id {
        "pulse" => Delta {
            scale: 1.0 + 0.05 * s,
            ..n
        },
        "sway" => Delta {
            rotation: 5.0 * s,
            ..n
        },
        "float" => Delta { dy: 0.02 * s, ..n },
        "spin" => Delta {
            rotation: 360.0 * phase,
            ..n
        },
        "shake" => Delta {
            dx: 0.01 * (4.0 * std::f64::consts::TAU * phase).sin(),
            ..n
        },
        "blink" => Delta {
            opacity: 0.5 + 0.5 * (std::f64::consts::TAU * phase).cos(),
            ..n
        },
        _ => return None,
    })
}

fn ease_out_cubic(p: f64) -> f64 {
    1.0 - (1.0 - p).powi(3)
}

fn ease_in_cubic(p: f64) -> f64 {
    p.powi(3)
}

/// The id is known for the slot.
pub fn is_known(slot: Slot, id: &str) -> bool {
    match slot {
        Slot::In | Slot::Out => IN_OUT.contains(&id),
        Slot::Loop => LOOPS.contains(&id),
    }
}

/// The animation's effect at clip-relative time `rel` of a clip lasting `clip_duration`.
/// In-animations are exactly neutral from `duration` on, out-animations before
/// `clip_duration - duration`.
pub fn delta(
    animation: &Animation,
    slot: Slot,
    clip: u64,
    rel: Ticks,
    clip_duration: Ticks,
) -> Result<Delta> {
    let unknown = || RenderError::UnknownAnimation {
        clip,
        id: animation.id.clone(),
    };
    let d = animation.duration.0;
    if d <= 0 {
        return Err(RenderError::bad_clip(
            clip,
            "animation duration must be positive",
        ));
    }
    match slot {
        Slot::In => {
            if rel.0 >= d {
                return away(&animation.id, 0.0).ok_or_else(unknown);
            }
            let p = rel.0.max(0) as f64 / d as f64;
            away(&animation.id, 1.0 - ease_out_cubic(p)).ok_or_else(unknown)
        }
        Slot::Out => {
            let start = clip_duration.0.saturating_sub(d);
            if rel.0 <= start {
                return away(&animation.id, 0.0).ok_or_else(unknown);
            }
            let p = ((rel.0 - start) as f64 / d as f64).min(1.0);
            away(&animation.id, ease_in_cubic(p)).ok_or_else(unknown)
        }
        Slot::Loop => {
            let phase = rel.0.max(0).rem_euclid(d) as f64 / d as f64;
            periodic(&animation.id, phase).ok_or_else(unknown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anim(id: &str, ticks: i64) -> Animation {
        Animation {
            id: id.to_owned(),
            duration: Ticks(ticks),
        }
    }

    #[test]
    fn every_catalog_id_is_known_and_others_are_not() {
        for id in IN_OUT {
            assert!(is_known(Slot::In, id) && is_known(Slot::Out, id));
        }
        for id in LOOPS {
            assert!(is_known(Slot::Loop, id));
        }
        assert!(!is_known(Slot::In, "pulse"));
        assert!(!is_known(Slot::Loop, "fade"));
        assert!(!is_known(Slot::Out, ""));
    }

    #[test]
    fn in_animations_end_neutral_and_start_away() {
        for id in IN_OUT {
            let a = anim(id, 100);
            let end = delta(&a, Slot::In, 1, Ticks(100), Ticks(1000)).unwrap();
            assert_eq!(end, Delta::NEUTRAL, "{id} after");
            let near_end = delta(&a, Slot::In, 1, Ticks(99), Ticks(1000)).unwrap();
            assert!((near_end.opacity - 1.0).abs() < 1e-3, "{id}");
            let start = delta(&a, Slot::In, 1, Ticks(0), Ticks(1000)).unwrap();
            assert_ne!(start, Delta::NEUTRAL, "{id} starts displaced");
            let late = delta(&a, Slot::In, 1, Ticks(900), Ticks(1000)).unwrap();
            assert_eq!(late, Delta::NEUTRAL);
        }
    }

    #[test]
    fn out_animations_start_neutral_and_end_away() {
        for id in IN_OUT {
            let a = anim(id, 100);
            let before = delta(&a, Slot::Out, 1, Ticks(900), Ticks(1000)).unwrap();
            assert_eq!(before, Delta::NEUTRAL, "{id}");
            let last = delta(&a, Slot::Out, 1, Ticks(1000), Ticks(1000)).unwrap();
            assert_eq!(last, away(id, 1.0).unwrap(), "{id}");
            let mid = delta(&a, Slot::Out, 1, Ticks(950), Ticks(1000)).unwrap();
            assert_ne!(mid, Delta::NEUTRAL, "{id}");
        }
    }

    #[test]
    fn fade_in_is_monotonic_and_eased() {
        let a = anim("fade", 1000);
        let mut last = -1.0;
        for t in (0..=1000).step_by(50) {
            let o = delta(&a, Slot::In, 1, Ticks(t), Ticks(5000))
                .unwrap()
                .opacity;
            assert!(o >= last);
            last = o;
        }
        let half = delta(&a, Slot::In, 1, Ticks(500), Ticks(5000)).unwrap();
        assert!((half.opacity - ease_out_cubic(0.5)).abs() < 1e-12);
    }

    #[test]
    fn slides_move_in_their_named_direction() {
        let at = |id: &str| delta(&anim(id, 100), Slot::Out, 1, Ticks(1000), Ticks(1000)).unwrap();
        assert!(at("slide_left").dx < 0.0 && at("slide_right").dx > 0.0);
        assert!(at("slide_up").dy < 0.0 && at("slide_down").dy > 0.0);
        assert!(at("zoom").scale < 0.05 && at("grow").scale > 1.4);
        assert!(at("spin").rotation < 0.0);
    }

    #[test]
    fn loops_are_periodic_and_start_at_phase_zero() {
        for id in LOOPS {
            let a = anim(id, 400);
            let d0 = delta(&a, Slot::Loop, 1, Ticks(0), Ticks(5000)).unwrap();
            let d1 = delta(&a, Slot::Loop, 1, Ticks(400), Ticks(5000)).unwrap();
            let d2 = delta(&a, Slot::Loop, 1, Ticks(1200), Ticks(5000)).unwrap();
            assert_eq!(d0, d1, "{id}");
            assert_eq!(d0, d2, "{id}");
        }
        let pulse = anim("pulse", 400);
        let quarter = delta(&pulse, Slot::Loop, 1, Ticks(100), Ticks(5000)).unwrap();
        assert!((quarter.scale - 1.05).abs() < 1e-12);
        let blink = anim("blink", 400);
        let half = delta(&blink, Slot::Loop, 1, Ticks(200), Ticks(5000)).unwrap();
        assert!(half.opacity.abs() < 1e-12);
        let spin = anim("spin", 400);
        let half = delta(&spin, Slot::Loop, 1, Ticks(200), Ticks(5000)).unwrap();
        assert!((half.rotation - 180.0).abs() < 1e-9);
    }

    #[test]
    fn unknown_ids_and_bad_durations_are_errors() {
        for slot in [Slot::In, Slot::Out, Slot::Loop] {
            let e = delta(&anim("nope", 10), slot, 7, Ticks(5), Ticks(100)).unwrap_err();
            assert!(matches!(e, RenderError::UnknownAnimation { clip: 7, .. }));
        }
        let e = delta(&anim("fade", 0), Slot::In, 1, Ticks(0), Ticks(100)).unwrap_err();
        assert!(matches!(e, RenderError::BadClip { clip: 1, .. }));
        let e = delta(&anim("nope", 10), Slot::In, 7, Ticks(500), Ticks(1000)).unwrap_err();
        assert!(matches!(e, RenderError::UnknownAnimation { .. }));
        let e = delta(&anim("nope", 10), Slot::Out, 7, Ticks(0), Ticks(1000)).unwrap_err();
        assert!(matches!(e, RenderError::UnknownAnimation { .. }));
    }

    #[test]
    fn negative_and_out_of_range_times_are_safe() {
        let a = anim("fade", 100);
        let before = delta(&a, Slot::In, 1, Ticks(-50), Ticks(1000)).unwrap();
        assert_eq!(before.opacity, 0.0);
        let loopy = delta(&anim("pulse", 100), Slot::Loop, 1, Ticks(-5), Ticks(1000)).unwrap();
        assert_eq!(loopy, Delta::NEUTRAL);
        let out = delta(&a, Slot::Out, 1, Ticks(5000), Ticks(1000)).unwrap();
        assert_eq!(out.opacity, 0.0);
    }

    #[test]
    fn then_combines() {
        let a = Delta {
            dx: 0.1,
            scale: 2.0,
            opacity: 0.5,
            ..Delta::NEUTRAL
        };
        let b = Delta {
            dx: 0.2,
            scale: 3.0,
            rotation: 10.0,
            opacity: 0.5,
            ..Delta::NEUTRAL
        };
        let c = a.then(b);
        assert!((c.dx - 0.3).abs() < 1e-12);
        assert_eq!((c.scale, c.rotation, c.opacity), (6.0, 10.0, 0.25));
    }
}
