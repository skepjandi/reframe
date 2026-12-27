//! The services and their models, with limits and prices.
//!
//! Read on 2026-12-26 from the services' own pages and lists of models, named beside each table.
//! Prices are list prices, rounded so that the bill is rather lower.

use super::pictures::{Canvases, Painting, Task};
use super::{Kind, MAX_PROMPT, Shape};
use crate::model::{GEMINI_ENDPOINT, OPENAI_ENDPOINT};

/// Who makes media with the user's own account, or on the user's own server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Studio {
    Gemini,
    OpenRouter,
    OpenAi,
    ElevenLabs,
    Fal,
    /// Any server that answers like OpenAI's for pictures or speech.
    Server,
}

/// A name and how it sounds.
type Voice = (&'static str, &'static str);

/// One model that makes one kind of media.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Model {
    /// Empty when the user's server decides.
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    /// Empty for a voice-over: any name is passed on.
    pub voices: &'static [Voice],
    pub shapes: &'static [Shape],
    /// The shortest and longest it makes, where one can choose.
    pub seconds: Option<(u32, u32)>,
    /// Whether it takes words on how to speak.
    pub style: bool,
    pub max_prompt: usize,
    /// What it does with pictures beyond making one from words in a `shape`.
    pub painting: Option<Painting>,
    pub(super) price: Price,
}

/// In dollars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Price {
    Free,
    File(f64),
    Second(f64),
    /// Of what was asked for; each minute that begins counts.
    Minute(f64),
    Letters(f64),
    /// For each second of speech, by a slow reader.
    Speech(f64),
}

const ALL_SHAPES: &[Shape] = &[Shape::Wide, Shape::Tall, Shape::Square];
const FILM_SHAPES: &[Shape] = &[Shape::Wide, Shape::Tall];

/// Of Gemini, with the word Google describes them by.
const GEMINI_VOICES: &[Voice] = &[
    ("Kore", "firm"),
    ("Puck", "upbeat"),
    ("Charon", "informative"),
    ("Aoede", "breezy"),
    ("Sulafat", "warm"),
    ("Achird", "friendly"),
    ("Gacrux", "mature"),
    ("Achernar", "soft"),
    ("Schedar", "even"),
    ("Leda", "youthful"),
];

/// Of ElevenLabs, which OpenRouter and fal have too: name, sound, and the id ElevenLabs knows it by
/// (<https://api.elevenlabs.io/v1/voices>).
const ELEVEN: [(&str, &str, &str); 8] = [
    ("George", "warm", "JBFqnCBsd6RMkjVDRZzb"),
    ("Sarah", "reassuring", "EXAVITQu4vr4xnSDxMaL"),
    ("Alice", "clear", "Xb7hH8MSUJpSbSDYk0k2"),
    ("Brian", "deep", "nPczCjzI2devNBz1zQrb"),
    ("Charlie", "energetic", "IKne3meq5aSn9XLyUdCD"),
    ("Daniel", "steady", "onwK4e9ZLuTAKqWW03F9"),
    ("Eric", "smooth", "cjVigY5qzO86Huf0OWal"),
    ("Callum", "husky", "N2lVS1w4EtoT3dr4eOWO"),
];
const ELEVEN_VOICES: &[Voice] = &{
    let mut voices = [("", ""); ELEVEN.len()];
    let mut at = 0;
    while at < voices.len() {
        voices[at] = (ELEVEN[at].0, ELEVEN[at].1);
        at += 1;
    }
    voices
};

pub(super) fn eleven_id(voice: &str) -> Option<&'static str> {
    let found = ELEVEN.iter().find(|(name, ..)| *name == voice);
    found.map(|(.., id)| *id)
}

const fn model(kind: Kind, id: &'static str, name: &'static str, price: Price) -> Model {
    Model {
        id,
        name,
        kind,
        voices: &[],
        shapes: &[],
        seconds: None,
        style: false,
        max_prompt: MAX_PROMPT,
        painting: None,
        price,
    }
}

impl Model {
    pub fn tasks(&self) -> &'static [Task] {
        match (self.painting, self.kind) {
            (Some(painting), _) => painting.tasks,
            (None, Kind::Picture) => &[Task::New, Task::Cutout],
            _ => &[],
        }
    }
}

/// <https://ai.google.dev/gemini-api/docs>; the price of speech is the one from 2027-01-01 on.
const GEMINI: &[Model] = &[
    Model {
        voices: GEMINI_VOICES,
        style: true,
        ..model(
            Kind::VoiceOver,
            "gemini-3.8-flash-tts",
            "Gemini 3.8 Flash TTS",
            Price::Speech(0.000_45),
        )
    },
    Model {
        shapes: ALL_SHAPES,
        painting: Some(Painting {
            tasks: &Task::ALL,
            references: 6,
            see_through: true,
            open_mask: false,
            canvases: Canvases::Google,
            each: 0.001,
        }),
        ..model(
            Kind::Picture,
            "gemini-nano-banana-3",
            "Nano Banana 3",
            Price::File(0.0504),
        )
    },
    model(Kind::Music, "lyria-4", "Lyria 4", Price::File(0.10)),
    Model {
        shapes: FILM_SHAPES,
        seconds: Some((3, 15)),
        ..model(
            Kind::Video,
            "gemini-omni-1.2-flash",
            "Gemini Omni 1.2 Flash",
            Price::Second(0.07),
        )
    },
];

/// <https://openrouter.ai/api/v1/models>, `/images/models` and `/videos/models`.
const OPEN_ROUTER: &[Model] = &[
    Model {
        voices: ELEVEN_VOICES,
        ..model(
            Kind::VoiceOver,
            "elevenlabs/eleven-v4",
            "Eleven v4",
            Price::Letters(0.000_08),
        )
    },
    Model {
        shapes: ALL_SHAPES,
        ..model(
            Kind::Picture,
            "google/gemini-nano-banana-3",
            "Nano Banana 3",
            Price::File(0.0504),
        )
    },
    model(Kind::Music, "google/lyria-4", "Lyria 4", Price::File(0.10)),
    // Charged by the second, and nobody knows the length before: 30 seconds.
    model(
        Kind::SoundEffect,
        "bytedance-seed/seed-audio-1-0",
        "Seed Audio 1.0",
        Price::File(0.075),
    ),
    Model {
        shapes: FILM_SHAPES,
        seconds: Some((3, 15)),
        ..model(
            Kind::Video,
            "google/gemini-omni-1.2-flash",
            "Gemini Omni 1.2 Flash",
            Price::Second(0.07),
        )
    },
];

/// <https://developers.openai.com/api/docs/guides/image-generation>; medium quality, a little more
/// than for 1024 x 1024 because the pictures are larger.
const OPEN_AI: &[Model] = &[Model {
    shapes: ALL_SHAPES,
    painting: Some(Painting {
        tasks: &[
            Task::New,
            Task::Cutout,
            Task::Change,
            Task::Fill,
            Task::Extend,
        ],
        references: 6,
        see_through: true,
        open_mask: true,
        canvases: Canvases::Steps,
        // Not named there for one picture; it charges for the pictures it reads by their size.
        each: 0.02,
    }),
    ..model(
        Kind::Picture,
        "gpt-image-2.6-flare",
        "GPT Image 2.6 Flare",
        Price::File(0.07),
    )
}];

/// <https://elevenlabs.io/pricing/api>
const ELEVEN_LABS: &[Model] = &[
    Model {
        voices: ELEVEN_VOICES,
        ..model(
            Kind::VoiceOver,
            "eleven_v4",
            "Eleven v4",
            Price::Letters(0.000_08),
        )
    },
    Model {
        seconds: Some((10, 300)),
        ..model(Kind::Music, "music_v2_5", "Music v2.5", Price::Minute(0.15))
    },
    Model {
        seconds: Some((1, 30)),
        max_prompt: 450,
        ..model(
            Kind::SoundEffect,
            "eleven_text_to_sound_v3",
            "Sound Effects v3",
            Price::Second(0.002),
        )
    },
];

/// `https://fal.ai/models/<id>/llms.txt`
const FAL: &[Model] = &[
    Model {
        shapes: ALL_SHAPES,
        ..model(
            Kind::Picture,
            "fal-ai/flux-2/klein/4b",
            "FLUX.2 klein",
            Price::File(0.005),
        )
    },
    Model {
        voices: ELEVEN_VOICES,
        ..model(
            Kind::VoiceOver,
            "elevenlabs/tts/eleven-v4",
            "Eleven v4",
            Price::Letters(0.000_08),
        )
    },
    Model {
        seconds: Some((10, 300)),
        ..model(
            Kind::Music,
            "elevenlabs/music/v2.5",
            "Music v2.5",
            Price::Minute(0.60),
        )
    },
    Model {
        seconds: Some((1, 30)),
        max_prompt: 450,
        ..model(
            Kind::SoundEffect,
            "elevenlabs/sound-effects/v3",
            "Sound Effects v3",
            Price::Second(0.002),
        )
    },
    Model {
        shapes: FILM_SHAPES,
        seconds: Some((3, 15)),
        ..model(
            Kind::Video,
            "minimax/h3-max/text-to-video",
            "MiniMax H3 Max",
            Price::Second(0.08),
        )
    },
];

const SERVER: &[Model] = &[
    Model {
        shapes: ALL_SHAPES,
        ..model(Kind::Picture, "", "", Price::Free)
    },
    model(Kind::VoiceOver, "", "", Price::Free),
];

impl Studio {
    pub const ALL: [Studio; 6] = [
        Studio::OpenRouter,
        Studio::Gemini,
        Studio::OpenAi,
        Studio::ElevenLabs,
        Studio::Fal,
        Studio::Server,
    ];

    /// For files, keys and the interface. Where the chat has the same service it has the same id, so
    /// that one key does for both.
    pub fn id(self) -> &'static str {
        match self {
            Studio::Gemini => "gemini",
            Studio::OpenRouter => "open_router",
            Studio::OpenAi => "open_ai",
            Studio::ElevenLabs => "eleven_labs",
            Studio::Fal => "fal",
            Studio::Server => "media_server",
        }
    }

    pub fn from_id(id: &str) -> Option<Studio> {
        Studio::ALL.into_iter().find(|studio| studio.id() == id)
    }

    /// Its own name.
    pub fn name(self) -> &'static str {
        match self {
            Studio::Gemini => "Google Gemini",
            Studio::OpenRouter => "OpenRouter",
            Studio::OpenAi => "OpenAI",
            Studio::ElevenLabs => "ElevenLabs",
            Studio::Fal => "fal",
            Studio::Server => "Your own server",
        }
    }

    /// The address of its terms.
    pub fn terms(self) -> Option<&'static str> {
        match self {
            Studio::Gemini => Some("https://ai.google.dev/gemini-api/terms"),
            Studio::OpenRouter => Some("https://openrouter.ai/terms"),
            Studio::OpenAi => Some("https://openai.com/policies/services-agreement"),
            Studio::ElevenLabs => Some("https://elevenlabs.io/terms"),
            Studio::Fal => Some("https://fal.ai/legal/terms-of-service"),
            Studio::Server => None,
        }
    }

    /// `None`: the user says where it is.
    pub fn address(self) -> Option<&'static str> {
        match self {
            Studio::Gemini => Some(GEMINI_ENDPOINT),
            Studio::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Studio::OpenAi => Some(OPENAI_ENDPOINT),
            Studio::ElevenLabs => Some("https://api.elevenlabs.io"),
            Studio::Fal => Some("https://queue.fal.run"),
            Studio::Server => None,
        }
    }

    pub fn takes_address(self) -> bool {
        self == Studio::Server
    }

    pub fn needs_key(self) -> bool {
        self != Studio::Server
    }

    /// The first of a kind is the one that is used when nobody names one.
    pub fn models(self) -> &'static [Model] {
        match self {
            Studio::Gemini => GEMINI,
            Studio::OpenRouter => OPEN_ROUTER,
            Studio::OpenAi => OPEN_AI,
            Studio::ElevenLabs => ELEVEN_LABS,
            Studio::Fal => FAL,
            Studio::Server => SERVER,
        }
    }

    pub fn model(self, kind: Kind) -> Option<&'static Model> {
        self.models().iter().find(|model| model.kind == kind)
    }
}
