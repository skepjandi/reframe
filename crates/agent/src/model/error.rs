//! What can go wrong. Fixed words only: an error is shown, logged and given to the agent, so it
//! never carries a response body, a header, an address or a key.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    #[error("the provider did not accept the key")]
    BadKey,
    /// A sign-in ran out or was taken back.
    #[error("the sign-in is no longer valid")]
    SignedOut,
    #[error("the usage limit of the plan is reached")]
    PlanLimit,
    #[error("this account cannot use its plan here")]
    PlanUnavailable,
    #[error("the provider account has no credit left")]
    NoCredit,
    #[error("the provider asks to wait before the next request")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the provider is overloaded")]
    Overloaded,
    #[error("the conversation is too long for this model")]
    ContextTooLong,
    /// The provider reported success but sent neither text nor a tool call.
    #[error("the model sent an empty answer")]
    Empty,
    #[error("the model declined to answer")]
    Refused,
    #[error("this model is not available with this key")]
    UnknownModel,
    #[error("the provider rejected the request")]
    BadRequest,
    #[error("the provider could not be reached")]
    Network,
    /// The answer had begun when the connection broke or the provider stopped sending.
    #[error("the answer was interrupted")]
    Interrupted,
    #[error("the provider's answer was not understood: {0}")]
    Protocol(&'static str),
    #[error("the provider's answer is too large: {0}")]
    TooLarge(&'static str),
    #[error("stopped")]
    Cancelled,
    #[error("the address is not usable: {0}")]
    Address(&'static str),
    /// Nothing was sent: the user did not agree to that, or took it back.
    #[error("the user has not allowed sending this")]
    NotAllowed,
}

impl ModelError {
    /// A stable word for each kind, for files and the interface.
    pub fn code(&self) -> &'static str {
        match self {
            ModelError::BadKey => "bad_key",
            ModelError::SignedOut => "signed_out",
            ModelError::PlanLimit => "plan_limit",
            ModelError::PlanUnavailable => "plan_unavailable",
            ModelError::NoCredit => "no_credit",
            ModelError::RateLimited { .. } => "rate_limited",
            ModelError::Overloaded => "overloaded",
            ModelError::ContextTooLong => "context_too_long",
            ModelError::Empty => "empty",
            ModelError::Refused => "declined",
            ModelError::UnknownModel => "unknown_model",
            ModelError::BadRequest => "bad_request",
            ModelError::Network => "offline",
            ModelError::Interrupted => "interrupted",
            ModelError::Protocol(_) => "not_understood",
            ModelError::TooLarge(_) => "too_large",
            ModelError::Cancelled => "stopped",
            ModelError::Address(_) => "bad_address",
            ModelError::NotAllowed => "not_allowed",
        }
    }

    /// Whether the same request may succeed if it is sent again.
    pub fn is_temporary(&self) -> bool {
        matches!(
            self,
            ModelError::RateLimited { .. }
                | ModelError::Overloaded
                | ModelError::Network
                | ModelError::Empty
        )
    }

    /// The meaning of an HTTP status that no provider-specific code explained.
    pub(crate) fn from_status(status: u16, retry_after: Option<Duration>) -> ModelError {
        match status {
            401 | 403 => ModelError::BadKey,
            402 => ModelError::NoCredit,
            404 => ModelError::UnknownModel,
            408 | 500 | 502 | 503 | 504 | 529 => ModelError::Overloaded,
            413 => ModelError::ContextTooLong,
            429 => ModelError::RateLimited { retry_after },
            _ => ModelError::BadRequest,
        }
    }
}
