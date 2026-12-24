//! Size and time limits for everything a server sends. Each one stops a
//! hostile server from using all memory or holding the agent forever.

use std::time::Duration;

/// Tools one server may list. Past this the model cannot use them well.
pub(crate) const MAX_TOOLS: usize = 128;
/// Description plus schema of one tool. Keeps the tool list small in a prompt.
pub(crate) const MAX_TOOL_BYTES: usize = 64 * 1024;
/// Text in one result. Longer text is cut and marked.
pub(crate) const MAX_TEXT_BYTES: usize = 1024 * 1024;
/// Decoded file bytes in one result.
pub(crate) const MAX_FILE_BYTES: usize = 50 * 1024 * 1024;
/// Largest OAuth reply body read.
pub(crate) const MAX_OAUTH_BYTES: usize = 1024 * 1024;
/// Largest message from a server: one stdio line or one HTTP body. Sized for
/// a 50 MiB file as base64 plus text and JSON overhead.
pub(crate) const MAX_MESSAGE_BYTES: usize = 80 * 1024 * 1024;
/// Time to start a server and finish its handshake.
pub(crate) const CONNECT_LIMIT: Duration = Duration::from_secs(20);
/// Time for one call or one tool listing.
pub(crate) const CALL_LIMIT: Duration = Duration::from_secs(120);
/// Time the user has to finish signing in.
pub(crate) const SIGN_IN_LIMIT: Duration = Duration::from_secs(300);
/// How often waiting code checks a stop flag.
pub(crate) const POLL: Duration = Duration::from_millis(50);
