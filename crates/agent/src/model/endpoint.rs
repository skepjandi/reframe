//! Where requests go. A key is only ever sent to an address checked here.

use std::net::{IpAddr, Ipv6Addr};

use ureq::http::Uri;

use super::ModelError;

/// The base address of a provider, for example `https://openrouter.ai/api/v1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    base: String,
    host: String,
    encrypted: bool,
}

impl Endpoint {
    /// Accepts `https` addresses. Plain `http` is accepted only for this computer and the private
    /// network, where a model on the user's own machine is reached.
    ///
    /// # Errors
    /// [`ModelError::Address`] with the reason in words.
    pub fn parse(text: &str) -> Result<Endpoint, ModelError> {
        let bad = ModelError::Address;
        let text = text.trim().trim_end_matches('/');
        if text.contains(['?', '#']) {
            return Err(bad("it must not have a query or a fragment"));
        }
        let uri: Uri = text.parse().map_err(|_| bad("it is not a web address"))?;
        let authority = uri.authority().ok_or(bad("it has no host"))?;
        if authority.as_str().contains('@') {
            return Err(bad("it must not contain a user name or password"));
        }
        let host = authority
            .host()
            .trim_matches(['[', ']'])
            .to_ascii_lowercase();
        if host.is_empty() {
            return Err(bad("it has no host"));
        }
        let encrypted = match uri.scheme_str() {
            Some("https") => true,
            Some("http") if is_local(&host) => false,
            Some("http") => {
                return Err(bad(
                    "it must start with https unless it is on your own computer or network",
                ));
            }
            _ => return Err(bad("it must start with https")),
        };
        Ok(Endpoint {
            base: text.to_owned(),
            host,
            encrypted,
        })
    }

    /// The host, to show the user who receives their data.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub(crate) fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    /// What `address` names at this provider, or `None` when it is somewhere else.
    pub(crate) fn path_of<'a>(&self, address: &'a str) -> Option<&'a str> {
        let path = address.strip_prefix(&self.base)?;
        path.starts_with('/').then_some(path)
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

fn is_local(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => is_local_v6(ip),
        Err(_) => false,
    }
}

fn is_local_v6(ip: Ipv6Addr) -> bool {
    ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_and_local_addresses_are_accepted() {
        for (text, host, encrypted) in [
            ("https://openrouter.ai/api/v1/", "openrouter.ai", true),
            (" https://API.example.com:8443 ", "api.example.com", true),
            ("http://localhost:11434/v1", "localhost", false),
            ("http://127.0.0.1:1234/v1", "127.0.0.1", false),
            ("http://192.168.1.20:11434/v1", "192.168.1.20", false),
            ("http://[::1]:8080", "::1", false),
            ("http://studio.local:1234/v1", "studio.local", false),
        ] {
            let endpoint = Endpoint::parse(text).unwrap();
            assert_eq!(endpoint.host(), host);
            assert_eq!(endpoint.is_encrypted(), encrypted, "{text}");
        }
        let endpoint = Endpoint::parse("https://openrouter.ai/api/v1/").unwrap();
        assert_eq!(
            endpoint.url("/models"),
            "https://openrouter.ai/api/v1/models"
        );
    }

    #[test]
    fn addresses_that_would_leak_a_key_are_refused() {
        for text in [
            "",
            "openrouter.ai",
            "ftp://example.com",
            "http://example.com",
            "http://8.8.8.8/v1",
            "http://172.32.0.1",
            "http://localhost.example.com",
            "https://user:pass@example.com",
            "https://example.com/v1?key=1",
            "https://example.com/#x",
            "file:///etc/passwd",
        ] {
            assert!(
                matches!(Endpoint::parse(text), Err(ModelError::Address(_))),
                "{text}"
            );
        }
    }
}
