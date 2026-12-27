//! The tools of an agent, defined once for the built-in chat, the MCP server and the command line.
//!
//! [`catalogue`] lists them with their schemas. [`Call::parse`] checks a request and says what kind
//! of effect it has, and [`Call::start`] carries it out on an open project. What takes long comes
//! back as [`Started::Work`], to run beside the session, or as [`Started::Job`], to wait for.
//!
//! An agent never calls these itself: [`policy::Policy`] stands in between.

mod apply;
mod catalogue;
mod check;
mod cited;
mod contact;
pub mod desk;
mod draft;
pub mod edit;
pub mod error;
pub mod export;
mod find;
mod graphic;
mod layers;
mod listen;
mod look;
mod page;
pub mod policy;
mod read;
mod reply;
mod schema;
mod smart;
mod speech;
pub mod time;
mod versions;
mod view;
mod watch;

pub use apply::MAX_EDITS;
pub use catalogue::{Call, Covered, DRAFT, Effect, OFFER, Tool, catalogue, coverage, reference};
pub use cited::Footage;
pub use error::{Code, Result, ToolError};
pub use reply::{Part, Reply};
pub use view::Question;

use error::PrivateFolders;
use reframe_media::CancelToken;
use reframe_session::state::EditorState;

/// Work that needs the session no more.
pub type Work = Box<dyn FnOnce(&CancelToken) -> Result<Reply> + Send>;

pub enum Started {
    Done(Reply),
    /// Run it on another thread.
    Work(Work),
    /// The session works on it. Poll the session, then ask [`Job::result`].
    Job(Job),
    /// Only the user can answer.
    Ask(Question),
}

/// A tool of the session that runs in the background; there is one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Smart,
    Transcription,
    Export,
}

impl Job {
    /// What came of it, or how far it is from 0 to 1.
    pub fn result(self, state: &EditorState) -> Result<Result<Reply>, f64> {
        let result = match self {
            Job::Smart => smart::result(state),
            Job::Transcription => smart::transcription(state),
            Job::Export => export::result(state),
        };
        result.map(|reply| reply.map_err(|error| PrivateFolders::of(state).hide(error)))
    }

    pub fn cancel(self, state: &mut EditorState) {
        // It may have finished just now, which is no mistake.
        let _ = match self {
            Job::Smart => state.cancel_smart(),
            Job::Transcription => state.cancel_transcription(),
            Job::Export => state.cancel_export(),
        };
    }
}
