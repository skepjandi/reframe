//! Services that take a while: the request is sent once, then asked about until the file is there.

use std::io::Read as _;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{
    Failure, Kind, MOST, Made, Order, Outcome, Sending, Shape, cents_of, explain, refusal, unsure,
};
use crate::model::file::{File, fetch};
use crate::model::http::{Auth, Call, send_as};
use crate::model::{Cancel, ModelError};

/// Between two questions, longer each time.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 2_000 });
const LONGEST_PAUSE: Duration = Duration::from_secs(10);
/// How long a job may take.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// Questions in a row that nobody answered.
const MAX_BREAKS: u32 = 8;
const MAX_REDIRECTS: usize = 3;
const IDLE: Duration = Duration::from_secs(60);

enum Look {
    Working,
    Done(Value),
}

/// Asks until the job is over. Asking costs nothing, so a broken connection is no reason to stop.
fn follow(cancel: &Cancel, look: impl Fn() -> Result<Look, ModelError>) -> Outcome<Value> {
    let (start, mut pause, mut breaks) = (Instant::now(), PAUSE, 0);
    while start.elapsed() < PATIENCE {
        rest(cancel, pause)?;
        pause = (pause * 3 / 2).min(LONGEST_PAUSE);
        match look() {
            Ok(Look::Done(answer)) => return Ok(answer),
            Ok(Look::Working) => breaks = 0,
            Err(error) if is_brief(&error) && breaks < MAX_BREAKS => breaks += 1,
            Err(error) => return Err(unsure(error)),
        }
    }
    Err(unsure(ModelError::Interrupted))
}

fn is_brief(error: &ModelError) -> bool {
    error.is_temporary() || matches!(error, ModelError::Interrupted | ModelError::Protocol(_))
}

fn rest(cancel: &Cancel, time: Duration) -> Outcome<()> {
    let until = Instant::now() + time;
    loop {
        if cancel.is_cancelled() {
            return Err(unsure(ModelError::Cancelled));
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
}

/// A name a service gave its job, to put into an address.
fn job_id(id: &Value) -> Outcome<&str> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    let id = id
        .as_str()
        .filter(|id| !id.is_empty() && id.bytes().all(plain));
    id.ok_or(unsure(ModelError::Protocol("the job has no name")))
}

/// Videos of OpenRouter.
pub(super) fn open_router(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let body = json!({
        "model": order.model(),
        "prompt": order.wish.prompt,
        "duration": order.seconds(),
        "resolution": "720p",
        "aspect_ratio": order.shape().id(),
    });
    // The service makes the same request once, whatever happens on the way.
    let once = random_name();
    let headers = [("idempotency-key", once.as_str())];
    let job = sending.post("/videos", sending.bearer(), &headers, &body)?;
    let job = { job }.json().map_err(unsure)?;
    let path = format!("/videos/{}", job_id(&job["id"])?);
    let answer = follow(sending.cancel, || {
        let answer = sending.get(&path, sending.bearer())?.json()?;
        match answer["status"].as_str() {
            Some("pending" | "in_progress") => Ok(Look::Working),
            Some("completed") => Ok(Look::Done(answer)),
            Some("cancelled" | "expired") => Err(ModelError::Interrupted),
            Some("failed") => Err(why(&answer["error"])),
            _ => Err(ModelError::Protocol("the job has no state")),
        }
    })?;
    // Its own address, so the key may go there.
    let file = sending.get(&format!("{path}/content?index=0"), sending.bearer());
    let bytes = file
        .and_then(|file| file.up_to(MOST).bytes())
        .map_err(unsure)?;
    Ok(Made {
        bytes,
        more: Vec::new(),
        cents: cents_of(&answer["usage"]["cost"]),
    })
}

fn why(error: &Value) -> ModelError {
    let words = [error, &error["code"], &error["type"]];
    let known = words.iter().find_map(|word| refusal(word.as_str()?));
    known.unwrap_or(ModelError::Refused)
}

fn random_name() -> String {
    let mut bytes = [0; 16];
    // Without random numbers the time will do: only the same request must not have the same name.
    if getrandom::fill(&mut bytes).is_err() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        bytes = now.map_or(0, |now| now.as_nanos()).to_le_bytes();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn fal_body(order: &Order) -> Value {
    let prompt = &order.words();
    match order.wish.kind {
        Kind::Picture => {
            let (width, height) = match order.shape() {
                Shape::Wide => (1280, 720),
                Shape::Tall => (720, 1280),
                Shape::Square => (1000, 1000),
            };
            json!({ "prompt": prompt, "image_size": { "width": width, "height": height } })
        }
        Kind::VoiceOver => json!({ "text": prompt, "voice": order.voice() }),
        Kind::Music => json!({ "prompt": prompt, "music_length_ms": order.seconds() * 1000 }),
        Kind::SoundEffect => json!({ "text": prompt, "duration_seconds": order.seconds() }),
        Kind::Video => json!({
            "prompt": prompt,
            "duration": order.seconds(),
            "resolution": "768P",
            "aspect_ratio": order.shape().id(),
        }),
    }
}

/// The queue of fal.
pub(super) fn fal(sending: &Sending<'_>) -> Outcome<Made> {
    let order = sending.order;
    let auth = || sending.key().map(|key| Auth::Word("Key", key));
    let headers = [
        // The words are not kept, nothing is tried again, and the file is deleted after an hour.
        ("x-fal-store-io", "0"),
        ("x-fal-no-retry", "1"),
        (
            "x-fal-object-lifecycle-preference",
            r#"{"expiration_duration_seconds":3600}"#,
        ),
    ];
    let path = format!("/{}", order.model());
    let job = sending.post(&path, auth()?, &headers, &fal_body(order))?;
    let job = { job }.json().map_err(unsure)?;
    let place = |name: &str| {
        let address = job[name].as_str();
        let path = address.and_then(|address| sending.endpoint.path_of(address));
        path.ok_or(unsure(ModelError::Address("the job is somewhere else")))
    };
    let (status, answer, stop) = (
        place("status_url")?,
        place("response_url")?,
        place("cancel_url")?,
    );
    let auth = auth()?;
    let done = follow(sending.cancel, || {
        let state = sending.get(status, auth.clone())?.json()?;
        match state["status"].as_str() {
            Some("IN_QUEUE" | "IN_PROGRESS") => Ok(Look::Working),
            // That is also the word for one that failed.
            Some("COMPLETED") if state["error"].is_null() => Ok(Look::Done(state)),
            Some("COMPLETED") => Err(why(&state["error_type"])),
            _ => Err(ModelError::Protocol("the job has no state")),
        }
    });
    if done == Err(unsure(ModelError::Cancelled)) {
        let call = Call {
            endpoint: sending.endpoint,
            path: stop,
            auth: auth.clone(),
            headers: &[],
            body: None,
        };
        // What it answers changes nothing: the job may be done already.
        let _ = send_as("PUT", call, &Cancel::new(), explain, IDLE);
    }
    done?;
    let made = sending.get(answer, auth).and_then(|mut made| made.json());
    let made = made.map_err(unsure)?;
    let file = match order.wish.kind {
        Kind::Picture => &made["images"][0]["url"],
        Kind::Video => &made["video"]["url"],
        _ => &made["audio"]["url"],
    };
    let file = file.as_str().ok_or(unsure(ModelError::Empty))?;
    download(sending, file, &["fal.media"]).map(Made::without_price)
}

/// Fetches a file from one of `hosts`, without the key: whoever knows the address can have it.
fn download(sending: &Sending<'_>, address: &str, hosts: &[&str]) -> Outcome<Vec<u8>> {
    let mut address = address.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        // The service itself is a fine place too.
        let own = sending.endpoint.path_of(&address).is_some();
        if !own && !is_on(&address, hosts) {
            return Err(unsure(ModelError::Address("the file is somewhere else")));
        }
        let encrypted = !own || sending.endpoint.is_encrypted();
        let found = fetch(&address, 0, encrypted).map_err(|_| unsure(ModelError::Network))?;
        match found {
            File::Moved(to) => address = to,
            File::Body { reader, .. } => return read(reader, sending.cancel),
        }
    }
    Err(unsure(ModelError::Address("the file moves on and on")))
}

fn is_on(address: &str, hosts: &[&str]) -> bool {
    let rest = address.strip_prefix("https://").unwrap_or_default();
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let ends = |known: &&str| {
        let before = host.strip_suffix(*known);
        before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
    };
    !host.contains(['@', ':', '\\']) && hosts.iter().any(ends)
}

fn read(reader: Box<dyn std::io::Read + Send>, cancel: &Cancel) -> Outcome<Vec<u8>> {
    let (mut reader, mut bytes) = (reader.take(MOST + 1), Vec::new());
    let mut chunk = vec![0; 1 << 16];
    loop {
        if cancel.is_cancelled() {
            return Err(unsure(ModelError::Cancelled));
        }
        match reader.read(&mut chunk) {
            Ok(0) if bytes.is_empty() => return Err(unsure(ModelError::Empty)),
            Ok(0) => return Ok(bytes),
            Ok(count) => bytes.extend_from_slice(&chunk[..count]),
            Err(_) => return Err(unsure(ModelError::Interrupted)),
        }
        if bytes.len() as u64 > MOST {
            return Err(Failure {
                error: ModelError::TooLarge("the file"),
                free: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ask_server, order};
    use super::super::{Studio, make};
    use super::*;
    use crate::model::ApiKey;
    use crate::model::testing::{Received, Script, Server};

    fn json(value: &Value) -> Script {
        Script::json(200, &value.to_string())
    }

    fn queue(base: &str) -> Script {
        let place = |end: &str| format!("{base}/minimax/requests/7{end}");
        json(
            &json!({ "status": "IN_QUEUE", "request_id": "7", "status_url": place("/status"),
            "response_url": place(""), "cancel_url": place("/cancel") }),
        )
    }

    fn state(state: &str) -> Script {
        json(&json!({ "status": state }))
    }

    fn film(studio: Studio) -> Order {
        order(
            studio,
            json!({ "kind": "video", "prompt": "A lake", "seconds": 4 }),
        )
    }

    fn posts(asked: &[Received]) -> usize {
        asked
            .iter()
            .filter(|asked| asked.head.starts_with("POST"))
            .count()
    }

    #[test]
    fn a_job_of_fal_is_followed_to_its_file() {
        let server = Server::start_with(|base| {
            let file = format!("{base}/files/film.mp4");
            vec![
                queue(base),
                state("IN_QUEUE"),
                // A break on the way is no reason to begin again.
                Script::json(502, "{}"),
                state("COMPLETED"),
                json(&json!({ "video": { "url": file } })),
                Script::bytes("video/mp4", b"film"),
            ]
        });
        let (made, asked) = ask_server(&film(Studio::Fal), &server);
        assert_eq!(made.unwrap().bytes, b"film");
        assert_eq!((asked.len(), posts(&asked)), (6, 1));
        assert!(
            asked[0]
                .head
                .starts_with("POST /v1/minimax/h3-max/text-to-video ")
        );
        assert_eq!(asked[0].header("authorization"), Some("Key secret-key"));
        assert_eq!(asked[0].header("x-fal-store-io"), Some("0"));
        assert_eq!(asked[0].json()["duration"], 4);
        assert_eq!(
            asked[5].header("authorization"),
            None,
            "the key went to the file"
        );
    }

    #[test]
    fn a_job_that_failed_is_not_made_twice_and_not_called_free() {
        let failed = json!({ "status": "COMPLETED", "error": "no",
            "error_type": "content_policy_violation" });
        let server = Server::start_with(|base| vec![queue(base), json(&failed)]);
        let (made, asked) = ask_server(&film(Studio::Fal), &server);
        assert_eq!(made.unwrap_err(), unsure(ModelError::Refused));
        assert_eq!(posts(&asked), 1);
    }

    #[test]
    fn addresses_somewhere_else_are_not_followed() {
        let elsewhere = json!({ "status_url": "https://evil.example/status",
            "response_url": "https://evil.example/", "cancel_url": "https://evil.example/" });
        let server = Server::start(vec![json(&elsewhere)]);
        let (made, asked) = ask_server(&film(Studio::Fal), &server);
        assert!(matches!(made.unwrap_err().error, ModelError::Address(_)));
        assert_eq!(asked.len(), 1);

        for good in [
            "https://v3b.fal.media/files/a.mp4",
            "https://fal.media/x?y=1",
        ] {
            assert!(is_on(good, &["fal.media"]), "{good}");
        }
        for bad in [
            "http://v3.fal.media/a",
            "https://evilfal.media/a",
            "https://fal.media.evil.example/a",
            "https://evil.example/fal.media",
            "https://fal.media@evil.example/",
            "https://evil.example?.fal.media",
            "https://evil.example\\.fal.media",
            "file:///fal.media",
        ] {
            assert!(!is_on(bad, &["fal.media"]), "{bad}");
        }
    }

    #[test]
    fn stopping_tells_fal_and_ends_at_once() {
        let server = Server::start_with(|base| {
            let working = std::iter::repeat_n(state("IN_PROGRESS"), 2_000);
            [queue(base)].into_iter().chain(working).collect()
        });
        let cancel = Cancel::new();
        let theirs = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            theirs.cancel();
        });
        let key = ApiKey::new("secret-key").unwrap();
        let start = Instant::now();
        let made = make(&film(Studio::Fal), &server.endpoint(), Some(&key), &cancel);
        assert_eq!(made.unwrap_err(), unsure(ModelError::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(5));
        let asked = server.requests();
        let last = &asked[asked.len() - 1].head;
        assert!(
            last.starts_with("PUT /v1/minimax/requests/7/cancel "),
            "{last}"
        );
    }

    #[test]
    fn a_video_of_openrouter_is_fetched_from_openrouter() {
        let server = Server::start(vec![
            Script::json(202, r#"{"id":"gen-vid-1","status":"pending"}"#),
            json(&json!({ "status": "in_progress" })),
            json(&json!({ "status": "completed", "usage": { "cost": 0.278 },
                "unsigned_urls": ["https://evil.example/film.mp4"] })),
            Script::bytes("video/mp4", b"film"),
        ]);
        let (made, asked) = ask_server(&film(Studio::OpenRouter), &server);
        let made = made.unwrap();
        assert_eq!(
            (made.bytes.as_slice(), made.cents),
            (&b"film"[..], Some(28))
        );
        assert_eq!(posts(&asked), 1);
        assert_eq!(asked[0].header("idempotency-key").unwrap().len(), 32);
        assert!(
            asked[3]
                .head
                .starts_with("GET /v1/videos/gen-vid-1/content?index=0 ")
        );
        assert_eq!(asked[3].header("authorization"), Some("Bearer secret-key"));

        let server = Server::start(vec![Script::json(202, r#"{"id":"../keys"}"#)]);
        let (made, asked) = ask_server(&film(Studio::OpenRouter), &server);
        assert!(made.is_err() && asked.len() == 1);
    }
}
