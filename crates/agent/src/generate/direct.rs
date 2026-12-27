//! Services that answer with the file: OpenRouter, OpenAI, ElevenLabs and the user's own server.

use ::base64::Engine as _;
use ::base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::catalogue::eleven_id;
use super::{Kind, Made, Outcome, Picture, Sending, Shape, base64, cents_of, refusal, unsure};
use crate::model::ModelError;
use crate::model::http::Auth;
use crate::model::sse::Events;

fn size(shape: Shape) -> &'static str {
    match shape {
        Shape::Wide => "1536x864",
        Shape::Tall => "864x1536",
        Shape::Square => "1024x1024",
    }
}

fn picture(sending: &Sending<'_>, path: &str, body: &Value) -> Outcome<Made> {
    let answer = sending.post(path, sending.bearer(), &[], body)?;
    let answer = answer.up_to(super::MOST).json().map_err(unsure)?;
    let made = base64(answer["data"][0]["b64_json"].as_str())?;
    Ok(Made {
        bytes: made,
        more: Vec::new(),
        cents: cents_of(&answer["usage"]["cost"]),
    })
}

fn sound(sending: &Sending<'_>, path: &str, auth: Auth<'_>, body: &Value) -> Outcome<Made> {
    let answer = sending.post(path, auth, &[], body)?;
    let bytes = answer.up_to(super::MOST).bytes().map_err(unsure)?;
    match bytes.is_empty() {
        true => Err(unsure(ModelError::Empty)),
        false => Ok(Made::without_price(bytes)),
    }
}

pub(super) fn open_ai(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let size = match order.canvas() {
        Some(canvas) => format!("{}x{}", canvas.width, canvas.height),
        None => size(order.shape()).to_owned(),
    };
    let mut body = json!({
        "model": order.model(),
        "prompt": order.words(),
        "n": 1,
        "size": size,
        "quality": "medium",
        "output_format": "png",
    });
    if order.is_see_through() {
        body["background"] = "transparent".into();
    }
    let address = |own: &Picture| json!({ "image_url": own.address() });
    let pictures = &order.pictures;
    let sent = pictures.base.iter().chain(&pictures.references);
    let sent: Vec<_> = sent.map(address).collect();
    if sent.is_empty() {
        return picture(sending, "/images/generations", &body);
    }
    body["images"] = sent.into();
    // It would keep them for later changes.
    body["store"] = false.into();
    if let Some(mask) = &pictures.mask {
        body["mask"] = address(mask);
    }
    picture(sending, "/images/edits", &body)
}

/// What servers on one's own computer have in common.
pub(super) fn server(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let mut body = match order.wish.kind {
        Kind::Picture => json!({
            "prompt": order.words(),
            "n": 1,
            "size": match order.shape() {
                Shape::Wide => "1344x768",
                Shape::Tall => "768x1344",
                Shape::Square => "1024x1024",
            },
            "response_format": "b64_json",
        }),
        // Not every server can do anything but WAV.
        _ => json!({ "input": order.wish.prompt, "response_format": "wav" }),
    };
    if !order.model().is_empty() {
        body["model"] = order.model().into();
    }
    if let Some(voice) = &order.wish.voice {
        body["voice"] = voice.as_str().into();
    }
    match order.wish.kind {
        Kind::Picture => picture(sending, "/images/generations", &body),
        _ => sound(sending, "/audio/speech", sending.bearer(), &body),
    }
}

pub(super) fn eleven_labs(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let (model, prompt) = (order.model(), &order.wish.prompt);
    let (path, body) = match order.wish.kind {
        Kind::Music => (
            "/v1/music".to_owned(),
            json!({ "prompt": prompt, "music_length_ms": order.seconds() * 1000, "model_id": model }),
        ),
        Kind::SoundEffect => (
            "/v1/sound-generation".to_owned(),
            json!({ "text": prompt, "duration_seconds": order.seconds(), "model_id": model }),
        ),
        _ => {
            let voice = eleven_id(order.voice()).unwrap_or_default();
            let path = format!("/v1/text-to-speech/{voice}?output_format=mp3_44100_128");
            (path, json!({ "text": prompt, "model_id": model }))
        }
    };
    let auth = Auth::Header("xi-api-key", sending.key()?);
    sound(sending, &path, auth, &body)
}

/// Everything but videos, which are jobs.
pub(super) fn open_router(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let (model, prompt) = (order.model(), &order.words());
    match order.wish.kind {
        Kind::Picture => {
            let shape = order.shape().id();
            let body = json!({ "model": model, "prompt": prompt, "aspect_ratio": shape, "resolution": "2K" });
            picture(sending, "/images", &body)
        }
        Kind::Music => music(sending),
        kind => {
            let mut body = json!({ "model": model, "input": prompt, "response_format": "mp3" });
            if kind == Kind::VoiceOver {
                body["voice"] = order.voice().to_ascii_lowercase().into();
            }
            sound(sending, "/audio/speech", sending.bearer(), &body)
        }
    }
}

/// Comes in pieces of a chat.
fn music(sending: &Sending<'_>) -> Outcome<Made> {
    let body = json!({
        "model": sending.order.model(),
        "modalities": ["audio", "text"],
        "stream": true,
        "messages": [{ "role": "user", "content": sending.order.wish.prompt }],
    });
    let answer = sending.post("/chat/completions", sending.bearer(), &[], &body)?;
    let mut events = Events::new(answer.up_to(super::MOST));
    let mut made = Made::without_price(Vec::new());
    while let Some(event) = events.next().map_err(unsure)? {
        if event.data == "[DONE]" {
            break;
        }
        let not_json = |_| unsure(ModelError::Protocol("it is not JSON"));
        let part: Value = serde_json::from_str(&event.data).map_err(not_json)?;
        if let Some(error) = part.get("error") {
            let code = error["code"].as_str().unwrap_or_default();
            return Err(unsure(refusal(code).unwrap_or(ModelError::Interrupted)));
        }
        if let Some(data) = part["choices"][0]["delta"]["audio"]["data"].as_str() {
            // Each piece is encoded by itself.
            let piece = STANDARD.decode(data);
            let not_base64 = |_| unsure(ModelError::Protocol("the file is not base64"));
            made.bytes.extend(piece.map_err(not_base64)?);
        }
        made.cents = cents_of(&part["usage"]["cost"]).or(made.cents);
    }
    match made.bytes.is_empty() {
        true => Err(unsure(ModelError::Empty)),
        false => Ok(made),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ask, order};
    use super::super::{Failure, Studio};
    use super::*;
    use crate::model::testing::Script;

    #[test]
    fn what_is_shown_is_what_is_sent() {
        let png = json!({ "data": [{ "b64_json": "iVBORw==" }], "usage": { "cost": 0.041 } });
        let png = || Script::json(200, &png.to_string());
        let mp3 = || Script::bytes("audio/mpeg", b"ID3\xff");
        for (studio, wish, script, path, sent) in [
            (
                Studio::OpenAi,
                json!({ "kind": "picture", "prompt": "A lake", "shape": "9:16" }),
                png(),
                "/v1/images/generations",
                json!({ "prompt": "A lake", "size": "864x1536", "model": "gpt-image-2.6-flare" }),
            ),
            (
                Studio::OpenRouter,
                json!({ "kind": "picture", "prompt": "A lake", "shape": "1:1" }),
                png(),
                "/v1/images",
                json!({ "prompt": "A lake", "aspect_ratio": "1:1" }),
            ),
            (
                Studio::OpenRouter,
                json!({ "kind": "voice_over", "prompt": "Hi", "voice": "Alice" }),
                mp3(),
                "/v1/audio/speech",
                json!({ "input": "Hi", "voice": "alice", "model": "elevenlabs/eleven-v4" }),
            ),
            (
                Studio::ElevenLabs,
                json!({ "kind": "voice_over", "prompt": "Hi", "voice": "Sarah" }),
                mp3(),
                "/v1/v1/text-to-speech/EXAVITQu4vr4xnSDxMaL?output_format=mp3_44100_128",
                json!({ "text": "Hi", "model_id": "eleven_v4" }),
            ),
            (
                Studio::ElevenLabs,
                json!({ "kind": "music", "prompt": "Calm piano", "seconds": 20 }),
                mp3(),
                "/v1/v1/music",
                json!({ "prompt": "Calm piano", "music_length_ms": 20_000, "model_id": "music_v2_5" }),
            ),
            (
                Studio::ElevenLabs,
                json!({ "kind": "sound_effect", "prompt": "Rain", "seconds": 4 }),
                mp3(),
                "/v1/v1/sound-generation",
                json!({ "text": "Rain", "duration_seconds": 4 }),
            ),
            (
                Studio::Server,
                json!({ "kind": "voice_over", "prompt": "Hi", "voice": "af_sky", "model": "kokoro" }),
                Script::bytes("audio/wav", b"RIFF"),
                "/v1/audio/speech",
                json!({ "input": "Hi", "voice": "af_sky", "model": "kokoro", "response_format": "wav" }),
            ),
        ] {
            let order = order(studio, wish);
            let told = order.told();
            let (made, asked) = ask(&order, vec![script]);
            assert!(!made.unwrap().bytes.is_empty());
            assert_eq!(asked.len(), 1);
            assert!(
                asked[0].head.starts_with(&format!("POST {path} ")),
                "{}",
                asked[0].head
            );
            let body = asked[0].json();
            for (name, value) in sent.as_object().unwrap() {
                assert_eq!(&body[name], value, "{studio:?} {name}");
            }
            let words = ["prompt", "input", "text"].map(|name| body[name].clone());
            assert!(words.contains(&told["prompt"]), "{told}");
        }
    }

    #[test]
    fn the_service_says_what_it_cost() {
        let answer = r#"{"data":[{"b64_json":"iVBORw=="}],"usage":{"cost":0.0412}}"#;
        let order = order(
            Studio::OpenRouter,
            json!({ "kind": "picture", "prompt": "x" }),
        );
        let (made, _) = ask(&order, vec![Script::json(200, answer)]);
        assert_eq!(made.unwrap().cents, Some(5));
    }

    #[test]
    fn music_comes_in_pieces() {
        let piece = |data: &str| json!({ "choices": [{ "delta": { "audio": { "data": data } } }] });
        let last = json!({ "choices": [], "usage": { "cost": 0.1 } });
        // Two pieces with an end of their own, which cannot be put together before they are decoded.
        let events = [
            piece("SUQ=").to_string(),
            piece("Mw==").to_string(),
            last.to_string(),
        ];
        let events: Vec<&str> = events
            .iter()
            .map(String::as_str)
            .chain(["[DONE]"])
            .collect();
        let order = order(
            Studio::OpenRouter,
            json!({ "kind": "music", "prompt": "Calm" }),
        );
        let (made, _) = ask(&order, vec![Script::events_in_pieces(&events, 7)]);
        let made = made.unwrap();
        assert_eq!((made.bytes.as_slice(), made.cents), (&b"ID3"[..], Some(10)));

        let error = r#"{"error":{"code":"content_policy_violation","message":"no"}}"#;
        let (made, _) = ask(&order, vec![Script::events_in_pieces(&[error], 99)]);
        let refused = Failure {
            error: ModelError::Refused,
            free: false,
        };
        assert_eq!(made.unwrap_err(), refused);
    }
}
