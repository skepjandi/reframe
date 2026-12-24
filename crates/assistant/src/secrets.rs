//! Where keys are kept: the system's own secure store, or nowhere. There is no file to fall back
//! to. The interface can set, replace and delete a key and learn whether there is one, but it can
//! never read one back.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use keyring_core::{CredentialStore, Error};
use zeroize::Zeroizing;

/// The name the entries have in the system's store.
const SERVICE: &str = "app.reframe.agent";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    /// A Linux desktop without a Secret Service, for example.
    #[error("this system has no secure place for keys")]
    Unavailable,
    #[error("the secure store is locked, or access to it was refused")]
    Locked,
    #[error("the secure store did not work")]
    Failed,
}

pub type Result<T> = std::result::Result<T, SecretError>;

pub trait SecretStore: Send + Sync {
    fn set(&self, name: &str, secret: &str) -> Result<()>;
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>>;
    /// Deleting what is not there is fine.
    fn delete(&self, name: &str) -> Result<()>;
}

/// Keychain on Apple systems, Credential Manager on Windows, Secret Service on Linux, Keystore on
/// Android.
pub struct SystemStore {
    store: Arc<CredentialStore>,
}

impl SystemStore {
    pub fn new() -> Result<SystemStore> {
        let store = system_store().map_err(|error| match error {
            Error::NoStorageAccess(_) => SecretError::Locked,
            _ => SecretError::Unavailable,
        })?;
        Ok(SystemStore { store })
    }

    fn entry(&self, name: &str) -> Result<keyring_core::Entry> {
        self.store
            .build(SERVICE, name, None)
            .map_err(|e| meaning(&e))
    }
}

/// The system's words are not shown: they can hold paths and names.
fn meaning(error: &Error) -> SecretError {
    match error {
        Error::NoStorageAccess(_) => SecretError::Locked,
        Error::NoDefaultStore | Error::NotSupportedByStore(_) => SecretError::Unavailable,
        _ => SecretError::Failed,
    }
}

#[cfg(target_os = "macos")]
fn system_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(apple_native_keyring_store::keychain::Store::new()?)
}

#[cfg(target_os = "ios")]
fn system_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(apple_native_keyring_store::protected::Store::new()?)
}

#[cfg(windows)]
fn system_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(windows_native_keyring_store::Store::new()?)
}

#[cfg(target_os = "linux")]
fn system_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(zbus_secret_service_keyring_store::Store::new()?)
}

#[cfg(target_os = "android")]
fn system_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(android_native_keyring_store::Store::new()?)
}

impl SecretStore for SystemStore {
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        let entry = self.entry(name)?;
        entry.set_password(secret).map_err(|error| meaning(&error))
    }

    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        match self.entry(name)?.get_password() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(meaning(&error)),
        }
    }

    fn delete(&self, name: &str) -> Result<()> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(meaning(&error)),
        }
    }
}

/// Keeps keys until the program ends. For a user whose system has no store and who agrees to that,
/// and for tests.
#[derive(Default)]
pub struct SessionStore {
    keys: Mutex<HashMap<String, Zeroizing<String>>>,
}

impl SessionStore {
    fn keys(&self) -> std::sync::MutexGuard<'_, HashMap<String, Zeroizing<String>>> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for SessionStore {
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        let secret = Zeroizing::new(secret.to_owned());
        self.keys().insert(name.to_owned(), secret);
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        Ok(self.keys().get(name).cloned())
    }

    fn delete(&self, name: &str) -> Result<()> {
        self.keys().remove(name);
        Ok(())
    }
}

/// A system without a store.
pub struct NoStore(pub SecretError);

impl SecretStore for NoStore {
    fn set(&self, _: &str, _: &str) -> Result<()> {
        Err(self.0)
    }

    fn get(&self, _: &str) -> Result<Option<Zeroizing<String>>> {
        Err(self.0)
    }

    fn delete(&self, _: &str) -> Result<()> {
        Err(self.0)
    }
}

/// The store of this system, opened when it is first needed: without a provider it never is.
#[derive(Default)]
pub struct System {
    opened: OnceLock<std::result::Result<SystemStore, SecretError>>,
}

impl System {
    fn store(&self) -> Result<&SystemStore> {
        let opened = self.opened.get_or_init(SystemStore::new);
        opened.as_ref().map_err(|error| *error)
    }
}

impl SecretStore for System {
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        self.store()?.set(name, secret)
    }

    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        self.store()?.get(name)
    }

    fn delete(&self, name: &str) -> Result<()> {
        self.store()?.delete(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_set_replaced_and_deleted() {
        let store = SessionStore::default();
        assert_eq!(store.get("a"), Ok(None));
        store.set("a", "one").unwrap();
        store.set("a", "two").unwrap();
        assert_eq!(store.get("a").unwrap().unwrap().as_str(), "two");
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.get("a"), Ok(None));
    }

    /// Asks the real store of this computer, which may ask its user. Run by hand:
    /// `cargo test -p reframe-assistant -- --ignored`.
    #[test]
    #[ignore = "uses the secure store of this computer"]
    fn the_system_keeps_a_key() {
        let store = SystemStore::new().unwrap();
        store.set("test", "one").unwrap();
        store.set("test", "two").unwrap();
        assert_eq!(store.get("test").unwrap().unwrap().as_str(), "two");
        store.delete("test").unwrap();
        assert_eq!(store.get("test"), Ok(None));
    }
}
