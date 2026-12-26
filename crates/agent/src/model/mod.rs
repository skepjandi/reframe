//! A streamed, tool-using conversation with the user's own model provider.
//!
//! Every adapter turns the same [`Request`] into its provider's wire format and the answer back into
//! [`ModelEvent`]s and one [`Answer`]. Calls block, so they run on a worker thread; [`Cancel`] stops
//! one from any other thread at once.
//!
//! Three rules hold for every adapter:
//! * **Opaque items go back unchanged.** Providers reject or drop altered reasoning, so
//!   [`ProviderItem`] keeps the exact bytes.
//! * **No text from the network in an error**, and never the key: [`ModelError`] carries fixed words.
//! * **A request is repeated only before the first event** ([`stream_with_retry`]). A tool is never run
//!   again because a stream broke.

mod anthropic;
mod calls;
mod cancel;
mod compatible;
mod endpoint;
mod error;
pub(crate) mod file;
mod gemini;
pub(crate) mod http;
mod key;
mod openai;
mod pace;
mod page;
mod quirks;
mod retry;
pub(crate) mod sse;
#[cfg(test)]
pub(crate) mod testing;
mod types;

pub use anthropic::{ANTHROPIC_ENDPOINT, Anthropic};
pub use cancel::{Cancel, Hooked};
pub use compatible::OpenAiCompatible;
pub use endpoint::Endpoint;
pub use error::ModelError;
pub use file::{File, fetch_file};
pub use gemini::{GEMINI_ENDPOINT, Gemini};
pub use http::traffic;
pub use key::ApiKey;
pub use openai::{OPENAI_ENDPOINT, OpenAi};
pub use pace::Paced;
pub use page::fetch_text;
pub use retry::stream_with_retry;
pub use types::{
    Answer, Block, Capabilities, Effort, Media, ModelEvent, ModelInfo, ProviderItem, ProviderKind,
    Request, Role, StopReason, ToolCall, ToolResult, ToolSpec, Turn, Usage,
};

pub type Result<T> = std::result::Result<T, ModelError>;

/// The most tool calls one answer may ask for.
pub const MAX_TOOL_CALLS: usize = 64;
/// The most bytes of arguments one tool call may carry.
pub const MAX_ARGUMENT_BYTES: usize = 1024 * 1024;
/// The most bytes one answer may take on the wire.
pub const MAX_ANSWER_BYTES: u64 = 32 * 1024 * 1024;

/// A model provider the user set up.
pub trait Provider: Send + Sync {
    fn kind(&self) -> ProviderKind;

    /// Sends `request` and reports the answer as it arrives. Returns when the answer is complete.
    ///
    /// # Errors
    /// [`ModelError::Cancelled`] soon after `cancel` fires; any other [`ModelError`] when the provider
    /// cannot answer or its answer breaks a limit. Events reported before an error stay valid text,
    /// but no tool call of a failed answer may be run.
    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer>;

    /// The models this key can use, as the provider lists them now.
    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>>;
}
