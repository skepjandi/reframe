//! The network seam. The updater only ever opens an https URL and reads bytes from it, so tests
//! drive every code path through a fake and the real transport is a few lines over `ureq`.

use std::io::Read;

use crate::error::{Result, UpdateError};

/// Opens `url` and returns the response body. Implementations must refuse anything but `https`,
/// follow a bounded number of redirects and map HTTP error statuses to [`UpdateError::Network`].
pub trait Fetch {
    fn open(&self, url: &str) -> Result<Box<dyn Read + Send>>;
}

/// Reads at most `max` bytes of the body at `url`.
///
/// # Errors
/// [`UpdateError::TooLarge`] when the body is longer, [`UpdateError::Network`] on a read failure.
pub fn get(fetch: &dyn Fetch, url: &str, what: &'static str, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fetch
        .open(url)?
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    if bytes.len() as u64 > max {
        return Err(UpdateError::TooLarge { what, limit: max });
    }
    Ok(bytes)
}

#[cfg(feature = "http")]
pub use http::Http;

#[cfg(feature = "http")]
mod http {
    use std::io::Read;
    use std::sync::Arc;
    use std::time::Duration;

    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    use super::Fetch;
    use crate::error::{Result, UpdateError};

    const USER_AGENT: &str = concat!("reframe-updater/", env!("CARGO_PKG_VERSION"));
    /// Redirects followed: GitHub sends release assets through its CDN.
    const MAX_REDIRECTS: u32 = 5;
    /// A whole package download must finish within this.
    const GLOBAL_TIMEOUT: Duration = Duration::from_secs(60 * 60);

    /// HTTPS over rustls with the operating system's trust store.
    pub struct Http {
        agent: ureq::Agent,
    }

    impl Http {
        /// # Errors
        /// Never today; the signature stays honest should the agent need fallible set-up.
        pub fn new() -> Result<Http> {
            let tls = TlsConfig::builder()
                .provider(TlsProvider::Rustls)
                .root_certs(RootCerts::PlatformVerifier)
                .unversioned_rustls_crypto_provider(Arc::new(
                    rustls::crypto::aws_lc_rs::default_provider(),
                ))
                .build();
            let agent = ureq::Agent::config_builder()
                .tls_config(tls)
                .https_only(true)
                .max_redirects(MAX_REDIRECTS)
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_global(Some(GLOBAL_TIMEOUT))
                .user_agent(USER_AGENT)
                .build()
                .new_agent();
            Ok(Http { agent })
        }
    }

    impl Fetch for Http {
        fn open(&self, url: &str) -> Result<Box<dyn Read + Send>> {
            let response = self
                .agent
                .get(url)
                .call()
                .map_err(|e| UpdateError::Network(e.to_string()))?;
            Ok(Box::new(response.into_body().into_reader()))
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::collections::HashMap;
    use std::io::{Cursor, Read};
    use std::sync::Mutex;

    use super::Fetch;
    use crate::error::{Result, UpdateError};

    /// Serves canned bodies by URL and records what was asked for.
    #[derive(Default)]
    pub struct Fake {
        pages: HashMap<String, Vec<u8>>,
        pub requested: Mutex<Vec<String>>,
    }

    impl Fake {
        pub fn with(mut self, url: &str, body: impl Into<Vec<u8>>) -> Fake {
            self.pages.insert(url.to_owned(), body.into());
            self
        }
    }

    impl Fetch for Fake {
        fn open(&self, url: &str) -> Result<Box<dyn Read + Send>> {
            self.requested.lock().unwrap().push(url.to_owned());
            self.pages
                .get(url)
                .map(|body| Box::new(Cursor::new(body.clone())) as Box<dyn Read + Send>)
                .ok_or_else(|| UpdateError::Network(format!("404 {url}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    #[test]
    fn get_returns_bodies_up_to_the_limit() {
        let fake = Fake::default().with("https://x/a", "12345");
        assert_eq!(get(&fake, "https://x/a", "a", 5).unwrap(), b"12345");
        assert!(matches!(
            get(&fake, "https://x/a", "a", 4),
            Err(UpdateError::TooLarge { limit: 4, .. })
        ));
    }

    #[test]
    fn get_reports_missing_pages_as_network_errors() {
        let fake = Fake::default();
        assert!(matches!(
            get(&fake, "https://x/none", "a", 5),
            Err(UpdateError::Network(_))
        ));
    }
}
