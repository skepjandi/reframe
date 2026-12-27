//! Voice-overs, pictures, music, sound effects and short videos from the user's own account at a
//! service, or from a server of the user.
//!
//! One request, one file. A request is never sent twice by itself: every one costs money, and after a
//! broken connection nobody knows whether it did. A key goes only to the service it is for, and a
//! file is fetched only from where the service keeps its files.

mod catalogue;
mod direct;
mod gemini;
mod jobs;
mod pictures;

use ::base64::Engine as _;
use ::base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::http::{Auth, Call, Reply, send};
use crate::model::{ApiKey, Cancel, Endpoint, ModelError};
use catalogue::Price;
pub use catalogue::{Model, Studio};
use pictures::Canvases;
pub use pictures::{Canvas, ENLARGED, PARTS, Painting, Picture, Pictures, Task, words};

/// The most letters of a text to speak or of a description.
pub const MAX_PROMPT: usize = 4_000;
const MAX_STYLE: usize = 300;
/// The most letters of a name of a voice or model of the user's own server.
const MAX_NAME: usize = 200;
/// The largest file that is taken.
const MOST: u64 = 200 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    VoiceOver,
    Picture,
    Music,
    SoundEffect,
    Video,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::VoiceOver,
        Kind::Picture,
        Kind::Music,
        Kind::SoundEffect,
        Kind::Video,
    ];

    /// The same as in JSON.
    pub fn id(self) -> &'static str {
        match self {
            Kind::VoiceOver => "voice_over",
            Kind::Picture => "picture",
            Kind::Music => "music",
            Kind::SoundEffect => "sound_effect",
            Kind::Video => "video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "9:16")]
    Tall,
    #[serde(rename = "1:1")]
    Square,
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

/// One file to make.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wish {
    pub kind: Kind,
    /// The words to speak, or a description of what to make.
    #[serde(default)]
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
    /// One of [`Studio::models`], or a name the user's own server knows.
    #[serde(default)]
    pub model: Option<String>,
    /// What to do, for a picture.
    #[serde(default)]
    pub task: Task,
    /// Of the picture that is made, or that goes along, in pixels.
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// How many pictures go along to show what something looks like.
    #[serde(skip)]
    pub references: usize,
    /// The first of them shows where the new picture will be.
    #[serde(skip)]
    pub fits_in: bool,
}

/// A wish that a service can carry out.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    studio: Studio,
    model: &'static Model,
    wish: Wish,
    pictures: Pictures,
}

impl Order {
    /// # Errors
    /// What to change, in words for the model or the person that asked.
    pub fn new(studio: Studio, wish: Wish) -> Result<Order, String> {
        let own = studio == Studio::Server;
        let named = wish.model.as_deref().filter(|_| !own);
        let model = match named {
            Some(name) => {
                let mut models = studio.models().iter();
                models.find(|model| model.id == name && model.kind == wish.kind)
            }
            None => studio.model(wish.kind),
        };
        let model = model.ok_or_else(|| match named {
            Some(name) => format!("{} has no model {name:?} for this", studio.name()),
            None => format!("{} does not make this", studio.name()),
        })?;
        check(&wish, model)?;
        if let (Some(painting), Some(size)) = (model.painting, wish.size) {
            painting.canvases.canvas(size, wish.task)?;
        }
        Ok(Order {
            studio,
            model,
            wish,
            pictures: Pictures::default(),
        })
    }

    /// The same with the pictures that go along. They have to be those the user is shown.
    #[must_use]
    pub fn with(self, pictures: Pictures) -> Order {
        Order { pictures, ..self }
    }

    pub fn pictures(&self) -> &Pictures {
        &self.pictures
    }

    /// The size its pictures have to have, and the answer will have.
    pub fn canvas(&self) -> Option<Canvas> {
        let canvases = self.model.painting?.canvases;
        canvases.canvas(self.wish.size?, self.wish.task).ok()
    }

    /// Whether nothing is around the thing that comes back.
    pub fn is_see_through(&self) -> bool {
        let can = self.model.painting.is_some_and(|own| own.see_through);
        can && self.wish.task == Task::Cutout
    }

    /// The words as they are sent.
    pub fn words(&self) -> String {
        let wish = &self.wish;
        match wish.kind {
            Kind::Picture => {
                let words = pictures::words(
                    wish.task,
                    &wish.prompt,
                    wish.references,
                    self.is_see_through(),
                );
                match wish.fits_in {
                    true => words + FITS_IN,
                    false => words,
                }
            }
            _ => wish.prompt.clone(),
        }
    }

    /// Whether its mask is open where something new comes, and not white.
    pub fn wants_open_mask(&self) -> bool {
        self.model.painting.is_some_and(|own| own.open_mask)
    }

    /// How many pictures go along. A mask is part of its picture.
    pub fn sent(&self) -> usize {
        usize::from(self.wish.task.has_picture()) + self.wish.references
    }

    /// The pictures are there that it needs.
    fn is_complete(&self) -> bool {
        let (task, own) = (self.wish.task, &self.pictures);
        own.base.is_some() == task.has_picture()
            && own.mask.is_some() == task.has_mask()
            && own.references.len() == self.wish.references
    }

    pub fn studio(&self) -> Studio {
        self.studio
    }

    pub fn wish(&self) -> &Wish {
        &self.wish
    }

    pub fn kind(&self) -> Kind {
        self.wish.kind
    }

    /// Its id. For the user's own server the name the user gave, or nothing.
    pub fn model(&self) -> &str {
        match self.studio {
            Studio::Server => self.wish.model.as_deref().unwrap_or_default(),
            _ => self.model.id,
        }
    }

    fn voice(&self) -> &str {
        let first = self.model.voices.first().map(|(name, _)| *name);
        self.wish.voice.as_deref().or(first).unwrap_or_default()
    }

    fn shape(&self) -> Shape {
        self.wish.shape.unwrap_or_default()
    }

    fn seconds(&self) -> u32 {
        self.wish.seconds.unwrap_or(match self.wish.kind {
            Kind::Music => 30,
            _ => 5,
        })
    }

    /// What it will cost, in cents: rounded up, so that the bill is rather lower than higher.
    pub fn cents(&self) -> u64 {
        #[expect(clippy::cast_precision_loss)]
        let letters = self.wish.prompt.chars().count() as f64;
        let seconds = f64::from(self.seconds());
        let price = match (self.model.painting, self.canvas()) {
            (
                Some(Painting {
                    canvases: Canvases::Google,
                    ..
                }),
                Some(canvas),
            ) => Price::File(canvas.tier.price()),
            _ => self.model.price,
        };
        let dollars = match price {
            Price::Free => return 0,
            Price::File(price) => price,
            Price::Second(price) => seconds * price,
            Price::Minute(price) => (seconds / 60.0).ceil() * price,
            Price::Letters(price) => letters * price,
            Price::Speech(price) => speaking(&self.wish.prompt) * price,
        };
        let parts = if self.wish.task == Task::Split {
            PARTS
        } else {
            1
        };
        #[expect(clippy::cast_precision_loss)]
        let sent = self.sent() as f64 * self.model.painting.map_or(0.0, |own| own.each);
        let dollars = dollars * f64::from(parts) + sent;
        // A fraction of a cent for the words sent there.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let cents = (dollars * 100.0 + 0.2).ceil() as u64;
        cents
    }

    /// All that is sent, for the user to read before.
    pub fn told(&self) -> Value {
        let mut told = json!({ "prompt": self.words() });
        if !self.model().is_empty() {
            told["model"] = self.model().into();
        }
        if self.wish.kind == Kind::VoiceOver && !self.voice().is_empty() {
            told["voice"] = self.voice().into();
        }
        if let Some(style) = &self.wish.style {
            told["style"] = style.as_str().into();
        }
        if let Some([width, height]) = self.wish.size {
            told["size"] = format!("{width} x {height}").into();
        } else if !self.model.shapes.is_empty() {
            told["shape"] = self.shape().id().into();
        }
        if self.model.seconds.is_some() {
            told["seconds"] = self.seconds().into();
        }
        if self.model.price != Price::Free {
            told["cost"] = format!("about ${:.2}, estimated", dollars(self.cents())).into();
        }
        told
    }
}

/// Seconds a slow reader takes.
fn speaking(text: &str) -> f64 {
    // In Chinese, Japanese and Korean one letter is a syllable or a word.
    let seconds = |letter| if letter >= '\u{2e80}' { 0.35 } else { 0.1 };
    text.chars().map(seconds).sum()
}

fn check(wish: &Wish, model: &Model) -> Result<(), String> {
    let letters = wish.prompt.chars().count();
    let silent = wish.kind == Kind::Picture && !wish.task.needs_words();
    if (wish.prompt.trim().is_empty() && !silent) || letters > model.max_prompt {
        let most = model.max_prompt;
        return Err(format!(
            "`prompt` needs 1 to {most} letters; it has {letters}"
        ));
    }
    check_picture(wish, model)?;
    if let Some(voice) = &wish.voice {
        if wish.kind != Kind::VoiceOver {
            return Err("`voice` is for a voice-over".to_owned());
        }
        let known = model.voices.iter().any(|(name, _)| name == voice);
        // The names of the user's own server are not known here.
        let free = model.voices.is_empty() && voice.len() <= MAX_NAME;
        if !known && !free {
            return Err(format!("there is no voice {voice:?}"));
        }
    }
    if let Some(style) = &wish.style {
        if !model.style {
            return Err("this one does not take a `style`".to_owned());
        }
        if style.chars().count() > MAX_STYLE {
            return Err(format!("`style` has more than {MAX_STYLE} letters"));
        }
    }
    if let Some(shape) = &wish.shape
        && !model.shapes.contains(shape)
    {
        let shapes: Vec<_> = model.shapes.iter().map(|shape| shape.id()).collect();
        return Err(match shapes.is_empty() {
            true => "`shape` is for a picture or a video".to_owned(),
            false => format!("this one makes {}", shapes.join(" or ")),
        });
    }
    if wish
        .model
        .as_ref()
        .is_some_and(|name| name.len() > MAX_NAME)
    {
        return Err("the name of the model is too long".to_owned());
    }
    match (wish.seconds, model.seconds) {
        (Some(_), None) => {
            Err("this one decides the length itself; leave out `seconds`".to_owned())
        }
        (Some(seconds), Some((least, most))) if !(least..=most).contains(&seconds) => {
            Err(format!("this one makes {least} to {most} `seconds`"))
        }
        _ => Ok(()),
    }
}

const FITS_IN: &str = "\n\nThe first of these pictures shows the place it will be put into, in the middle: match its light, its colours, its perspective and its style, and do not repeat what is there.";

/// The least and most pixels of a side that can be asked for.
const SIDES: std::ops::RangeInclusive<u32> = 16..=8_192;

fn check_picture(wish: &Wish, model: &Model) -> Result<(), String> {
    let task = wish.task;
    if wish.kind != Kind::Picture {
        let plain = task == Task::New && wish.size.is_none() && wish.references == 0;
        return match plain {
            true => Ok(()),
            false => Err("`task` and `size` are for a picture".to_owned()),
        };
    }
    if !model.tasks().contains(&task) {
        let tasks: Vec<_> = model.tasks().iter().map(|task| task.id()).collect();
        return Err(format!("this one can only do: {}", tasks.join(", ")));
    }
    let most = model.painting.map_or(0, |own| own.references);
    if wish.references > most {
        return Err(match most {
            0 => "this one takes no pictures of how something looks".to_owned(),
            most => format!("this one takes {most} pictures at most"),
        });
    }
    match wish.size {
        Some(_) if wish.shape.is_some() => Err("say either `size` or `shape`".to_owned()),
        Some(_) if model.painting.is_none() => {
            Err("this one makes only its own sizes; say a `shape`".to_owned())
        }
        Some(size) if !size.iter().all(|side| SIDES.contains(side)) => Err(format!(
            "each side of `size` is {} to {} pixels",
            SIDES.start(),
            SIDES.end()
        )),
        None if task.has_picture() => Err("the size of the picture is not known".to_owned()),
        _ => Ok(()),
    }
}

/// Cents as dollars.
pub fn dollars(cents: u64) -> f64 {
    #[expect(clippy::cast_precision_loss)]
    let cents = cents as f64;
    cents / 100.0
}

/// What came back. The bytes are of a stranger: look at what they are before using them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub bytes: Vec<u8>,
    /// The others, when a picture was taken apart: the first is at the bottom.
    pub more: Vec<Vec<u8>>,
    /// What the service says it cost, rounded up.
    pub cents: Option<u64>,
}

impl Made {
    fn without_price(bytes: Vec<u8>) -> Made {
        Made {
            bytes,
            more: Vec::new(),
            cents: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: ModelError,
    /// It is certain that nothing was charged.
    pub free: bool,
}

type Outcome<T> = Result<T, Failure>;

/// Something went wrong after the service had the request.
fn unsure(error: ModelError) -> Failure {
    Failure { error, free: false }
}

/// Makes it. Blocks until the file is there, which takes minutes for a video.
///
/// # Errors
/// See [`Failure`].
pub fn make(
    order: &Order,
    endpoint: &Endpoint,
    key: Option<&ApiKey>,
    cancel: &Cancel,
) -> Result<Made, Failure> {
    let sending = Sending {
        order,
        endpoint,
        key,
        cancel,
    };
    if !order.is_complete() {
        // A mistake of the caller. Nothing leaves the device.
        return Err(Failure {
            error: ModelError::BadRequest,
            free: true,
        });
    }
    if order.studio.needs_key() {
        sending.key()?;
    }
    match order.studio {
        Studio::Gemini => gemini::make(&sending),
        Studio::OpenRouter if order.wish.kind == Kind::Video => jobs::open_router(&sending),
        Studio::OpenRouter => direct::open_router(&sending),
        Studio::OpenAi => direct::open_ai(&sending),
        Studio::ElevenLabs => direct::eleven_labs(&sending),
        Studio::Fal => jobs::fal(&sending),
        Studio::Server => direct::server(&sending),
    }
}

/// An order on its way.
struct Sending<'a> {
    order: &'a Order,
    endpoint: &'a Endpoint,
    key: Option<&'a ApiKey>,
    cancel: &'a Cancel,
}

impl<'a> Sending<'a> {
    fn key(&self) -> Outcome<&'a ApiKey> {
        self.key.ok_or(Failure {
            error: ModelError::BadKey,
            free: true,
        })
    }

    fn bearer(&self) -> Auth<'a> {
        self.key.map_or(Auth::None, Auth::Bearer)
    }

    /// The request that may cost something. It is sent once.
    fn post(
        &self,
        path: &str,
        auth: Auth<'_>,
        headers: &[(&'static str, &str)],
        body: &Value,
    ) -> Outcome<Reply> {
        let call = Call {
            endpoint: self.endpoint,
            path,
            auth,
            headers,
            body: Some(body.to_string().into_bytes()),
        };
        send(call, self.cancel, explain).map_err(|error| Failure {
            free: was_free(self.order.studio, &error),
            error,
        })
    }

    fn get(&self, path: &str, auth: Auth<'_>) -> Result<Reply, ModelError> {
        let call = Call {
            endpoint: self.endpoint,
            path,
            auth,
            headers: &[],
            body: None,
        };
        send(call, self.cancel, explain)
    }
}

/// Whether nothing was charged for sure when the service answered the request itself with this.
fn was_free(studio: Studio, error: &ModelError) -> bool {
    match error {
        ModelError::BadKey
        | ModelError::NoCredit
        | ModelError::RateLimited { .. }
        | ModelError::UnknownModel
        | ModelError::ContextTooLong
        | ModelError::Address(_)
        | ModelError::NotAllowed => true,
        // fal may charge for a request it could not use.
        ModelError::BadRequest => studio != Studio::Fal,
        // OpenAI does not say whether a picture it made and then held back is charged.
        ModelError::Refused => !matches!(studio, Studio::OpenAi | Studio::Fal),
        _ => false,
    }
}

/// What the services' own words mean.
fn refusal(code: &str) -> Option<ModelError> {
    let code = code.to_ascii_lowercase();
    match code.as_str() {
        "prohibited_content"
        | "recitation"
        | "safety"
        | "blocklist"
        | "content_blocked"
        | "image_safety"
        | "image_prohibited_content"
        | "image_recitation"
        | "image_other"
        | "spii"
        | "moderation_blocked"
        | "content_policy_violation" => Some(ModelError::Refused),
        "resource_exhausted" | "rate_limit_exceeded" | "too_many_requests" => {
            Some(ModelError::RateLimited { retry_after: None })
        }
        "credit_balance_exhausted"
        | "insufficient_quota"
        | "insufficient_credits"
        | "quota_exceeded" => Some(ModelError::NoCredit),
        "unauthenticated" | "permission_denied" | "invalid_api_key" => Some(ModelError::BadKey),
        "not_found" | "model_not_found" => Some(ModelError::UnknownModel),
        _ if code.ends_with("spend_limit_exceeded") => Some(ModelError::NoCredit),
        _ => None,
    }
}

/// All services put a word somewhere in `error` or `detail`.
fn explain(_: u16, body: &Value) -> Option<ModelError> {
    let places = [
        &body["error"],
        &body["detail"],
        &body["detail"][0],
        &body["error"]["metadata"],
    ];
    let words = places
        .iter()
        .flat_map(|place| [&place["code"], &place["status"], &place["type"]])
        .chain([&body["error_type"]]);
    if let Some(known) = words.into_iter().find_map(|word| refusal(word.as_str()?)) {
        return Some(known);
    }
    let message = body["error"]["message"].as_str().unwrap_or_default();
    let about_key = message.to_ascii_lowercase().contains("api key");
    about_key.then_some(ModelError::BadKey)
}

fn base64(data: Option<&str>) -> Outcome<Vec<u8>> {
    let data = data.ok_or(unsure(ModelError::Empty))?;
    let bytes = STANDARD.decode(data);
    bytes.map_err(|_| unsure(ModelError::Protocol("the file is not base64")))
}

/// A price in dollars.
fn cents_of(cost: &Value) -> Option<u64> {
    let cost = cost
        .as_f64()
        .filter(|cost| (0.0..10_000.0).contains(cost))?;
    // 0.1 dollars are not 10.000000000000002 cents.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cents = (cost * 100.0 - 1e-6).ceil().max(0.0) as u64;
    Some(cents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::testing::{Received, Script, Server};

    fn wish(value: Value) -> Wish {
        serde_json::from_value(value).unwrap()
    }

    pub(super) fn order(studio: Studio, value: Value) -> Order {
        Order::new(studio, wish(value)).unwrap()
    }

    pub(super) fn ask_server(order: &Order, server: &Server) -> (Outcome<Made>, Vec<Received>) {
        let key = ApiKey::new("secret-key").unwrap();
        let made = make(order, &server.endpoint(), Some(&key), &Cancel::new());
        (made, server.requests())
    }

    pub(super) fn ask(order: &Order, scripts: Vec<Script>) -> (Outcome<Made>, Vec<Received>) {
        ask_server(order, &Server::start(scripts))
    }

    #[test]
    fn gemini_is_sent_what_is_shown() {
        let order = order(
            Studio::Gemini,
            json!({ "kind": "voice_over", "prompt": "Hello there", "voice": "Puck",
            "style": "calm" }),
        );
        let answer = json!({ "status": "completed", "steps": [
            { "type": "thought", "content": [{ "type": "audio", "data": "bm8=" }] },
            { "type": "model_output", "content": [{ "type": "text", "text": "x" },
                { "type": "audio", "mime_type": "audio/wav", "data": "UklGRg==" }] }] });
        let (made, sent) = ask(&order, vec![Script::json(200, &answer.to_string())]);
        assert_eq!(made.unwrap().bytes, b"RIFF");
        assert_eq!(sent[0].header("x-goog-api-key"), Some("secret-key"));
        let (sent, told) = (sent[0].json(), order.told());
        assert_eq!(sent["store"], false, "nothing is kept there");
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
    fn a_paid_request_is_never_sent_again_and_called_free_only_when_it_is() {
        let blocked = r#"{"error":{"code":"prohibited_content","message":"no"}}"#;
        let failed = r#"{"status":"failed","errors":[{"code":"INTERNAL"}]}"#;
        let late = r#"{"status":"failed","errors":[{"code":"IMAGE_SAFETY"}]}"#;
        let moderated = r#"{"error":{"code":"moderation_blocked","message":"no"}}"#;
        let broke = r#"{"error":{"type":"insufficient_quota","code":"credit_balance_exhausted"}}"#;
        let labs = r#"{"detail":{"type":"x","code":"quota_exceeded","message":"m"}}"#;
        let refused = ModelError::Refused;
        let cases = [
            (
                Studio::Gemini,
                Script::json(400, blocked),
                refused.clone(),
                true,
            ),
            (
                Studio::Gemini,
                Script::json(200, late),
                refused.clone(),
                false,
            ),
            (
                Studio::Gemini,
                Script::json(503, "{}"),
                ModelError::Overloaded,
                false,
            ),
            (
                Studio::Gemini,
                Script::json(200, failed),
                ModelError::Interrupted,
                false,
            ),
            (
                Studio::Gemini,
                Script::json(200, r#"{"steps":[]}"#),
                ModelError::Empty,
                false,
            ),
            (Studio::OpenAi, Script::json(400, moderated), refused, false),
            (
                Studio::OpenAi,
                Script::json(429, broke),
                ModelError::NoCredit,
                true,
            ),
            (
                Studio::OpenAi,
                Script::json(200, "{").and_break(),
                ModelError::Interrupted,
                false,
            ),
            (
                Studio::OpenRouter,
                Script::json(402, "{}"),
                ModelError::NoCredit,
                true,
            ),
            (
                Studio::Fal,
                Script::json(422, "{}"),
                ModelError::BadRequest,
                false,
            ),
            (
                Studio::ElevenLabs,
                Script::json(401, labs),
                ModelError::NoCredit,
                true,
            ),
        ];
        for (studio, script, error, free) in cases {
            let kind = match studio {
                Studio::ElevenLabs => "music",
                _ => "picture",
            };
            let order = order(studio, json!({ "kind": kind, "prompt": "A lake" }));
            let (made, sent) = ask(&order, vec![script.clone(), script]);
            assert_eq!(made, Err(Failure { error, free }), "{studio:?}");
            assert_eq!(sent.len(), 1, "{studio:?}");
        }
        let picture = order(
            Studio::OpenAi,
            json!({ "kind": "picture", "prompt": "A lake" }),
        );
        let server = Server::start(Vec::new());
        let made = make(&picture, &server.endpoint(), None, &Cancel::new());
        assert!(made.unwrap_err().free, "nothing goes out without a key");
    }

    #[test]
    fn a_wish_that_cannot_be_is_not_sent() {
        for (studio, value, word) in [
            (
                Studio::Gemini,
                json!({ "kind": "music", "prompt": " " }),
                "prompt",
            ),
            (
                Studio::Gemini,
                json!({ "kind": "music", "prompt": "x", "voice": "Kore" }),
                "voice",
            ),
            (
                Studio::Gemini,
                json!({ "kind": "voice_over", "prompt": "x", "voice": "My boss" }),
                "voice",
            ),
            (
                Studio::Gemini,
                json!({ "kind": "video", "prompt": "x", "seconds": 60 }),
                "seconds",
            ),
            (
                Studio::Gemini,
                json!({ "kind": "video", "prompt": "x", "shape": "1:1" }),
                "16:9 or 9:16",
            ),
            (
                Studio::ElevenLabs,
                json!({ "kind": "voice_over", "prompt": "x", "style": "calm" }),
                "style",
            ),
            (
                Studio::ElevenLabs,
                json!({ "kind": "sound_effect", "prompt": "x".repeat(451) }),
                "450",
            ),
            (
                Studio::OpenAi,
                json!({ "kind": "video", "prompt": "x" }),
                "OpenAI",
            ),
            (
                Studio::Fal,
                json!({ "kind": "picture", "prompt": "x", "model": "minimax/h3-max/text-to-video" }),
                "no model",
            ),
        ] {
            let error = Order::new(studio, wish(value)).unwrap_err();
            assert!(error.contains(word), "{error}");
        }
    }

    /// A picture of these bytes, and all that `task` needs of them.
    fn pictures(task: Task, references: usize) -> Pictures {
        let picture = |name: &str| Picture {
            png: name.as_bytes().to_vec(),
        };
        Pictures {
            base: task.has_picture().then(|| picture("base")),
            mask: task.has_mask().then(|| picture("mask")),
            references: (0..references).map(|_| picture("like this")).collect(),
        }
    }

    fn painting(studio: Studio, task: Task, prompt: &str) -> Order {
        let value =
            json!({ "kind": "picture", "task": task, "prompt": prompt, "size": [900, 600] });
        let mut wish = wish(value);
        wish.references = 1;
        Order::new(studio, wish).unwrap().with(pictures(task, 1))
    }

    fn all_pictures(value: &Value, found: &mut Vec<Vec<u8>>) {
        match value {
            Value::String(text) => {
                let data = text.strip_prefix("data:image/png;base64,").unwrap_or(text);
                let bytes = STANDARD.decode(data).unwrap_or_default();
                if ["base", "mask", "like this"]
                    .iter()
                    .any(|own| own.as_bytes() == bytes)
                {
                    found.push(bytes);
                }
            }
            Value::Array(values) => values.iter().for_each(|own| all_pictures(own, found)),
            Value::Object(values) => values.values().for_each(|own| all_pictures(own, found)),
            _ => {}
        }
    }

    #[test]
    fn a_task_sends_its_pictures_and_no_others() {
        let step = |n: usize| {
            let image = json!({ "type": "image", "data": "iVBORw==" });
            json!({ "status": "completed", "steps": [{ "type": "model_output", "content": vec![image; n] }] })
        };
        for task in Task::ALL {
            let order = painting(Studio::Gemini, task, "A boat");
            let (made, asked) = ask(&order, vec![Script::json(200, &step(3).to_string())]);
            let parts = if task == Task::Split { 2 } else { 0 };
            assert_eq!(made.unwrap().more.len(), parts, "{task:?}");
            let body = asked[0].json();
            let content = body["input"][0]["content"].as_array().unwrap();
            let words = content.last().unwrap()["text"].as_str().unwrap();
            assert_eq!(order.told()["prompt"], words);
            assert!(words.contains("A boat"));
            let mut sent = Vec::new();
            all_pictures(&body, &mut sent);
            assert_eq!(
                sent.len(),
                order.sent() + usize::from(task.has_mask()),
                "{task:?}"
            );
            let role = |at: usize| &content[at]["annotations"][0]["reference_type"];
            assert_eq!(role(0) == "base_image", task.has_mask());
            assert_eq!(role(1) == "mask", task.has_mask());
            let format = &body["response_format"];
            assert_eq!(format["background"] == "transparent", task == Task::Cutout);
            assert_eq!(format["aspect_ratio"], "3:2");

            if !Studio::OpenAi.models()[0].tasks().contains(&task) {
                continue;
            }
            let order = painting(Studio::OpenAi, task, "A boat");
            let png = json!({ "data": [{ "b64_json": "iVBORw==" }] }).to_string();
            let (made, asked) = ask(&order, vec![Script::json(200, &png)]);
            made.unwrap();
            let body = asked[0].json();
            assert!(asked[0].head.starts_with("POST /v1/images/edits "));
            assert_eq!(body["store"], false);
            assert_eq!(body["images"].as_array().unwrap().len(), order.sent());
            assert_eq!(body["mask"].is_object(), task.has_mask());
            assert_eq!(body["size"], "992x672");
            assert_eq!(order.told()["prompt"], body["prompt"]);
        }
    }

    #[test]
    fn an_order_without_its_pictures_is_not_sent() {
        let whole = painting(Studio::Gemini, Task::Fill, "");
        for less in [
            pictures(Task::Change, 1),
            pictures(Task::Fill, 0),
            pictures(Task::New, 1),
        ] {
            let (made, asked) = ask(&whole.clone().with(less), Vec::new());
            assert!(made.unwrap_err().free && asked.is_empty());
        }
    }

    #[test]
    fn what_a_model_cannot_do_is_said_before() {
        for (studio, value, word) in [
            (
                Studio::OpenAi,
                json!({ "task": "enlarge", "size": [9, 9] }),
                "change",
            ),
            (
                Studio::Fal,
                json!({ "task": "fill", "size": [99, 99] }),
                "only do",
            ),
            (
                Studio::Fal,
                json!({ "prompt": "x", "size": [99, 99] }),
                "shape",
            ),
            (
                Studio::Gemini,
                json!({ "task": "change", "size": [99, 99] }),
                "prompt",
            ),
            (Studio::Gemini, json!({ "task": "fill" }), "size"),
            (
                Studio::Gemini,
                json!({ "prompt": "x", "size": [9, 99] }),
                "side",
            ),
            (
                Studio::Gemini,
                json!({ "prompt": "x", "size": [99, 99], "shape": "1:1" }),
                "either",
            ),
            (
                Studio::Gemini,
                json!({ "task": "enlarge", "size": [4000, 4000] }),
                "too large",
            ),
            (
                Studio::Gemini,
                json!({ "kind": "music", "prompt": "x", "task": "fill" }),
                "picture",
            ),
        ] {
            let mut full = json!({ "kind": "picture", "prompt": "" });
            full.as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            let error = Order::new(studio, wish(full)).unwrap_err();
            assert!(error.contains(word), "{error}");
        }
    }

    #[test]
    fn a_larger_picture_and_more_of_them_cost_more() {
        let google = |value: Value| {
            let mut full = json!({ "kind": "picture", "prompt": "x" });
            full.as_object_mut()
                .unwrap()
                .extend(value.as_object().unwrap().clone());
            order(Studio::Gemini, full).cents()
        };
        assert_eq!(google(json!({ "size": [600, 600] })), 4);
        assert_eq!(google(json!({ "size": [2000, 2000] })), 6);
        assert_eq!(
            google(json!({ "task": "enlarge", "size": [2000, 2000] })),
            12
        );
        assert_eq!(google(json!({ "task": "split", "size": [2000, 2000] })), 21);
    }

    #[test]
    fn the_price_is_rather_too_high() {
        let cents = |studio, value| order(studio, value).cents();
        let google = Studio::Gemini;
        assert_eq!(
            cents(google, json!({ "kind": "picture", "prompt": "x" })),
            6
        );
        assert_eq!(
            cents(
                google,
                json!({ "kind": "video", "prompt": "x", "seconds": 10 })
            ),
            71
        );
        // Four minutes at a usual pace; the list says 0.45 cents for ten seconds.
        let speech = json!({ "kind": "voice_over", "prompt": "a".repeat(4_000) });
        assert!((11..=20).contains(&cents(google, speech.clone())));
        assert_eq!(cents(Studio::Fal, speech), 33);
        // A minute that begins counts whole.
        let music = json!({ "kind": "music", "prompt": "x", "seconds": 61 });
        assert_eq!(cents(Studio::Fal, music), 121);
        assert_eq!(
            cents(Studio::Server, json!({ "kind": "picture", "prompt": "x" })),
            0
        );
    }

    #[test]
    fn every_model_can_be_ordered_with_its_first_choices() {
        for studio in Studio::ALL {
            assert_eq!(Studio::from_id(studio.id()), Some(studio));
            for model in studio.models() {
                let mut value = json!({ "kind": model.kind, "prompt": "x" });
                if let Some((least, _)) = model.seconds {
                    value["seconds"] = least.into();
                }
                if !model.id.is_empty() {
                    value["model"] = model.id.into();
                }
                let order = order(studio, value.clone());
                assert_eq!(order.model(), model.id);
                assert_eq!(order.cents() == 0, studio == Studio::Server);
                // The length that is taken when nobody says one is one it can do.
                value.as_object_mut().unwrap().remove("seconds");
                let seconds = self::order(studio, value).seconds();
                let fits = |(least, most)| (least..=most).contains(&seconds);
                assert!(model.seconds.is_none_or(fits), "{}", model.id);
            }
        }
    }
}
