//! Starts an MCP client session over a transport.

use std::error::Error;

use rmcp::model::{ClientCapabilities, ClientConfig, Implementation, ProtocolVersion};
use rmcp::service::{ClientInitializeError, RunningService};
use rmcp::transport::streamable_http_client::AuthRequiredError;
use rmcp::transport::{AuthError, IntoTransport};
use rmcp::{ClientHandler, ClientLifecycleMode, RoleClient, serve_client_with_lifecycle};

use crate::error::OutsideError;

/// The client side of one server. It asks for nothing else: no roots, no
/// elicitation.
pub(crate) struct Handler;

impl ClientHandler for Handler {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("reframe", env!("CARGO_PKG_VERSION")),
        )
    }
}

/// A running session with one server.
pub(crate) type Session = RunningService<RoleClient, Handler>;

/// Start a session. The newest protocol version the server knows wins.
pub(crate) async fn serve<T, E, A>(transport: T) -> Result<Session, OutsideError>
where
    T: IntoTransport<RoleClient, E, A>,
    E: Error + Send + Sync + 'static,
{
    let lifecycle = ClientLifecycleMode::Auto {
        preferred_versions: vec![
            ProtocolVersion::LATEST,
            ProtocolVersion::V_2025_11_25,
            ProtocolVersion::V_2025_06_18,
        ],
        legacy_version: None,
    };
    serve_client_with_lifecycle(Handler, transport, lifecycle)
        .await
        .map_err(start_error)
}

fn start_error(error: ClientInitializeError) -> OutsideError {
    match error {
        ClientInitializeError::TransportError { error, .. } if sign_in_needed(&error) => {
            OutsideError::SignInNeeded
        }
        ClientInitializeError::TransportError { .. }
        | ClientInitializeError::ConnectionClosed(_)
        | ClientInitializeError::Cancelled => OutsideError::Unreachable,
        _ => OutsideError::Protocol("the server did not start a session"),
    }
}

/// True when the error chain says the server wants a sign-in first.
pub(crate) fn sign_in_needed(error: &(dyn Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(item) = current {
        if item.is::<AuthRequiredError>()
            || matches!(
                item.downcast_ref::<AuthError>(),
                Some(AuthError::AuthorizationRequired)
            )
        {
            return true;
        }
        current = item.source();
    }
    false
}
