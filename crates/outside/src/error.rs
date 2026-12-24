/// Why a server could not be used. Messages carry no server text, so nothing a server sends can leak into logs or the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OutsideError {
    #[error("the server address is not allowed: {0}")]
    NotAllowedAddress(&'static str),
    #[error("the server could not be reached")]
    Unreachable,
    #[error("the server needs sign-in")]
    SignInNeeded,
    #[error("sign-in failed: {0}")]
    SignInFailed(&'static str),
    #[error("the server could not be started")]
    Start,
    #[error("the server broke the protocol: {0}")]
    Protocol(&'static str),
    #[error("too large: {0}")]
    TooLarge(&'static str),
    #[error("the server has no such tool")]
    UnknownTool,
    #[error("the server took too long")]
    TooSlow,
    #[error("stopped")]
    Stopped,
    #[error("this server cannot run on this device")]
    NotOnThisDevice,
}
