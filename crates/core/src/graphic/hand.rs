//! What makes a graphic look drawn by hand, and weather made of many small things. All of it is data
//! with a seed: the same picture comes out every time, for any moment on its own.

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::project::Id;
use crate::time::Ticks;
use crate::visual::{FieldResult, check, in_range, is_default, is_one, one};

pub const MAX_ROUGH: f64 = 4.0;
/// Of one node. More of them look like fog and cost as much as they are.
pub const MAX_PARTICLES: u16 = 1_000;
pub const MAX_COLORS: usize = 8;
/// In units of the graphic for each second.
pub const MAX_SCROLL: f64 = 10_000.0;

/// Draws a node as if by hand. Shapes get lines that stray, letters and pictures a shaky edge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Hand {
    #[serde(default, skip_serializing_if = "is_default")]
    pub tool: Tool,
    /// How far lines stray; 1 is the usual amount.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub rough: f64,
    /// How the fill is put on.
    #[serde(default, skip_serializing_if = "is_default")]
    pub shading: Shading,
    /// Another number gives another drawing of the same thing.
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
    /// Draws it anew after this time, so that the lines tremble. 0: it stands still.
    #[serde(default, skip_serializing_if = "is_default")]
    pub boil: Ticks,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// Two quick lines that do not quite meet.
    #[default]
    Pen,
    /// One broad line that lets a little through.
    Marker,
    /// Two thin lines with grain.
    Pencil,
    /// One dry line that breaks up.
    Chalk,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Shading {
    #[default]
    Solid,
    /// Lines side by side.
    Hachure,
    /// The same twice, across each other.
    Cross,
    /// One line back and forth.
    Scribble,
}

/// A mark somebody makes on a page. It goes where the marked node goes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// The node beside it that is marked.
    pub on: Id,
    pub shape: MarkShape,
    /// The first and the last word of a text, counted from 0. Absent: all of the node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<[u16; 2]>,
    /// Between the mark and what it marks.
    #[serde(default, skip_serializing_if = "is_default")]
    pub gap: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MarkShape {
    Underline,
    Circle,
    Box,
    CrossOut,
    /// As broad as the text is high. Put it below the text.
    Highlight,
    /// Points at it from the lower left.
    Arrow,
}

impl Mark {
    pub(super) fn validate(&self) -> FieldResult {
        let ordered = self.words.is_none_or(|[first, last]| first <= last);
        check(ordered, "mark.words")?;
        check(in_range(self.gap, -1_000.0, 1_000.0), "mark.gap")
    }
}

impl Hand {
    pub(super) fn validate(&self) -> FieldResult {
        check(in_range(self.rough, 0.0, MAX_ROUGH), "hand.rough")?;
        check(self.boil >= Ticks::ZERO, "hand.boil")
    }

    /// Which of its drawings shows at a time after the start of the clip.
    pub fn drawing(&self, time: Ticks) -> u64 {
        /// They come round again.
        const DRAWINGS: i64 = 5;
        match self.boil.0 {
            0 => 0,
            boil => (time.0.max(0) / boil % DRAWINGS) as u64,
        }
    }
}

/// Many small things that fall, rise or float in the box of the node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Particles {
    pub look: Weather,
    pub count: u16,
    /// 1 is the usual speed.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f64,
    /// 1 is the usual size.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub size: f64,
    /// How far they are carried to the right on their way, in widths of the box.
    #[serde(default, skip_serializing_if = "is_default")]
    pub wind: f64,
    /// Without any: what suits the look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Rgba>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    Snow,
    Rain,
    Dust,
    Confetti,
    Sparks,
    Bubbles,
}

/// One of them at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grain {
    pub center: [f64; 2],
    pub radius: f64,
    /// Clockwise degrees.
    pub turn: f64,
    /// How much of its width is seen, for what turns over.
    pub flat: f64,
    pub alpha: f64,
    pub color: Rgba,
}

/// How a kind of weather moves and looks.
struct Climate {
    /// Seconds from one side of the box to the other. Negative: upwards.
    crossing: f64,
    /// Smallest and largest radius, in parts of the shorter side.
    radius: [f64; 2],
    /// How far it swings, in parts of the shorter side, and how often on its way.
    sway: [f64; 2],
    turns: f64,
    alpha: [f64; 2],
    /// Gone at the end of its way instead of outside of the box.
    fades: bool,
}

impl Weather {
    fn climate(self) -> Climate {
        let calm = Climate {
            crossing: 8.0,
            radius: [0.003, 0.009],
            sway: [0.03, 2.0],
            turns: 0.0,
            alpha: [0.6, 1.0],
            fades: false,
        };
        match self {
            Weather::Snow => calm,
            Weather::Rain => Climate {
                crossing: 0.7,
                radius: [0.012, 0.025],
                sway: [0.0, 0.0],
                alpha: [0.25, 0.6],
                ..calm
            },
            Weather::Dust => Climate {
                crossing: -30.0,
                radius: [0.001, 0.004],
                sway: [0.08, 1.5],
                alpha: [0.2, 0.7],
                ..calm
            },
            Weather::Confetti => Climate {
                crossing: 4.0,
                radius: [0.008, 0.015],
                sway: [0.04, 3.0],
                turns: 4.0,
                alpha: [1.0, 1.0],
                ..calm
            },
            Weather::Sparks => Climate {
                crossing: -1.6,
                radius: [0.003, 0.008],
                sway: [0.05, 2.0],
                alpha: [0.8, 1.0],
                fades: true,
                ..calm
            },
            Weather::Bubbles => Climate {
                crossing: -7.0,
                radius: [0.006, 0.025],
                sway: [0.02, 3.0],
                alpha: [0.5, 0.9],
                ..calm
            },
        }
    }

    fn colors(self) -> &'static [Rgba] {
        const WHITE: &[Rgba] = &[Rgba::WHITE];
        const WATER: &[Rgba] = &[Rgba::new(190, 210, 235, 255)];
        const LIGHT: &[Rgba] = &[Rgba::new(255, 240, 214, 255)];
        const PARTY: &[Rgba] = &[
            Rgba::new(255, 92, 92, 255),
            Rgba::new(255, 201, 71, 255),
            Rgba::new(74, 201, 140, 255),
            Rgba::new(77, 141, 255, 255),
            Rgba::new(196, 110, 245, 255),
        ];
        const FIRE: &[Rgba] = &[
            Rgba::new(255, 190, 90, 255),
            Rgba::new(255, 130, 50, 255),
            Rgba::new(255, 235, 180, 255),
        ];
        match self {
            Weather::Snow | Weather::Bubbles => WHITE,
            Weather::Rain => WATER,
            Weather::Dust => LIGHT,
            Weather::Confetti => PARTY,
            Weather::Sparks => FIRE,
        }
    }
}

/// A number from 0 to 1 that belongs to these three.
fn chance(seed: u32, which: u64, what: u64) -> f64 {
    let salt = (u64::from(seed) << 40) ^ (which << 8) ^ what;
    crate::motion::hash(salt) as f64 / u64::MAX as f64
}

impl Particles {
    pub(super) fn validate(&self) -> FieldResult {
        check((1..=MAX_PARTICLES).contains(&self.count), "particles.count")?;
        check(in_range(self.speed, 0.0, 20.0), "particles.speed")?;
        check(in_range(self.size, 0.05, 20.0), "particles.size")?;
        check(in_range(self.wind, -5.0, 5.0), "particles.wind")?;
        check(self.colors.len() <= MAX_COLORS, "particles.colors")
    }

    /// Where all of them are, in a box of this size. Worked out from the time alone, so any frame
    /// can be drawn without those before it.
    pub fn at(&self, [width, height]: [f64; 2], time: Ticks) -> Vec<Grain> {
        let climate = self.look.climate();
        let side = width.min(height);
        let colors = match self.colors.as_slice() {
            [] => self.look.colors(),
            own => own,
        };
        let seconds = time.as_secs_f64();
        let grains = (0..u64::from(self.count)).filter_map(|n| {
            let luck = |what: u64| chance(self.seed, n, what);
            let between = |[low, high]: [f64; 2], what| low + (high - low) * luck(what);
            let radius = between(climate.radius, 1) * side * self.size;
            // Small things are far away, and slower.
            let near = 0.6 + 0.8 * luck(1);
            let way = luck(2) + seconds / climate.crossing.abs() * near * self.speed;
            let (lap, part) = (way.floor(), way.fract());
            // Each time it comes back it is somewhere else.
            let place = chance(self.seed, n, 100 + lap as u64);
            let along = if climate.crossing < 0.0 {
                1.0 - part
            } else {
                part
            };
            let y = along * (height + 2.0 * radius) - radius;
            let swing = (part * climate.sway[1] + luck(3)) * std::f64::consts::TAU;
            let x = place * width + swing.sin() * climate.sway[0] * side + self.wind * part * width;
            let room = width + 2.0 * radius;
            let x = (x + radius).rem_euclid(room) - radius;
            let spin = if luck(4) < 0.5 { -1.0 } else { 1.0 };
            let mut alpha = between(climate.alpha, 5);
            if climate.fades {
                alpha *= (1.0 - part) * (part * 10.0).min(1.0);
            }
            let color = *colors.get((luck(6) * colors.len() as f64) as usize)?;
            Some(Grain {
                center: [x, y],
                radius,
                turn: (luck(7) + spin * climate.turns * part) * 360.0,
                flat: match climate.turns > 0.0 {
                    true => (swing * 1.7).cos().abs().max(0.15),
                    false => 1.0,
                },
                alpha,
                color,
            })
        });
        grains.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::TICKS_PER_SECOND;

    fn at(seconds: f64) -> Ticks {
        Ticks((seconds * TICKS_PER_SECOND as f64) as i64)
    }

    fn some(look: Weather) -> Particles {
        Particles {
            look,
            count: 200,
            speed: 1.0,
            size: 1.0,
            wind: 0.3,
            colors: Vec::new(),
            seed: 7,
        }
    }

    #[test]
    fn particles_fill_their_box_at_every_moment_and_move_without_jumps() {
        let size = [1920.0, 1080.0];
        for look in [
            Weather::Snow,
            Weather::Rain,
            Weather::Dust,
            Weather::Confetti,
            Weather::Sparks,
            Weather::Bubbles,
        ] {
            let weather = some(look);
            // Also after an hour, and without anything before it.
            for seconds in [0.0, 3.0, 3_600.0] {
                let now = weather.at(size, at(seconds));
                assert_eq!(now.len(), 200);
                assert_eq!(now, weather.at(size, at(seconds)));
                let within = |g: &&Grain| {
                    let r = g.radius + 1e-6;
                    (-r..=size[0] + r).contains(&g.center[0])
                        && (-r..=size[1] + r).contains(&g.center[1])
                };
                assert_eq!(now.iter().filter(within).count(), 200, "{look:?}");
                let left = now.iter().filter(|g| g.center[0] < size[0] / 2.0).count();
                assert!((60..140).contains(&left), "{look:?}: {left} on the left");
                let next = weather.at(size, at(seconds + 1.0 / 60.0));
                let far = now.iter().zip(&next).filter(|(a, b)| {
                    let step = [0, 1].map(|i| (a.center[i] - b.center[i]).abs());
                    // Whoever leaves the box comes back on the other side.
                    let leaves = |i: usize| {
                        let edge = |g: &Grain| g.center[i].min(size[i] - g.center[i]);
                        edge(a) < 60.0 || edge(b) < 60.0
                    };
                    (step[0] > 60.0 && !leaves(0) && !leaves(1)) || (step[1] > 60.0 && !leaves(1))
                });
                assert_eq!(far.count(), 0, "{look:?} jumps at {seconds}");
            }
        }
    }

    #[test]
    fn a_drawing_stands_still_or_comes_round_again() {
        let still = Hand::default();
        assert_eq!((still.drawing(at(0.0)), still.drawing(at(9.0))), (0, 0));
        let boils = Hand {
            boil: at(0.1),
            ..still
        };
        let drawings: Vec<u64> = (0..6)
            .map(|n| boils.drawing(at(n as f64 * 0.1 + 0.05)))
            .collect();
        assert_eq!(drawings, [0, 1, 2, 3, 4, 0]);
    }

    #[test]
    fn what_is_out_of_range_is_refused() {
        let good = some(Weather::Snow);
        assert_eq!(good.validate(), Ok(()));
        let wrong = [
            Particles {
                count: 0,
                ..good.clone()
            },
            Particles {
                count: 1_001,
                ..good.clone()
            },
            Particles {
                speed: f64::NAN,
                ..good.clone()
            },
            Particles {
                size: 0.0,
                ..good.clone()
            },
            Particles {
                colors: vec![Rgba::WHITE; 9],
                ..good
            },
        ];
        assert!(wrong.iter().all(|p| p.validate().is_err()));
        assert!(
            Hand {
                rough: 5.0,
                ..Hand::default()
            }
            .validate()
            .is_err()
        );
    }
}
