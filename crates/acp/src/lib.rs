//! Lets the user's own agent (Claude Code, Codex, Gemini CLI, opencode, or any other that speaks the
//! [Agent Client Protocol](https://agentclientprotocol.com)) work in the open project.
//!
//! The agent is a separate program with its own sign-in, which reframe never sees. It reaches the
//! project only through reframe's MCP server. It is offered no files and no terminal, and it is
//! started in an empty folder: agents read instructions, settings and even commands to run from the
//! folder they start in, and a project can come from somebody else.

mod known;
mod session;
mod steps;

pub use known::{Command, Found, Places, State, find};
pub use session::{
    Choice, Ending, Endpoint, News, OutsideAgent, Permission, PermissionKind, PermissionOption,
    Setting, SlashCommand, Start,
};
