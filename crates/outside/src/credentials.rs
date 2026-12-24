use std::sync::Arc;

use rmcp::transport::auth::{AuthError, CredentialStore, StoredCredentials};

/// Where the app keeps a server's sign-in, keyed by server id. The app supplies it, so tokens can
/// live in the system keychain. The crate never writes them to disk itself.
pub trait Credentials: Send + Sync {
    fn load(&self, server: &str) -> Option<String>;
    fn save(&self, server: &str, credentials: &str) -> Result<(), String>;
    fn delete(&self, server: &str);
}

/// Hands a server's sign-in to the SDK's auth module, using the app's store.
pub(crate) struct Store {
    server: String,
    credentials: Arc<dyn Credentials>,
}

impl Store {
    pub(crate) fn new(server: String, credentials: Arc<dyn Credentials>) -> Self {
        Self {
            server,
            credentials,
        }
    }
}

#[async_trait::async_trait]
impl CredentialStore for Store {
    async fn load(&self) -> Result<Option<StoredCredentials>, AuthError> {
        let Some(json) = self.credentials.load(&self.server) else {
            return Ok(None);
        };
        serde_json::from_str(&json).map(Some).map_err(|_| {
            AuthError::CredentialStoreError("the saved sign-in cannot be read".to_owned())
        })
    }

    async fn save(&self, stored: StoredCredentials) -> Result<(), AuthError> {
        save_stored(&*self.credentials, &self.server, &stored)
    }

    async fn clear(&self) -> Result<(), AuthError> {
        self.credentials.delete(&self.server);
        Ok(())
    }
}

/// Writes one server's sign-in through the app's store. Sign-in uses it too, since it only borrows
/// the store.
pub(crate) fn save_stored(
    credentials: &dyn Credentials,
    server: &str,
    stored: &StoredCredentials,
) -> Result<(), AuthError> {
    let json = serde_json::to_string(stored)
        .map_err(|_| AuthError::CredentialStoreError("the sign-in cannot be saved".to_owned()))?;
    // The store's own message could echo a token, so it is dropped.
    credentials
        .save(server, &json)
        .map_err(|_| AuthError::CredentialStoreError("the sign-in cannot be saved".to_owned()))
}
