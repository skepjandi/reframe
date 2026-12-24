//! Network and process set-up shared by server calls and sign-in.

use std::collections::BTreeMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::Arc;

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::{Attempt, Policy};
use rmcp::transport::{
    AuthorizationManager, OAuthAddressPolicy, OAuthHttpClient, OAuthHttpClientFuture,
    OAuthHttpRedirectPolicy, OAuthHttpRequest,
};

use crate::config::is_loopback;
use crate::error::OutsideError;
use crate::limits::{CALL_LIMIT, CONNECT_LIMIT, MAX_MESSAGE_BYTES, MAX_OAUTH_BYTES};

/// Redirects may visit this many hops at most.
const MAX_REDIRECTS: usize = 5;

const USER_AGENT: &str = concat!("reframe/", env!("CARGO_PKG_VERSION"));

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Why a request was refused. The text never repeats anything the server sent.
#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error("the address is not allowed")]
    Address,
    #[error("too many redirects")]
    Redirects,
    #[error("the answer is too large")]
    TooLarge,
}

/// The TLS provider of the rest of the app. Another crate may have set one
/// first, and that is fine.
pub(crate) fn install_crypto() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// The one HTTP client for server calls and sign-in.
pub(crate) fn http_client() -> Result<reqwest::Client, OutsideError> {
    install_crypto();
    reqwest::Client::builder()
        .use_preconfigured_tls(tls_config()?)
        .no_proxy()
        .connect_timeout(CONNECT_LIMIT)
        .redirect(same_origin())
        .user_agent(USER_AGENT)
        .build()
        .map_err(|_| OutsideError::Start)
}

/// Follow redirects only within the same origin, so the token never goes to
/// another host.
fn same_origin() -> Policy {
    Policy::custom(|attempt: Attempt| {
        let hops = attempt.previous().len();
        let same = attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() == attempt.url().origin());
        if same && hops < MAX_REDIRECTS {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

/// Resolves names like the system does, then keeps only the addresses the
/// policy allows. A name whose answers are all private is refused.
struct FilteredResolver {
    policy: OAuthAddressPolicy,
}

impl Resolve for FilteredResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let policy = self.policy;
        Box::pin(async move {
            let found = tokio::task::spawn_blocking(move || (host.as_str(), 0).to_socket_addrs())
                .await
                .map_err(|error| Box::new(error) as BoxError)?
                .map_err(|error| Box::new(error) as BoxError)?;
            let allowed: Vec<SocketAddr> = found
                .filter(|addr| policy.allows_resolved_ip(addr.ip()))
                .collect();
            if allowed.is_empty() {
                return Err(Box::new(Refused::Address) as BoxError);
            }
            Ok(Box::new(allowed.into_iter()) as Addrs)
        })
    }
}

/// Carries OAuth discovery and token requests. The address policy applies to
/// every request and every redirect, and DNS answers are filtered at lookup.
struct OauthHttp {
    follow: reqwest::Client,
    stop: reqwest::Client,
    policy: OAuthAddressPolicy,
}

impl OAuthHttpClient for OauthHttp {
    fn execute(&self, request: OAuthHttpRequest) -> OAuthHttpClientFuture<'_> {
        Box::pin(async move {
            let OAuthHttpRequest {
                request,
                redirect_policy,
                timeout,
                ..
            } = request;
            let client = match redirect_policy {
                OAuthHttpRedirectPolicy::Follow => &self.follow,
                OAuthHttpRedirectPolicy::Stop => &self.stop,
                // Unknown policies get the client that never follows redirects.
                _ => &self.stop,
            };
            let mut request =
                reqwest::Request::try_from(request).map_err(|error| Box::new(error) as BoxError)?;
            if !self.policy.allows_url(request.url()) {
                return Err(Box::new(Refused::Address) as BoxError);
            }
            if let Some(timeout) = timeout {
                *request.timeout_mut() = Some(timeout);
            }
            let mut response = client
                .execute(request)
                .await
                .map_err(|error| Box::new(error) as BoxError)?;
            let mut builder = http::Response::builder()
                .status(response.status())
                .version(response.version());
            for (name, value) in response.headers() {
                builder = builder.header(name, value);
            }
            let mut body = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|error| Box::new(error) as BoxError)?
            {
                if chunk.len() > MAX_OAUTH_BYTES - body.len() {
                    return Err(Box::new(Refused::TooLarge) as BoxError);
                }
                body.extend_from_slice(&chunk);
            }
            builder
                .body(body)
                .map_err(|error| Box::new(error) as BoxError)
        })
    }
}

/// A client for OAuth requests. It uses the same TLS roots as the server
/// client and the filtered resolver.
fn oauth_client(
    policy: OAuthAddressPolicy,
    redirect: Policy,
) -> Result<reqwest::Client, OutsideError> {
    reqwest::Client::builder()
        .use_preconfigured_tls(tls_config()?)
        .no_proxy()
        .connect_timeout(CONNECT_LIMIT)
        .timeout(CALL_LIMIT)
        .redirect(redirect)
        .dns_resolver(Arc::new(FilteredResolver { policy }))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|_| OutsideError::Start)
}

/// Follow a redirect only to an address the policy allows, and only a few
/// times.
fn oauth_redirects(policy: OAuthAddressPolicy) -> Policy {
    Policy::custom(move |attempt: Attempt| {
        if !policy.allows_url(attempt.url()) {
            attempt.error(Refused::Address)
        } else if attempt.previous().len() >= MAX_REDIRECTS {
            attempt.error(Refused::Redirects)
        } else {
            attempt.follow()
        }
    })
}

/// Discovery and token requests for a server. Loopback servers may use
/// private addresses. Any other host may not, including the hosts that
/// discovered URLs point to.
pub(crate) async fn authorization_manager(url: &Url) -> Result<AuthorizationManager, OutsideError> {
    install_crypto();
    let policy = if is_loopback(url) {
        OAuthAddressPolicy::new(url).allowing_private_addresses()
    } else {
        OAuthAddressPolicy::new(url)
    };
    let client = OauthHttp {
        follow: oauth_client(policy, oauth_redirects(policy))?,
        stop: oauth_client(policy, Policy::none())?,
        policy,
    };
    AuthorizationManager::new_with_oauth_http_client(url.clone(), Arc::new(client))
        .await
        .map_err(|_| OutsideError::Start)
}

/// The platform verifier checks certificates with the system trust store.
#[cfg(not(target_os = "android"))]
fn tls_config() -> Result<rustls::ClientConfig, OutsideError> {
    use rustls_platform_verifier::ConfigVerifierExt;
    rustls::ClientConfig::with_platform_verifier().map_err(|_| OutsideError::Start)
}

/// Android's verifier needs a Java library of its own. The system
/// certificates are PEM files that every app can read.
#[cfg(target_os = "android")]
fn tls_config() -> Result<rustls::ClientConfig, OutsideError> {
    use rustls_pki_types::{CertificateDer, pem::PemObject};
    const FOLDERS: [&str; 2] = [
        "/apex/com.android.conscrypt/cacerts",
        "/system/etc/security/cacerts",
    ];
    let mut roots = rustls::RootCertStore::empty();
    // Newer systems keep the certificates in the first folder.
    for folder in FOLDERS {
        let Ok(files) = std::fs::read_dir(folder) else {
            continue;
        };
        for file in files.flatten() {
            let Ok(pem) = std::fs::read(file.path()) else {
                continue;
            };
            let certs: Vec<CertificateDer<'static>> =
                CertificateDer::pem_slice_iter(&pem).flatten().collect();
            let _ = roots.add_parsable_certificates(certs);
        }
        if !roots.is_empty() {
            break;
        }
    }
    if roots.is_empty() {
        return Err(OutsideError::Start);
    }
    Ok(rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// Environment names a child process keeps from the app's own environment.
#[cfg(all(windows, not(any(target_os = "android", target_os = "ios"))))]
const KEPT_ENV: &[&str] = &[
    "PATH",
    "SystemRoot",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "TEMP",
    "TMP",
];

#[cfg(all(not(windows), not(any(target_os = "android", target_os = "ios"))))]
const KEPT_ENV: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG"];

/// Start a local server program with a clean environment. The child gets no
/// shell and its error output is dropped. It ends when the connection does.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn spawn_program(
    program: &str,
    arguments: &[String],
    environment: &BTreeMap<String, String>,
) -> Result<rmcp::transport::child_process::TokioChildProcess, OutsideError> {
    use rmcp::transport::child_process::{TokioChildProcess, process_wrap::tokio::CommandWrap};
    use std::process::Stdio;

    let arguments = arguments.to_vec();
    let environment = environment.clone();
    let command = CommandWrap::with_new(program, move |command| {
        command.args(&arguments);
        command.env_clear();
        for name in KEPT_ENV {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.envs(&environment);
        command.kill_on_drop(true);
    });
    let (process, _stderr) = TokioChildProcess::builder(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .max_line_length(MAX_MESSAGE_BYTES)
        .spawn()
        .map_err(|_| OutsideError::Start)?;
    Ok(process)
}
