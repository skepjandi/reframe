//! Sign in with ChatGPT for open-source programs: the user agrees in their browser, and requests
//! are paid by their ChatGPT plan instead of an API key (OAuth with PKCE).
//! <https://developers.openai.com/siwc/token-sharing-open-source>
//!
//! Nothing is kept here; whoever calls this puts an [`Account`] in the system's key store.

use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use crate::loopback::{Loopback, challenge, random};
use crate::model::http::{Auth, Call, send};
use crate::model::{Cancel, Endpoint, ModelError, OPENAI_ENDPOINT, Result};

const ISSUER: &str = "https://auth.openai.com";
/// The client that registers a new one for this installation, under [`AGENT_NAME`].
const REGISTRATION: &str = "dynamic_agent_client";
const AGENT_NAME: &str = "reframe";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const CALLBACK: &str = "/auth/callback";
/// A token is renewed this long before it ends.
const EARLY: u64 = 60;

/// A signed-in account. It holds tokens, so it has no `Debug`.
#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    /// The client OpenAI registered for this account on this computer.
    pub client_id: String,
    pub subject: String,
    pub email: Option<String>,
    pub access_token: String,
    pub refresh_token: String,
    /// When the access token ends, in seconds since 1970.
    pub expires_at: u64,
}

impl Account {
    /// Whether the access token can still be used for a request that starts now.
    pub fn is_fresh(&self) -> bool {
        self.expires_at > now() + EARLY
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

/// The client an account already has, to sign in to it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub client_id: String,
    pub subject: String,
}

/// Who signs users in.
#[derive(Debug, Clone)]
pub struct Issuer(Endpoint);

impl Issuer {
    pub fn openai() -> Result<Issuer> {
        Ok(Issuer(Endpoint::parse(ISSUER)?))
    }

    /// A stand-in, for tests.
    pub fn at(endpoint: Endpoint) -> Issuer {
        Issuer(endpoint)
    }

    /// Starts a sign-in. `host` names this installation and stays the same; `known` is the client
    /// of an earlier sign-in to the account.
    ///
    /// # Errors
    /// [`ModelError::Network`] when no port of this computer can be opened.
    pub fn sign_in(&self, host: &str, known: Option<Registration>) -> Result<SignIn> {
        Ok(SignIn {
            issuer: self.clone(),
            back: Loopback::open()?,
            verifier: Zeroizing::new(random()?),
            state: random()?,
            nonce: random()?,
            host: host.to_owned(),
            known,
        })
    }

    /// New tokens for `account`; its refresh token can be used only this once.
    ///
    /// # Errors
    /// [`ModelError::SignedOut`] when the user has to sign in again.
    pub fn refresh(&self, account: &Account, cancel: &Cancel) -> Result<Account> {
        let tokens = self.tokens(
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &account.client_id),
                ("refresh_token", &account.refresh_token),
                ("resource", OPENAI_ENDPOINT),
            ],
            cancel,
        )?;
        let mut renewed = account.clone();
        renewed.access_token.clone_from(&tokens.access_token);
        if let Some(rotated) = &tokens.refresh_token {
            renewed.refresh_token.clone_from(rotated);
        }
        renewed.expires_at = now() + tokens.expires_in;
        Ok(renewed)
    }

    /// Ends the account's session at OpenAI.
    ///
    /// # Errors
    /// When OpenAI did not confirm it.
    pub fn revoke(&self, account: &Account, cancel: &Cancel) -> Result<()> {
        let discovery = self.discovery(cancel)?;
        let path = self.path(&discovery.revocation_endpoint)?;
        let body = form(&[
            ("token", &account.refresh_token),
            ("token_type_hint", "refresh_token"),
            ("client_id", &account.client_id),
        ]);
        send(self.post(path, body), cancel, explain)?;
        Ok(())
    }

    fn post<'a>(&'a self, path: &'a str, body: Vec<u8>) -> Call<'a> {
        Call {
            endpoint: &self.0,
            path,
            auth: Auth::None,
            headers: &[("content-type", "application/x-www-form-urlencoded")],
            body: Some(body),
        }
    }

    fn get(&self, path: &str, cancel: &Cancel) -> Result<Value> {
        let call = Call {
            endpoint: &self.0,
            path,
            auth: Auth::None,
            headers: &[],
            body: None,
        };
        send(call, cancel, explain)?.json()
    }

    fn tokens(&self, pairs: &[(&str, &str)], cancel: &Cancel) -> Result<Tokens> {
        let call = self.post("/api/accounts/oauth/token", form(pairs));
        let answer = send(call, cancel, explain)?.json()?;
        serde_json::from_value(answer).map_err(|_| ModelError::Protocol("there are no tokens"))
    }

    fn discovery(&self, cancel: &Cancel) -> Result<Discovery> {
        let found = self.get("/.well-known/openid-configuration", cancel)?;
        let found: Discovery = serde_json::from_value(found)
            .map_err(|_| ModelError::Protocol("the sign-in service does not describe itself"))?;
        if found.issuer != self.0.url("") {
            return Err(ModelError::Protocol("the sign-in service is another one"));
        }
        Ok(found)
    }

    /// Only addresses of the issuer itself are followed.
    fn path<'a>(&self, address: &'a str) -> Result<&'a str> {
        self.0.path_of(address).ok_or(ModelError::Protocol(
            "the sign-in service points somewhere else",
        ))
    }
}

/// A sign-in that waits for the browser.
pub struct SignIn {
    issuer: Issuer,
    back: Loopback,
    verifier: Zeroizing<String>,
    state: String,
    /// Comes back inside the signed identity, so that an old one cannot be replayed.
    nonce: String,
    host: String,
    known: Option<Registration>,
}

/// What the browser brought.
enum Back {
    Code { code: String, client_id: String },
    Declined,
}

impl SignIn {
    /// The page for the user's browser.
    pub fn url(&self) -> String {
        let client = self.known.as_ref().map(|known| known.client_id.as_str());
        let redirect = self.redirect();
        let challenge = challenge(&self.verifier);
        let mut pairs = vec![
            ("client_id", client.unwrap_or(REGISTRATION)),
            ("ext_agent_host_id", &self.host),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("scope", SCOPES),
            ("resource", OPENAI_ENDPOINT),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ];
        if client.is_none() {
            pairs.push(("agent_name_hint", AGENT_NAME));
        }
        let query = String::from_utf8_lossy(&form(&pairs)).into_owned();
        self.issuer
            .0
            .url(&format!("/api/accounts/authorize?{query}"))
    }

    fn redirect(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK}", self.back.port())
    }

    /// Waits for the browser and fetches the tokens. Blocks.
    ///
    /// # Errors
    /// [`ModelError::Cancelled`] when the user gave up or declined,
    /// [`ModelError::PlanUnavailable`] when the plan was not allowed.
    pub fn finish(self, cancel: &Cancel) -> Result<Account> {
        let back = self.back.wait(cancel, |target| self.read(target))?;
        let Back::Code { code, client_id } = back else {
            return Err(ModelError::Cancelled);
        };
        let redirect = self.redirect();
        let tokens = self.issuer.tokens(
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &client_id),
                ("code", &code),
                ("code_verifier", &self.verifier),
                ("redirect_uri", &redirect),
                ("resource", OPENAI_ENDPOINT),
            ],
            cancel,
        )?;
        let granted = tokens.scope.split_whitespace();
        if !granted.into_iter().any(|scope| scope == PLAN_SCOPE) {
            return Err(ModelError::PlanUnavailable);
        }
        let identity = self.identity(tokens.id_token.as_deref(), &client_id, cancel)?;
        if self
            .known
            .as_ref()
            .is_some_and(|known| known.subject != identity.sub)
        {
            return Err(ModelError::SignedOut);
        }
        let refresh = tokens.refresh_token.clone();
        Ok(Account {
            client_id,
            subject: identity.sub,
            email: identity.email,
            access_token: tokens.access_token.clone(),
            refresh_token: refresh.ok_or(ModelError::Protocol("there is no refresh token"))?,
            expires_at: now() + tokens.expires_in,
        })
    }

    /// A visit of the callback that carries our own state.
    fn read(&self, target: &str) -> Option<Back> {
        let query = target.strip_prefix(CALLBACK)?.strip_prefix('?')?;
        let value = |name: &str| {
            query.split('&').find_map(|pair| {
                let (key, value) = pair.split_once('=')?;
                (key == name).then(|| decode(value)).flatten()
            })
        };
        if value("state")? != self.state {
            return None;
        }
        if value("error").is_some() {
            return Some(Back::Declined);
        }
        let code = value("code")?;
        let issued = value("client_id");
        let client_id = match &self.known {
            Some(known) if issued.as_ref().is_none_or(|id| *id == known.client_id) => {
                known.client_id.clone()
            }
            Some(_) => return None,
            // A new registration without its client is not complete.
            None => issued.filter(|id| id != REGISTRATION)?,
        };
        Some(Back::Code { code, client_id })
    }

    /// Who signed in, after checking the signature and that the statement is for this attempt.
    fn identity(&self, token: Option<&str>, client_id: &str, cancel: &Cancel) -> Result<Identity> {
        let bad = ModelError::Protocol("the identity cannot be verified");
        let token = token.ok_or(bad.clone())?;
        let (signed, signature) = token.rsplit_once('.').ok_or(bad.clone())?;
        let (header, claims) = signed.split_once('.').ok_or(bad.clone())?;
        let part = |text: &str| URL_SAFE_NO_PAD.decode(text).map_err(|_| bad.clone());
        let header: Value = serde_json::from_slice(&part(header)?).map_err(|_| bad.clone())?;
        if header["alg"] != "RS256" {
            return Err(bad);
        }

        let discovery = self.issuer.discovery(cancel)?;
        let keys = self
            .issuer
            .get(self.issuer.path(&discovery.jwks_uri)?, cancel)?;
        let key = keys["keys"]
            .as_array()
            .and_then(|keys| {
                keys.iter()
                    .find(|key| key["kty"] == "RSA" && key["kid"] == header["kid"])
            })
            .ok_or(bad.clone())?;
        let number = |name: &str| part(key[name].as_str().unwrap_or_default());
        RsaPublicKeyComponents {
            n: number("n")?,
            e: number("e")?,
        }
        .verify(
            &RSA_PKCS1_2048_8192_SHA256,
            signed.as_bytes(),
            &part(signature)?,
        )
        .map_err(|_| bad.clone())?;

        let identity: Identity = serde_json::from_slice(&part(claims)?).map_err(|_| bad.clone())?;
        let for_us = match &identity.aud {
            Value::String(one) => one == client_id,
            Value::Array(many) => many.iter().any(|one| one == client_id),
            _ => false,
        };
        let ours = identity.iss == self.issuer.0.url("")
            && for_us
            && identity.exp > now()
            && identity.nonce == self.nonce
            && !identity.sub.is_empty();
        if ours { Ok(identity) } else { Err(bad) }
    }
}

#[derive(Deserialize)]
struct Identity {
    iss: String,
    aud: Value,
    exp: u64,
    #[serde(default)]
    nonce: String,
    sub: String,
    #[serde(default)]
    email: Option<String>,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
    revocation_endpoint: String,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default = "an_hour")]
    expires_in: u64,
    #[serde(default)]
    scope: String,
}

impl Drop for Tokens {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

fn an_hour() -> u64 {
    3600
}

/// Codes of the token service after which only a new sign-in helps.
fn explain(_: u16, body: &Value) -> Option<ModelError> {
    let error = &body["error"];
    let code = error.as_str().or_else(|| error["code"].as_str())?;
    [
        "invalid_grant",
        "invalid_client",
        "invalid_refresh_token",
        "token_expired",
        "refresh_token_expired",
        "refresh_token_invalidated",
        "refresh_token_reused",
    ]
    .contains(&code)
    .then_some(ModelError::SignedOut)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `application/x-www-form-urlencoded`, which is also how a query is written.
fn form(pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in pairs {
        if !out.is_empty() {
            out.push(b'&');
        }
        out.extend_from_slice(name.as_bytes());
        out.push(b'=');
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                out.push(byte);
            } else {
                out.extend_from_slice(format!("%{byte:02X}").as_bytes());
            }
        }
    }
    out
}

fn decode(value: &str) -> Option<String> {
    let mut out = Vec::with_capacity(value.len());
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let hex = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            other => other,
        });
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{KeyPair, RSA_PKCS1_SHA256, RsaKeyPair};
    use serde_json::json;

    use super::*;
    use crate::loopback::browse;
    use crate::model::testing::{Script, Server};

    const FULL: &str = "openid email offline_access chatgpt.tokens.use.direct resource.invoke";

    fn text(value: &Value) -> String {
        URL_SAFE_NO_PAD.encode(value.to_string())
    }

    fn signed(key: &RsaKeyPair, claims: &Value) -> String {
        let signed = format!(
            "{}.{}",
            text(&json!({"alg": "RS256", "kid": "k1"})),
            text(claims)
        );
        let mut signature = vec![0; key.public_modulus_len()];
        key.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            signed.as_bytes(),
            &mut signature,
        )
        .unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    fn jwks(key: &RsaKeyPair) -> Script {
        let public = key.public_key();
        let number = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
        let keys = json!({"keys": [{
            "kty": "RSA",
            "kid": "k1",
            "n": number(public.modulus().big_endian_without_leading_zero()),
            "e": number(public.exponent().big_endian_without_leading_zero()),
        }]});
        Script::json(200, &keys.to_string())
    }

    fn discovery(issuer: &str) -> Script {
        let found = json!({
            "issuer": issuer,
            "jwks_uri": format!("{issuer}/jwks"),
            "revocation_endpoint": format!("{issuer}/revoke"),
        });
        Script::json(200, &found.to_string())
    }

    /// A sign-in service whose identity has `claims` changed, and a browser that agrees.
    fn sign_in(
        change: impl FnOnce(&mut Value),
        scope: &str,
        forge: bool,
        known: Option<Registration>,
    ) -> (Result<Account>, Server) {
        let key = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let other = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let server = Server::start_with(|issuer| {
            let mut claims = json!({
                "iss": issuer, "aud": "oaiapp_1", "exp": now() + 600,
                "nonce": "n1", "sub": "user-1", "email": "a@example.invalid",
            });
            change(&mut claims);
            let id_token = signed(if forge { &other } else { &key }, &claims);
            let tokens = json!({
                "access_token": "at-1", "refresh_token": "rt-1", "id_token": id_token,
                "expires_in": 3600, "scope": scope,
            });
            vec![
                Script::json(200, &tokens.to_string()),
                discovery(issuer),
                jwks(&key),
            ]
        });
        let mut signin = Issuer::at(server.endpoint())
            .sign_in("urn:uuid:host", known)
            .unwrap();
        signin.nonce = "n1".to_owned();
        let port = signin.back.port();
        let state = signin.state.clone();
        let issued = if signin.known.is_some() {
            ""
        } else {
            "&client_id=oaiapp_1"
        };
        let waiting = std::thread::spawn(move || signin.finish(&Cancel::new()));
        let wrong = format!("/auth/callback?code=evil&state=guess{issued}");
        assert!(browse(port, &wrong).starts_with("HTTP/1.1 404"));
        browse(
            port,
            &format!("/auth/callback?code=c%2F1&state={state}{issued}"),
        );
        (waiting.join().unwrap(), server)
    }

    #[test]
    fn a_new_account_is_registered_checked_and_returned() {
        let (account, server) = sign_in(|_| {}, FULL, false, None);
        let account = account.unwrap();
        assert_eq!(account.client_id, "oaiapp_1");
        assert_eq!(account.subject, "user-1");
        assert_eq!(account.email.as_deref(), Some("a@example.invalid"));
        assert_eq!(account.access_token, "at-1");
        assert_eq!(account.refresh_token, "rt-1");
        assert!(account.is_fresh());
        let exchange = server.requests().remove(0);
        assert_eq!(
            exchange.header("content-type"),
            Some("application/x-www-form-urlencoded")
        );
        for part in [
            "grant_type=authorization_code",
            "client_id=oaiapp_1",
            "code=c%2F1",
            "code_verifier=",
            "resource=https%3A%2F%2Fapi.openai.com%2Fv1",
        ] {
            assert!(exchange.body.contains(part), "{part}");
        }
    }

    #[test]
    fn the_page_asks_for_the_plan_and_names_reframe_once() {
        let issuer = Issuer::openai().unwrap();
        let new = issuer.sign_in("urn:uuid:host", None).unwrap();
        let url = new.url();
        assert!(url.starts_with("https://auth.openai.com/api/accounts/authorize?"));
        assert!(url.contains("client_id=dynamic_agent_client"));
        assert!(url.contains("agent_name_hint=reframe"));
        assert!(url.contains("chatgpt.tokens.use.direct"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A"));
        assert!(!url.contains(new.verifier.as_str()));
        let known = Registration {
            client_id: "oaiapp_1".to_owned(),
            subject: "user-1".to_owned(),
        };
        let url = issuer.sign_in("urn:uuid:host", Some(known)).unwrap().url();
        assert!(url.contains("client_id=oaiapp_1") && !url.contains("agent_name_hint"));
    }

    #[test]
    fn an_identity_that_is_not_ours_is_refused() {
        type Change = fn(&mut Value);
        let wrong: [Change; 4] = [
            |claims| claims["nonce"] = json!("other"),
            |claims| claims["aud"] = json!("oaiapp_2"),
            |claims| claims["iss"] = json!("https://evil.example"),
            |claims| claims["exp"] = json!(1),
        ];
        for change in wrong {
            assert!(matches!(
                sign_in(change, FULL, false, None).0,
                Err(ModelError::Protocol(_))
            ));
        }
        assert!(matches!(
            sign_in(|_| {}, FULL, true, None).0,
            Err(ModelError::Protocol(_))
        ));
    }

    #[test]
    fn without_the_plan_permission_nothing_is_kept() {
        let (account, _) = sign_in(|_| {}, "openid email offline_access", false, None);
        assert_eq!(account.err(), Some(ModelError::PlanUnavailable));
    }

    #[test]
    fn signing_in_again_must_be_the_same_person() {
        let known = |subject: &str| {
            Some(Registration {
                client_id: "oaiapp_1".to_owned(),
                subject: subject.to_owned(),
            })
        };
        assert!(sign_in(|_| {}, FULL, false, known("user-1")).0.is_ok());
        let other = sign_in(|_| {}, FULL, false, known("user-2")).0;
        assert_eq!(other.err(), Some(ModelError::SignedOut));
    }

    #[test]
    fn declining_in_the_browser_is_giving_up() {
        let signin = Issuer::openai().unwrap().sign_in("h", None).unwrap();
        let (port, state) = (signin.back.port(), signin.state.clone());
        let waiting = std::thread::spawn(move || signin.finish(&Cancel::new()));
        browse(
            port,
            &format!("/auth/callback?error=access_denied&state={state}"),
        );
        assert_eq!(waiting.join().unwrap().err(), Some(ModelError::Cancelled));
    }

    fn account() -> Account {
        Account {
            client_id: "oaiapp_1".to_owned(),
            subject: "user-1".to_owned(),
            email: None,
            access_token: "at-1".to_owned(),
            refresh_token: "rt-1".to_owned(),
            expires_at: 0,
        }
    }

    #[test]
    fn a_refresh_rotates_the_tokens() {
        let server = Server::start(vec![Script::json(
            200,
            r#"{"access_token":"at-2","refresh_token":"rt-2","expires_in":3600}"#,
        )]);
        let issuer = Issuer::at(server.endpoint());
        let renewed = issuer.refresh(&account(), &Cancel::new()).unwrap();
        assert_eq!(
            (&*renewed.access_token, &*renewed.refresh_token),
            ("at-2", "rt-2")
        );
        assert!(renewed.is_fresh() && !account().is_fresh());
        let body = server.requests().remove(0).body;
        assert!(body.contains("grant_type=refresh_token") && !body.contains("scope="));
    }

    #[test]
    fn a_dead_refresh_token_asks_for_a_new_sign_in_and_an_outage_does_not() {
        for (status, body, expected) in [
            (400, r#"{"error":"invalid_grant"}"#, ModelError::SignedOut),
            (
                401,
                r#"{"error":{"code":"refresh_token_reused"}}"#,
                ModelError::SignedOut,
            ),
            (503, "{}", ModelError::Overloaded),
        ] {
            let server = Server::start(vec![Script::json(status, body)]);
            let issuer = Issuer::at(server.endpoint());
            let failed = issuer.refresh(&account(), &Cancel::new()).err();
            assert_eq!(failed, Some(expected));
        }
    }

    #[test]
    fn signing_out_revokes_the_refresh_token_at_the_issuer() {
        let server = Server::start_with(|issuer| vec![discovery(issuer), Script::json(200, "")]);
        let issuer = Issuer::at(server.endpoint());
        issuer.revoke(&account(), &Cancel::new()).unwrap();
        let sent = server.requests().remove(1);
        assert!(sent.head.starts_with("POST /v1/revoke "));
        assert!(sent.body.contains("token=rt-1"));
    }
}
