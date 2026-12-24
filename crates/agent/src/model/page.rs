//! One text from an address the user pasted, such as a skill. No key goes with it.

use serde_json::Value;

use super::http::{Auth, Call, Source, send};
use super::{Cancel, Endpoint, ModelError, Result};

/// Loads a text of at most `most` bytes over HTTPS. A page of a file on GitHub is read as the file.
///
/// # Errors
/// [`ModelError::Address`] when the address is not HTTPS or leads elsewhere, and what else can
/// happen on the way.
pub fn fetch_text(address: &str, most: usize, cancel: &Cancel) -> Result<String> {
    let endpoint = Endpoint::parse(&plain_file(address.trim()))?;
    if !endpoint.is_encrypted() {
        return Err(ModelError::Address("it must start with https"));
    }
    fetch(&endpoint, most, cancel)
}

fn fetch(endpoint: &Endpoint, most: usize, cancel: &Cancel) -> Result<String> {
    let call = Call {
        endpoint,
        path: "",
        auth: Auth::None,
        headers: &[("accept", "text/markdown, text/plain")],
        body: None,
    };
    let unknown = |status: u16, _: &Value| match status {
        404 | 410 => Some(ModelError::Address("nothing is there")),
        _ => Some(ModelError::Address("the server does not hand it out")),
    };
    let mut reply = send(call, cancel, unknown)?;
    let mut bytes = Vec::new();
    let mut chunk = [0; 16 * 1024];
    loop {
        match reply.read(&mut chunk)? {
            0 => break,
            n if bytes.len() + n > most => return Err(ModelError::TooLarge("the text")),
            n => bytes.extend_from_slice(&chunk[..n]),
        }
    }
    String::from_utf8(bytes).map_err(|_| ModelError::Protocol("it is not text"))
}

/// `github.com/o/r/blob/main/SKILL.md` shows a page around the file; this is where the file is.
fn plain_file(address: &str) -> String {
    let inside = address.strip_prefix("https://github.com/");
    let parts = inside.and_then(|inside| inside.split_once("/blob/"));
    match parts {
        Some((repository, file)) if repository.split('/').count() == 2 => {
            format!("https://raw.githubusercontent.com/{repository}/{file}")
        }
        _ => address.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Script, Server};
    use super::*;

    #[test]
    fn a_text_is_loaded_without_a_key_and_only_so_much() {
        let server = Server::start(vec![
            Script::json(200, "---\nname: a"),
            Script::json(200, &"x".repeat(101)),
            Script::json(404, "SECRET"),
            Script::json(302, "").header("location: http://127.0.0.1:1/other"),
        ]);
        let (endpoint, cancel) = (server.endpoint(), Cancel::new());
        let next = || fetch(&endpoint, 100, &cancel);
        assert_eq!(next().unwrap(), "---\nname: a");
        assert_eq!(next(), Err(ModelError::TooLarge("the text")));
        assert_eq!(next(), Err(ModelError::Address("nothing is there")));
        assert!(matches!(next(), Err(ModelError::Address(_))));
        let head = server.requests()[0].head.to_lowercase();
        assert!(head.starts_with("get /v1 http/1.1") && !head.contains("authorization"));
    }

    #[test]
    fn only_encrypted_addresses_are_taken() {
        for address in [
            "http://127.0.0.1:9/a",
            "http://example.com/a",
            "file:///etc/passwd",
            "a",
        ] {
            let result = fetch_text(address, 10, &Cancel::new());
            assert!(matches!(result, Err(ModelError::Address(_))), "{address}");
        }
        assert_eq!(
            plain_file("https://github.com/o/r/blob/main/skills/a/SKILL.md"),
            "https://raw.githubusercontent.com/o/r/main/skills/a/SKILL.md"
        );
        let other = "https://github.com/o/r/tree/main";
        assert_eq!(plain_file(other), other);
    }
}
