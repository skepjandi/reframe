//! Voice-overs, pictures, music and short videos from the user's own account with Google.
//!
//! One request, one file, and nothing kept there (`store: false`). A request is never sent twice
//! by itself: every one costs money, and after a broken connection nobody knows whether it did.
//!
//! Names, limits and prices are from <https://ai.google.dev/gemini-api/docs>, read on 2026-12-24.
//! The price of speech is the one from 2027-01-01 on.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::model::http::{Auth, Call, send};
use crate::model::{ApiKey, Cancel, Endpoint, ModelError};

/// As the user is told.
pub const PROVIDER: &str = "Google Gemini";
pub const TERMS: &str = "https://ai.google.dev/gemini-api/terms";
/// The most letters of a text to speak or of a description.
pub const MAX_PROMPT: usize = 4_000;
const MAX_STYLE: usize = 300;
const SECONDS: std::ops::RangeInclusive<u32> = 3..=10;

/// Voices, with the word Google describes them by.
pub const VOICES: &[(&str, &str)] = &[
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    VoiceOver,
    Picture,
    Music,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub enum Shape {
    #[default]
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "9:16")]
    Tall,
    #[serde(rename = "1:1")]
    Square,
}

/// One file to make.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wish {
    pub kind: Kind,
    /// The words to speak, or a description of what to make.
    pub prompt: String,
    #[serde(default)]
    pub voice: Option<String>,
    /// How to speak.
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub shape: Option<Shape>,
    #[serde(default)]
    pub seconds: Option<u32>,
}

impl Kind {
    pub fn model(self) -> &'static str {
        match self {
            Kind::VoiceOver => "gemini-3.8-flash-tts",
            Kind::Picture => "gemini-nano-banana-3",
            Kind::Music => "lyria-4",
            Kind::Video => "gemini-omni-1.2-flash",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::VoiceOver => "Make a voice-over",
            Kind::Picture => "Make a picture",
            Kind::Music => "Make music",
            Kind::Video => "Make a video",
        }
    }

    fn block(self) -> &'static str {
        match self {
            Kind::VoiceOver | Kind::Music => "audio",
            Kind::Picture => "image",
            Kind::Video => "video",
        }
    }
}

impl Shape {
    fn id(self) -> &'static str {
        match self {
            Shape::Wide => "16:9",
            Shape::Tall => "9:16",
            Shape::Square => "1:1",
        }
    }
}

impl Wish {
    /// Whether it can be asked for.
    ///
    /// # Errors
    /// What to change, in words for the model that asked.
    pub fn check(&self) -> Result<(), String> {
        let letters = self.prompt.chars().count();
        if self.prompt.trim().is_empty() || letters > MAX_PROMPT {
            return Err(format!(
                "`prompt` needs 1 to {MAX_PROMPT} letters; it has {letters}"
            ));
        }
        let speaks = self.kind == Kind::VoiceOver;
        if !speaks && (self.voice.is_some() || self.style.is_some()) {
            return Err("`voice` and `style` are for a voice-over".to_owned());
        }
        if let Some(voice) = &self.voice
            && VOICES.iter().all(|(name, _)| name != voice)
        {
            return Err(format!("there is no voice {voice:?}"));
        }
        if self
            .style
            .as_ref()
            .is_some_and(|style| style.chars().count() > MAX_STYLE)
        {
            return Err(format!("`style` has more than {MAX_STYLE} letters"));
        }
        if self.shape.is_some() && !matches!(self.kind, Kind::Picture | Kind::Video) {
            return Err("`shape` is for a picture or a video".to_owned());
        }
        if self.kind == Kind::Video && self.shape == Some(Shape::Square) {
            return Err("a video is 16:9 or 9:16".to_owned());
        }
        match self.seconds {
            Some(_) if self.kind != Kind::Video => Err("`seconds` is for a video".to_owned()),
            Some(seconds) if !SECONDS.contains(&seconds) => {
                Err("a video has 3 to 10 seconds".to_owned())
            }
            _ => Ok(()),
        }
    }

    fn voice(&self) -> &str {
        self.voice.as_deref().unwrap_or(VOICES[0].0)
    }

    fn seconds(&self) -> u32 {
        self.seconds.unwrap_or(5)
    }

    /// What it will cost, in cents: rounded up, and for speech by a slow reader, so that the bill
    /// is rather lower than higher.
    pub fn cents(&self) -> u64 {
        let dollars = match self.kind {
            Kind::VoiceOver => {
                let seconds: f64 = self
                    .prompt
                    .chars()
                    // In Chinese, Japanese and Korean one letter is a syllable or a word.
                    .map(|letter| if letter >= '\u{2e80}' { 0.35 } else { 0.1 })
                    .sum();
                seconds * 0.000_45
            }
            Kind::Picture => 0.0504,
            Kind::Music => 0.10,
            Kind::Video => f64::from(self.seconds()) * 0.07,
        };
        // A fraction of a cent for the words sent there.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let cents = (dollars * 100.0 + 0.2).ceil() as u64;
        cents
    }

    /// All that is sent, for the user to read before.
    pub fn told(&self) -> Value {
        let shape = self.shape.unwrap_or_default().id();
        let mut told = json!({ "model": self.kind.model(), "prompt": self.prompt });
        match self.kind {
            Kind::VoiceOver => {
                told["voice"] = self.voice().into();
                if let Some(style) = &self.style {
                    told["style"] = style.as_str().into();
                }
            }
            Kind::Picture => told["shape"] = shape.into(),
            Kind::Music => {}
            Kind::Video => {
                told["shape"] = shape.into();
                told["seconds"] = self.seconds().into();
            }
        }
        told["cost"] = format!("about ${:.2}, estimated", dollars(self.cents())).into();
        told
    }

    fn body(&self) -> Value {
        let shape = self.shape.unwrap_or_default().id();
        let mut text = json!({ "type": "text", "text": self.prompt });
        let mut format = json!({ "type": self.kind.block() });
        let mut body = json!({ "model": self.kind.model(), "store": false });
        match self.kind {
            Kind::VoiceOver => {
                if let Some(style) = &self.style {
                    text["annotations"] = json!([{ "type": "speech_metadata", "style": style }]);
                }
                body["generation_config"] = json!({ "speech_config": [{ "voice": self.voice() }] });
            }
            Kind::Picture => {
                format["aspect_ratio"] = shape.into();
                format["image_size"] = "2K".into();
            }
            Kind::Music => {}
            Kind::Video => {
                format["aspect_ratio"] = shape.into();
                format["resolution"] = "720p".into();
                format["duration"] = format!("{}s", self.seconds()).into();
            }
        }
        body["input"] = json!([{ "type": "user_input", "content": [text] }]);
        body["response_format"] = format;
        body
    }
}

/// Cents as dollars.
pub fn dollars(cents: u64) -> f64 {
    #[expect(clippy::cast_precision_loss)]
    let cents = cents as f64;
    cents / 100.0
}

/// Whether nothing was charged for sure after this error. Otherwise it may have been.
pub fn was_free(error: &ModelError) -> bool {
    matches!(
        error,
        ModelError::BadKey
            | ModelError::NoCredit
            | ModelError::RateLimited { .. }
            | ModelError::Refused
            | ModelError::UnknownModel
            | ModelError::BadRequest
            | ModelError::ContextTooLong
            | ModelError::Address(_)
            | ModelError::NotAllowed
    )
}

/// Makes it. The bytes are of a stranger: look at what they are before using them.
///
/// # Errors
/// As a model answers; see [`was_free`] for what they mean for the bill.
pub fn make(
    endpoint: &Endpoint,
    key: &ApiKey,
    wish: &Wish,
    cancel: &Cancel,
) -> Result<Vec<u8>, ModelError> {
    let call = Call {
        endpoint,
        path: "/interactions",
        auth: Auth::Header("x-goog-api-key", key),
        headers: &[("api-revision", "2026-05-20")],
        body: Some(wish.body().to_string().into_bytes()),
    };
    let answer = send(call, cancel, explain)?.json()?;
    if answer["status"]
        .as_str()
        .is_some_and(|status| status != "completed")
    {
        let code = answer["errors"][0]["code"].as_str().unwrap_or_default();
        return Err(refusal(code).unwrap_or(ModelError::Interrupted));
    }
    let steps = answer["steps"].as_array();
    let steps = steps.ok_or(ModelError::Protocol("it has no steps"))?;
    let outputs = steps.iter().filter(|step| step["type"] == "model_output");
    let blocks = outputs
        .filter_map(|step| step["content"].as_array())
        .flatten();
    let file = blocks
        .filter(|block| block["type"] == wish.kind.block())
        .filter_map(|block| block["data"].as_str())
        .next_back();
    let file = file.ok_or(ModelError::Empty)?;
    STANDARD
        .decode(file)
        .map_err(|_| ModelError::Protocol("the file is not base64"))
}

fn refusal(code: &str) -> Option<ModelError> {
    match code.to_ascii_lowercase().as_str() {
        "prohibited_content" | "recitation" | "safety" | "blocklist" | "content_blocked" => {
            Some(ModelError::Refused)
        }
        "resource_exhausted" | "rate_limit_exceeded" | "quota_exceeded" | "too_many_requests" => {
            Some(ModelError::RateLimited { retry_after: None })
        }
        "unauthenticated" | "permission_denied" => Some(ModelError::BadKey),
        "not_found" => Some(ModelError::UnknownModel),
        _ => None,
    }
}

fn explain(_: u16, body: &Value) -> Option<ModelError> {
    let error = body.get("error")?;
    let words = [&error["code"], &error["status"]];
    if let Some(known) = words.iter().find_map(|word| refusal(word.as_str()?)) {
        return Some(known);
    }
    let message = error["message"].as_str().unwrap_or_default();
    let about_key = message.to_ascii_lowercase().contains("api key");
    about_key.then_some(ModelError::BadKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::testing::{Script, Server};

    fn wish(value: Value) -> Wish {
        serde_json::from_value(value).unwrap()
    }

    fn ask(scripts: Vec<Script>, wish: &Wish) -> (Result<Vec<u8>, ModelError>, Vec<String>) {
        let server = Server::start(scripts);
        let key = ApiKey::new("secret-key").unwrap();
        let made = make(&server.endpoint(), &key, wish, &Cancel::new());
        let sent = server.requests().into_iter().map(|request| {
            assert_eq!(request.header("x-goog-api-key"), Some("secret-key"));
            request.body
        });
        (made, sent.collect())
    }

    #[test]
    fn what_is_shown_is_what_is_sent() {
        let wish = wish(
            json!({ "kind": "voice_over", "prompt": "Hello there", "voice": "Puck",
            "style": "calm" }),
        );
        wish.check().unwrap();
        let answer = json!({ "status": "completed", "steps": [
            { "type": "thought", "content": [{ "type": "audio", "data": "bm8=" }] },
            { "type": "model_output", "content": [{ "type": "text", "text": "x" },
                { "type": "audio", "mime_type": "audio/wav", "data": "UklGRg==" }] }] });
        let (made, sent) = ask(vec![Script::json(200, &answer.to_string())], &wish);
        assert_eq!(made.unwrap(), b"RIFF");
        let sent: Value = serde_json::from_str(&sent[0]).unwrap();
        assert_eq!(sent["store"], false, "nothing is kept there");
        let told = wish.told();
        assert_eq!(sent["model"], told["model"]);
        let text = &sent["input"][0]["content"][0];
        assert_eq!(text["text"], told["prompt"]);
        assert_eq!(text["annotations"][0]["style"], told["style"]);
        assert_eq!(
            sent["generation_config"]["speech_config"][0]["voice"],
            told["voice"]
        );
    }

    #[test]
    fn a_paid_request_is_never_sent_again() {
        let wish = wish(json!({ "kind": "music", "prompt": "Calm piano" }));
        let blocked = r#"{"error":{"code":"prohibited_content","message":"no"}}"#;
        let failed = r#"{"status":"failed","errors":[{"code":"INTERNAL"}]}"#;
        let cases = [
            (Script::json(400, blocked), ModelError::Refused, true),
            (Script::json(503, "{}"), ModelError::Overloaded, false),
            (Script::json(200, failed), ModelError::Interrupted, false),
            (
                Script::json(200, r#"{"steps":[]}"#),
                ModelError::Empty,
                false,
            ),
        ];
        for (script, expected, free) in cases {
            let (made, sent) = ask(vec![script.clone(), script], &wish);
            assert_eq!(made, Err(expected.clone()));
            assert_eq!(sent.len(), 1, "{expected}");
            assert_eq!(was_free(&expected), free, "{expected}");
        }
    }

    #[test]
    fn a_wish_that_cannot_be_is_not_sent() {
        for (value, word) in [
            (json!({ "kind": "music", "prompt": " " }), "prompt"),
            (
                json!({ "kind": "music", "prompt": "x", "voice": "Kore" }),
                "voice",
            ),
            (
                json!({ "kind": "voice_over", "prompt": "x", "voice": "My boss" }),
                "voice",
            ),
            (
                json!({ "kind": "video", "prompt": "x", "seconds": 60 }),
                "seconds",
            ),
            (
                json!({ "kind": "video", "prompt": "x", "shape": "1:1" }),
                "video",
            ),
        ] {
            let error = wish(value).check().unwrap_err();
            assert!(error.contains(word), "{error}");
        }
    }

    #[test]
    fn the_price_is_rather_too_high() {
        let cents = |value| wish(value).cents();
        assert_eq!(cents(json!({ "kind": "picture", "prompt": "x" })), 6);
        assert_eq!(
            cents(json!({ "kind": "video", "prompt": "x", "seconds": 10 })),
            71
        );
        // Four minutes at a usual pace; the list says 0.45 cents for ten seconds.
        let speech = json!({ "kind": "voice_over", "prompt": "a".repeat(4_000) });
        assert!((11..=20).contains(&cents(speech)));
    }
}
