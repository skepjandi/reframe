//! Getting a key from OpenRouter without copying one: the user agrees in their browser, and the
//! browser comes back to a port on this computer with a code (OAuth with PKCE).

use serde_json::json;
use zeroize::Zeroizing;

use crate::loopback::{Loopback, challenge, random};
use crate::model::http::{Auth, Call, send};
use crate::model::{Cancel, Endpoint, ModelError, Result};

const PAGE: &str = "https://openrouter.ai/auth";
const API: &str = "https://openrouter.ai/api/v1";

/// A sign-in that waits for the browser.
pub struct SignIn {
    back: Loopback,
    verifier: Zeroizing<String>,
    /// Comes back with the code, so that no other page can slip in one of its own.
    state: String,
    api: Endpoint,
}

impl SignIn {
    pub fn start() -> Result<SignIn> {
        SignIn::with(Endpoint::parse(API)?)
    }

    fn with(api: Endpoint) -> Result<SignIn> {
        Ok(SignIn {
            back: Loopback::open()?,
            verifier: Zeroizing::new(random()?),
            state: random()?,
            api,
        })
    }

    /// The page for the user's browser.
    pub fn url(&self) -> String {
        let back = format!(
            "http%3A%2F%2Flocalhost%3A{}%2F{}",
            self.back.port(),
            self.state
        );
        let challenge = challenge(&self.verifier);
        format!("{PAGE}?callback_url={back}&code_challenge={challenge}&code_challenge_method=S256")
    }

    /// Waits for the browser and fetches the key. Blocks.
    pub fn finish(self, cancel: &Cancel) -> Result<Zeroizing<String>> {
        let code = self.back.wait(cancel, |target| self.code(target))?;
        let body = json!({
            "code": code,
            "code_verifier": self.verifier.as_str(),
            "code_challenge_method": "S256",
        });
        let call = Call {
            endpoint: &self.api,
            path: "/auth/keys",
            auth: Auth::None,
            headers: &[],
            body: Some(body.to_string().into_bytes()),
        };
        let mut answer = send(call, cancel, |_, _| None)?.json()?;
        match answer["key"].take() {
            serde_json::Value::String(key) => Ok(Zeroizing::new(key)),
            _ => Err(ModelError::Protocol("no key in the answer")),
        }
    }

    /// The code of a visit that carries our own state.
    fn code(&self, target: &str) -> Option<String> {
        let code = target
            .strip_prefix('/')?
            .strip_prefix(self.state.as_str())?
            .strip_prefix('?')?
            .split('&')
            .find_map(|pair| pair.strip_prefix("code="))?;
        let letters = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
        ((1..=1024).contains(&code.len()) && code.bytes().all(letters)).then(|| code.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loopback::browse;
    use crate::model::testing::{Script, Server};

    #[test]
    fn the_browser_brings_the_code_and_the_code_a_key() {
        let server = Server::start(vec![Script::json(200, r#"{"key":"sk-or-new"}"#)]);
        let signin = SignIn::with(server.endpoint()).unwrap();
        let url = signin.url();
        assert!(
            url.starts_with("https://openrouter.ai/auth?callback_url=http%3A%2F%2Flocalhost%3A")
        );
        assert!(
            !url.contains(signin.verifier.as_str()),
            "the secret stays here"
        );
        let port = signin.back.port();
        let state = signin.state.clone();
        let verifier = signin.verifier.to_string();
        let waiting = std::thread::spawn(move || signin.finish(&Cancel::new()));
        // Another page that found the port learns nothing and changes nothing.
        for wrong in ["/?code=evil", "/favicon.ico", "/x?code=evil"] {
            assert!(browse(port, wrong).starts_with("HTTP/1.1 404"));
        }
        assert!(browse(port, &format!("/{state}?code=good")).contains("go back to reframe"));
        assert_eq!(waiting.join().unwrap().unwrap().as_str(), "sk-or-new");
        let asked = server.requests().remove(0);
        assert!(asked.body.contains("good") && asked.body.contains(&verifier));
    }

    #[test]
    fn it_can_be_given_up() {
        let signin = SignIn::start().unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(signin.finish(&cancel).err(), Some(ModelError::Cancelled));
    }
}
