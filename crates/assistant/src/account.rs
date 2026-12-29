//! The signed-in ChatGPT account: kept in the system's key store, renewed when its token ends.
//! The app and `reframe agent` share it.

use std::sync::{Arc, Mutex, PoisonError};

use reframe_agent::chatgpt::{Account, Issuer, Registration};
use reframe_agent::engine::SharedProvider;
use reframe_agent::model::{
    Answer, ApiKey, Cancel, ModelError, ModelEvent, ModelInfo, Provider, ProviderKind, Request,
};
use reframe_agent::service::Service;
use zeroize::Zeroizing;

use crate::secrets::{Result, SecretError, SecretStore};

const SESSION: &str = "chat_gpt";
const CLIENT: &str = "chat_gpt.client";
const HOST: &str = "chat_gpt.host";
/// Windows keeps 2,560 bytes of UTF-16 in one entry, and tokens are longer than that.
const PIECE: usize = 1000;

/// A refresh token works once, so only one request at a time renews it.
static RENEWING: Mutex<()> = Mutex::new(());

/// The signed-in account, if there is one.
pub fn load(store: &dyn SecretStore) -> Result<Option<Account>> {
    let Some(first) = store.get(SESSION)? else {
        return Ok(None);
    };
    let (count, piece) = first.split_once('\n').ok_or(SecretError::Failed)?;
    let count: usize = count.parse().map_err(|_| SecretError::Failed)?;
    let mut text = Zeroizing::new(piece.to_owned());
    for index in 1..count {
        let piece = store.get(&format!("{SESSION}.{index}"))?;
        text.push_str(&piece.ok_or(SecretError::Failed)?);
    }
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| SecretError::Failed)
}

fn save(store: &dyn SecretStore, account: &Account) -> Result<()> {
    let text = serde_json::to_string(account).map_err(|_| SecretError::Failed)?;
    let text = Zeroizing::new(text);
    let letters: Zeroizing<Vec<char>> = Zeroizing::new(text.chars().collect());
    let count = letters.len().div_ceil(PIECE);
    remove(store)?;
    // The first entry is written last: until then there is no account, not half of one.
    for (index, piece) in letters.chunks(PIECE).enumerate().rev() {
        let piece = Zeroizing::new(piece.iter().collect::<String>());
        if index == 0 {
            let first = Zeroizing::new(format!("{count}\n{}", piece.as_str()));
            store.set(SESSION, &first)?;
        } else {
            store.set(&format!("{SESSION}.{index}"), &piece)?;
        }
    }
    Ok(())
}

/// Deletes the tokens. The registered client stays.
fn remove(store: &dyn SecretStore) -> Result<()> {
    let count = store.get(SESSION)?.and_then(|first| {
        first
            .split_once('\n')
            .and_then(|(count, _)| count.parse::<usize>().ok())
    });
    store.delete(SESSION)?;
    for index in 1..count.unwrap_or(0) {
        store.delete(&format!("{SESSION}.{index}"))?;
    }
    Ok(())
}

/// The name OpenAI asks for per installation: made once and kept.
fn host(store: &dyn SecretStore) -> Result<String> {
    if let Some(host) = store.get(HOST)? {
        return Ok(host.to_string());
    }
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| SecretError::Failed)?;
    // A random UUID, version 4.
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let host = format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    store.set(HOST, &host)?;
    Ok(host)
}

/// What a new sign-in starts from: the name of this installation, and the client of an account
/// whose sign-in ran out.
pub fn starting(store: &dyn SecretStore) -> Result<(String, Option<Registration>)> {
    let known = store.get(CLIENT)?;
    let known = known.and_then(|text| serde_json::from_str(&text).ok());
    Ok((host(store)?, known))
}

/// Keeps a new sign-in.
pub fn keep(store: &dyn SecretStore, account: &Account) -> Result<()> {
    let registration = Registration {
        client_id: account.client_id.clone(),
        subject: account.subject.clone(),
    };
    let registration = serde_json::to_string(&registration).map_err(|_| SecretError::Failed)?;
    store.set(CLIENT, &registration)?;
    save(store, account)
}

/// Signs out on this computer, client and all, so that the next sign-in may be another account.
/// The account comes back for [`Issuer::revoke`].
pub fn forget(store: &dyn SecretStore) -> Result<Option<Account>> {
    let account = load(store).ok().flatten();
    remove(store)?;
    store.delete(CLIENT)?;
    Ok(account)
}

/// A token for the next request, renewed if the last one ended.
///
/// # Errors
/// [`ModelError::SignedOut`] without an account, or when its sign-in ran out.
pub fn access_token(
    store: &dyn SecretStore,
    issuer: &Issuer,
    cancel: &Cancel,
) -> std::result::Result<ApiKey, ModelError> {
    let gone = || ModelError::SignedOut;
    let _one = RENEWING.lock().unwrap_or_else(PoisonError::into_inner);
    let account = load(store).ok().flatten().ok_or_else(gone)?;
    if account.is_fresh() {
        return ApiKey::new(account.access_token.as_str());
    }
    match issuer.refresh(&account, cancel) {
        Ok(renewed) => {
            // The old refresh token is used up; without the new one the next start signs out.
            save(store, &renewed).map_err(|_| gone())?;
            ApiKey::new(renewed.access_token.as_str())
        }
        Err(ModelError::SignedOut) => {
            // Another program of this computer may have renewed it meanwhile.
            match load(store).ok().flatten() {
                Some(other) if other.refresh_token != account.refresh_token => {
                    ApiKey::new(other.access_token.as_str())
                }
                _ => {
                    let _ = remove(store);
                    Err(gone())
                }
            }
        }
        Err(other) => Err(other),
    }
}

/// What a request to `service` is signed with: the pasted key, or the signed-in account's token.
pub fn key(
    service: Service,
    store: &dyn SecretStore,
    cancel: &Cancel,
) -> std::result::Result<Option<ApiKey>, ModelError> {
    if service == Service::ChatGpt {
        return access_token(store, &Issuer::openai()?, cancel).map(Some);
    }
    let key = store.get(service.id()).ok().flatten();
    key.map(|key| ApiKey::new(key.as_str())).transpose()
}

/// A provider for the signed-in account that fetches the token for every request, so that work
/// longer than a token lasts goes on.
pub struct Plan {
    pub store: Arc<dyn SecretStore>,
}

impl Plan {
    fn connect(&self, cancel: &Cancel) -> std::result::Result<SharedProvider, ModelError> {
        let token = key(Service::ChatGpt, &*self.store, cancel)?;
        Service::ChatGpt.connect(None, token)
    }
}

impl Provider for Plan {
    fn kind(&self) -> ProviderKind {
        ProviderKind::ChatGpt
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> std::result::Result<Answer, ModelError> {
        self.connect(cancel)?.stream(request, cancel, on_event)
    }

    fn models(&self, cancel: &Cancel) -> std::result::Result<Vec<ModelInfo>, ModelError> {
        self.connect(cancel)?.models(cancel)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use reframe_agent::model::Endpoint;

    use super::*;
    use crate::secrets::SessionStore;

    /// Like the Windows store: an entry holds only so much.
    #[derive(Default)]
    struct Small(SessionStore);

    impl SecretStore for Small {
        fn set(&self, name: &str, secret: &str) -> Result<()> {
            if secret.encode_utf16().count() * 2 > 2560 {
                return Err(SecretError::Failed);
            }
            self.0.set(name, secret)
        }
        fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
            self.0.get(name)
        }
        fn delete(&self, name: &str) -> Result<()> {
            self.0.delete(name)
        }
    }

    fn account(access: &str, expires_at: u64) -> Account {
        Account {
            client_id: "oaiapp_1".to_owned(),
            subject: "user-1".to_owned(),
            email: Some("a@example.invalid".to_owned()),
            access_token: access.to_owned(),
            refresh_token: "rt-1".to_owned(),
            expires_at,
        }
    }

    /// Answers one request.
    fn issuer(status: u16, body: &'static str) -> Issuer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut part = [0; 4096];
            while !String::from_utf8_lossy(&request).contains("refresh_token=rt-1") {
                let count = stream.read(&mut part).unwrap();
                request.extend_from_slice(&part[..count]);
            }
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        Issuer::at(Endpoint::parse(&address).unwrap())
    }

    #[test]
    fn long_tokens_fit_a_small_store_and_leave_nothing_behind() {
        let store = Small::default();
        let long = "x".repeat(5000);
        keep(&store, &account(&long, u64::MAX)).unwrap();
        assert_eq!(load(&store).unwrap().unwrap().access_token, long);
        keep(&store, &account("short", u64::MAX)).unwrap();
        assert_eq!(load(&store).unwrap().unwrap().access_token, "short");
        assert_eq!(store.get("chat_gpt.1").unwrap(), None);
        keep(&store, &account(&long, u64::MAX)).unwrap();
        assert!(forget(&store).unwrap().is_some());
        for name in ["chat_gpt", "chat_gpt.1", "chat_gpt.5", "chat_gpt.client"] {
            assert_eq!(store.get(name).unwrap(), None, "{name}");
        }
    }

    #[test]
    fn this_installation_keeps_its_name() {
        let store = SessionStore::default();
        let (first, known) = starting(&store).unwrap();
        assert!(first.starts_with("urn:uuid:") && first.len() == 45);
        assert_eq!(known, None);
        keep(&store, &account("at", u64::MAX)).unwrap();
        let (again, known) = starting(&store).unwrap();
        assert_eq!(again, first);
        assert_eq!(known.unwrap().client_id, "oaiapp_1");
    }

    #[test]
    fn an_ended_token_is_renewed_and_both_new_tokens_are_kept() {
        let store = SessionStore::default();
        keep(&store, &account("old", 0)).unwrap();
        let answer = r#"{"access_token":"new","refresh_token":"rt-2","expires_in":3600}"#;
        let token = access_token(&store, &issuer(200, answer), &Cancel::new());
        assert!(token.is_ok());
        let kept = load(&store).unwrap().unwrap();
        assert_eq!((&*kept.access_token, &*kept.refresh_token), ("new", "rt-2"));
    }

    #[test]
    fn a_dead_sign_in_is_dropped_and_an_outage_keeps_it() {
        let store = SessionStore::default();
        keep(&store, &account("old", 0)).unwrap();
        let outage = access_token(&store, &issuer(503, "{}"), &Cancel::new());
        assert_eq!(outage.err(), Some(ModelError::Overloaded));
        assert!(load(&store).unwrap().is_some());
        let dead = issuer(400, r#"{"error":"invalid_grant"}"#);
        let ended = access_token(&store, &dead, &Cancel::new());
        assert_eq!(ended.err(), Some(ModelError::SignedOut));
        assert!(load(&store).unwrap().is_none());
        // The client is kept for signing in again.
        assert!(starting(&store).unwrap().1.is_some());
    }
}
