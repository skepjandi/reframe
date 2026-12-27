//! What can be done with pictures: the tasks, what goes along with the words, and the sizes that the
//! services take.

use std::fmt;

use ::base64::Engine as _;
use ::base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    #[default]
    New,
    /// One thing with nothing around it.
    Cutout,
    Change,
    /// Only a part of the picture is new.
    Fill,
    /// There is more at the edges.
    Extend,
    /// Into pictures that lie over each other.
    Split,
    Enlarge,
}

impl Task {
    pub const ALL: [Task; 7] = [
        Task::New,
        Task::Cutout,
        Task::Change,
        Task::Fill,
        Task::Extend,
        Task::Split,
        Task::Enlarge,
    ];

    /// The same as in JSON.
    pub fn id(self) -> &'static str {
        match self {
            Task::New => "new",
            Task::Cutout => "cutout",
            Task::Change => "change",
            Task::Fill => "fill",
            Task::Extend => "extend",
            Task::Split => "split",
            Task::Enlarge => "enlarge",
        }
    }

    /// Whether it needs a picture to begin with.
    pub fn has_picture(self) -> bool {
        !matches!(self, Task::New | Task::Cutout)
    }

    /// Whether it needs to be said where.
    pub fn has_mask(self) -> bool {
        matches!(self, Task::Fill | Task::Extend)
    }

    /// Whether it cannot be done without words.
    pub(super) fn needs_words(self) -> bool {
        matches!(self, Task::New | Task::Cutout | Task::Change)
    }
}

/// A PNG file.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub png: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({} bytes)", self.png.len())
    }
}

impl Picture {
    pub(super) fn base64(&self) -> String {
        STANDARD.encode(&self.png)
    }

    pub(super) fn address(&self) -> String {
        format!("data:image/png;base64,{}", self.base64())
    }
}

/// All pictures that leave with an order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pictures {
    pub base: Option<Picture>,
    /// As large as `base`, and black where it stays. Where something new comes it is white, or
    /// see-through for a model that wants [`Painting::open_mask`].
    pub mask: Option<Picture>,
    pub references: Vec<Picture>,
}

/// How a model takes and gives pictures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Painting {
    pub tasks: &'static [Task],
    /// How many can go along to show what something looks like.
    pub references: usize,
    /// Whether it can leave out what is around a thing.
    pub see_through: bool,
    pub open_mask: bool,
    pub(super) canvases: Canvases,
    /// For each picture that goes along, in dollars.
    pub(super) each: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Canvases {
    /// These shapes, in the sizes Google names.
    Google,
    /// Any size in steps, as OpenAI takes them.
    Steps,
}

/// The size a picture has on the way. What was asked for lies in the middle of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub(super) shape: &'static str,
    pub(super) tier: Tier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Tier {
    One,
    Two,
    Four,
    Eight,
}

impl Tier {
    pub fn id(self) -> &'static str {
        match self {
            Tier::One => "1K",
            Tier::Two => "2K",
            Tier::Four => "4K",
            Tier::Eight => "8K",
        }
    }

    /// Of one picture of `gemini-nano-banana-3`, in dollars.
    pub fn price(self) -> f64 {
        match self {
            Tier::One => 0.0336,
            Tier::Two => 0.0504,
            Tier::Four => 0.1134,
            Tier::Eight => 0.3402,
        }
    }
}

/// <https://ai.google.dev/gemini-api/docs/image-generation#aspect-ratios-and-image-size>: the sizes at 1K
/// and 2K. The larger ones are twice and four times the last.
const GOOGLE: [(&str, [u32; 2], [u32; 2]); 14] = [
    ("1:1", [1024, 1024], [2048, 2048]),
    ("1:4", [512, 2048], [1024, 4096]),
    ("1:8", [352, 2816], [704, 5632]),
    ("2:3", [832, 1248], [1664, 2496]),
    ("3:2", [1248, 832], [2496, 1664]),
    ("3:4", [864, 1152], [1752, 2336]),
    ("4:1", [2048, 512], [4096, 1024]),
    ("4:3", [1152, 864], [2336, 1752]),
    ("4:5", [895, 1120], [1817, 2272]),
    ("5:4", [1120, 895], [2272, 1817]),
    ("8:1", [2816, 352], [5632, 704]),
    ("9:16", [756, 1344], [1530, 2720]),
    ("16:9", [1344, 756], [2720, 1530]),
    ("21:9", [1493, 640], [3061, 1312]),
];
/// The shortest side of a picture that Google changes.
const GOOGLE_LEAST: u32 = 512;
/// A canvas may be this much smaller than what was asked for before the next larger one is taken.
const NEARLY: f64 = 0.9;

/// <https://developers.openai.com/api/docs/guides/image-generation>. The most is what its recommended
/// sizes have; larger ones cost more.
const STEP: f64 = 16.0;
const LEAST_PIXELS: f64 = 655_360.0;
const MOST_PIXELS: f64 = 1_572_864.0;
const MOST_RATIO: f64 = 3.0;

/// How much larger a picture gets.
pub const ENLARGED: u32 = 2;

fn sides([w, h]: [u32; 2]) -> [f64; 2] {
    [f64::from(w), f64::from(h)]
}

/// How much `size` can grow until it fills `room`.
fn scale(size: [u32; 2], room: [u32; 2]) -> f64 {
    let ([w, h], [rw, rh]) = (sides(size), sides(room));
    (rw / w).min(rh / h)
}

impl Canvases {
    /// `Err` when a picture of `size` is too large to be enlarged.
    pub(super) fn canvas(self, size: [u32; 2], task: Task) -> Result<Canvas, &'static str> {
        let [w, h] = sides(size);
        match self {
            Canvases::Google => {
                let used = |room: [u32; 2]| {
                    let ([rw, rh], by) = (sides(room), scale(size, room));
                    w * by * h * by / (rw * rh)
                };
                let best = GOOGLE
                    .iter()
                    .max_by(|a, b| used(a.2).total_cmp(&used(b.2)))
                    .unwrap_or(&GOOGLE[0]);
                let (shape, one, two) = *best;
                let small = scale(size, one) >= NEARLY
                    && (!task.has_picture() || one.iter().all(|side| *side >= GOOGLE_LEAST));
                let ([width, height], mut tier) = match small {
                    true => (one, Tier::One),
                    false => (two, Tier::Two),
                };
                if task == Task::Enlarge {
                    let by = scale(size, two);
                    if by < 1.0 {
                        return Err("this picture is too large for this one to enlarge");
                    }
                    let wanted = f64::from(ENLARGED) * NEARLY;
                    tier = match by {
                        by if by >= wanted => Tier::Two,
                        by if by * 2.0 >= wanted => Tier::Four,
                        _ => Tier::Eight,
                    };
                }
                Ok(Canvas {
                    width,
                    height,
                    shape,
                    tier,
                })
            }
            Canvases::Steps => {
                // A narrow one gets more at its long sides.
                let [w, h] = [w.max(h / MOST_RATIO), h.max(w / MOST_RATIO)];
                let by = (LEAST_PIXELS / (w * h))
                    .max(1.0)
                    .min(MOST_PIXELS / (w * h))
                    .sqrt();
                let mut width = (w * by / STEP).ceil() * STEP;
                let mut height = (h * by / STEP).ceil() * STEP;
                // Rounding up may make it narrower than it can be, or larger.
                width = width.max((height / MOST_RATIO / STEP).ceil() * STEP);
                height = height.max((width / MOST_RATIO / STEP).ceil() * STEP);
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let [width, height] = [width as u32, height as u32];
                Ok(Canvas {
                    width,
                    height,
                    shape: "",
                    tier: Tier::One,
                })
            }
        }
    }
}

/// The words of the user with what else has to be said for the task.
pub fn words(task: Task, prompt: &str, references: usize, see_through: bool) -> String {
    let prompt = prompt.trim();
    let or = |other: &str| match prompt {
        "" => other.to_owned(),
        prompt => prompt.to_owned(),
    };
    let mut words = match task {
        Task::New => prompt.to_owned(),
        Task::Cutout if see_through => format!(
            "{prompt}\n\nOne single thing, complete and in the middle, with clean edges. Nothing around it: no ground, no shadow, no frame, no text that was not asked for."
        ),
        Task::Cutout => format!(
            "{prompt}\n\nOne single thing, complete and in the middle, with clean edges, in front of an even, plain ground of one colour that is not in the thing. No shadow, no frame, no text that was not asked for."
        ),
        Task::Change => format!(
            "{prompt}\n\nChange only that in the first picture. Keep everything else, its framing and its proportions exactly as they are."
        ),
        Task::Fill => format!(
            "{}\n\nOnly in the marked part of the first picture. It has to match the light, the colours, the grain and the perspective of what is around it.",
            or("Remove what is there and continue what is around it, as if it had never been there.")
        ),
        Task::Extend => format!(
            "{}\n\nContinue the first picture in the marked part at its edges, without a seam, a frame or a repetition. Keep the rest exactly as it is.",
            or("Show more of the same place.")
        ),
        Task::Split => format!(
            "Take this picture apart into {PARTS} pictures that lie over each other, each as large as the whole, with everything at its exact place and size: first the background alone, with what was in front of it removed and filled in, and then, on a transparent background each, what is in front of it, from the back to the front. {prompt}"
        )
        .trim_end()
        .to_owned(),
        Task::Enlarge => format!(
            "Give the same picture back with more pixels and finer, natural detail. Change nothing: the same content, framing, colours, faces and letters. {prompt}"
        )
        .trim_end()
        .to_owned(),
    };
    if references > 0 && task.has_picture() {
        words += "\n\nThe pictures after it only show what something should look like.";
    } else if references > 0 {
        words += "\n\nThe pictures only show what something should look like.";
    }
    words
}

/// How many pictures one is taken apart into.
pub const PARTS: u32 = 4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fits_what_the_services_take() {
        for size in [
            [64, 64],
            [1080, 1920],
            [600, 400],
            [4000, 500],
            [3000, 2000],
            [700, 5000],
        ] {
            for task in Task::ALL {
                if let Ok(canvas) = Canvases::Google.canvas(size, task) {
                    let least = canvas.width.min(canvas.height);
                    assert!(
                        !task.has_picture() || least >= GOOGLE_LEAST,
                        "{size:?} {task:?}"
                    );
                }
            }
            let canvas = Canvases::Steps.canvas(size, Task::Fill).unwrap();
            let (w, h) = (canvas.width, canvas.height);
            assert_eq!((w % 16, h % 16), (0, 0));
            assert!((655_360..=8_294_400).contains(&(w * h)), "{size:?} {w} {h}");
            assert!(
                w.max(h) <= 3 * w.min(h) && w.max(h) <= 3840,
                "{size:?} {w} {h}"
            );
        }
        let tall = Canvases::Google.canvas([1080, 1920], Task::New).unwrap();
        assert_eq!((tall.shape, tall.tier), ("9:16", Tier::Two));
        let small = Canvases::Google.canvas([600, 400], Task::New).unwrap();
        assert_eq!((small.shape, small.tier), ("3:2", Tier::One));
    }

    #[test]
    fn enlarging_never_begins_with_a_smaller_picture() {
        let tier = |size| {
            Canvases::Google
                .canvas(size, Task::Enlarge)
                .map(|own| own.tier)
        };
        assert_eq!(tier([1000, 1000]), Ok(Tier::Two));
        assert_eq!(tier([2000, 2000]), Ok(Tier::Four));
        assert!(tier([3000, 3000]).is_err());
    }
}
