//! Google's Interactions API. Nothing is kept there (`store: false`), so a result that got lost
//! cannot be fetched later.

use serde_json::{Value, json};

use super::{Kind, Made, Order, Outcome, Picture, Sending, Task, base64, refusal, unsure};
use crate::model::ModelError;
use crate::model::http::Auth;

/// Of a picture that was taken apart, beside the first.
const MOST_PARTS: usize = 7;

fn block(kind: Kind) -> &'static str {
    match kind {
        Kind::VoiceOver | Kind::Music | Kind::SoundEffect => "audio",
        Kind::Picture => "image",
        Kind::Video => "video",
    }
}

/// `role` is for a picture with a mask: Google then keeps what is black in it.
fn image(picture: &Picture, role: Option<&str>) -> Value {
    let mut image = json!({ "type": "image", "mime_type": "image/png", "data": picture.base64() });
    if let Some(role) = role {
        image["annotations"] = json!([{ "type": "image_metadata", "reference_type": role }]);
    }
    image
}

fn body(order: &Order) -> Value {
    let mut text = json!({ "type": "text", "text": order.words() });
    let mut content = Vec::new();
    let mut format = json!({ "type": block(order.wish.kind) });
    let mut body = json!({ "model": order.model(), "store": false });
    match order.wish.kind {
        Kind::VoiceOver => {
            if let Some(style) = &order.wish.style {
                text["annotations"] = json!([{ "type": "speech_metadata", "style": style }]);
            }
            body["generation_config"] = json!({ "speech_config": [{ "voice": order.voice() }] });
        }
        Kind::Picture => {
            let (shape, tier) = match order.canvas() {
                Some(canvas) => (canvas.shape, canvas.tier.id()),
                None => (order.shape().id(), "2K"),
            };
            format["aspect_ratio"] = shape.into();
            format["image_size"] = tier.into();
            let task = order.wish.task;
            if task != Task::New {
                format["mime_type"] = "image/png".into();
            }
            if order.is_see_through() {
                format["background"] = "transparent".into();
            }
            if task == Task::Split {
                body["generation_config"] = json!({ "thinking_level": "high" });
            }
            let pictures = &order.pictures;
            let base = pictures.mask.as_ref().map(|_| "base_image");
            content.extend(pictures.base.iter().map(|own| image(own, base)));
            content.extend(pictures.mask.iter().map(|own| image(own, Some("mask"))));
            content.extend(pictures.references.iter().map(|own| image(own, None)));
        }
        Kind::Video => {
            format["aspect_ratio"] = order.shape().id().into();
            // Larger ones would have to be stored there.
            format["resolution"] = "720p".into();
            format["duration"] = format!("{}s", order.seconds()).into();
        }
        Kind::Music | Kind::SoundEffect => {}
    }
    content.push(text);
    body["input"] = json!([{ "type": "user_input", "content": content }]);
    body["response_format"] = format;
    body
}

pub(super) fn make(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let auth = Auth::Header("x-goog-api-key", sending.key()?);
    let headers = [("api-revision", "2026-05-20")];
    let answer = sending.post("/interactions", auth, &headers, &body(order))?;
    let answer = answer.up_to(super::MOST).json().map_err(unsure)?;
    if answer["status"]
        .as_str()
        .is_some_and(|status| status != "completed")
    {
        let code = answer["errors"][0]["code"].as_str().unwrap_or_default();
        // It may have cost the words that were read.
        return Err(unsure(refusal(code).unwrap_or(ModelError::Interrupted)));
    }
    let steps = answer["steps"].as_array();
    let steps = steps.ok_or(unsure(ModelError::Protocol("it has no steps")))?;
    let outputs = steps.iter().filter(|step| step["type"] == "model_output");
    let blocks = outputs
        .filter_map(|step| step["content"].as_array())
        .flatten();
    let mut files = blocks
        .filter(|found| found["type"] == block(order.wish.kind))
        .filter_map(|found| found["data"].as_str());
    if order.wish.task != Task::Split {
        return base64(files.next_back()).map(Made::without_price);
    }
    let mut made = Made::without_price(base64(files.next())?);
    for file in files.take(MOST_PARTS) {
        made.more.push(base64(Some(file))?);
    }
    Ok(made)
}
