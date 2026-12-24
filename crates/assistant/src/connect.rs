//! The switch that lets other programs of this computer into the open project.

use std::path::Path;

use reframe_mcp::{Live, Token};
use reframe_tools::desk::Desk;
use reframe_tools::policy::{Mode, Policy};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Connection {
    live: Option<(Live, Token)>,
    error: Option<String>,
}

impl Connection {
    /// Opens or closes the port. `folder` keeps the token.
    pub fn set(&mut self, on: bool, desk: &mut Desk, folder: Option<&Path>) {
        self.error = None;
        if !on {
            self.live = None;
            return;
        }
        let Some(folder) = folder.filter(|_| self.live.is_none()) else {
            return;
        };
        let caller = desk.seat("connected", Policy::new(Mode::Edit));
        let opened = Token::load(folder)
            .map_err(|error| error.to_string())
            .and_then(|token| {
                let live = Live::start(&caller, &token).map_err(|error| error.to_string())?;
                Ok((live, token))
            });
        match opened {
            Ok(live) => self.live = Some(live),
            Err(error) => self.error = Some(error),
        }
    }

    /// Locks out every program that knows the token.
    pub fn renew(&mut self, desk: &mut Desk, folder: &Path) {
        self.live = None;
        match Token::renew(folder) {
            Ok(_) => self.set(true, desk, Some(folder)),
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub fn json(&self) -> Value {
        let Some((live, token)) = &self.live else {
            return json!({ "available": true, "on": false, "error": self.error });
        };
        let (url, token) = (live.url(), token.reveal());
        json!({
            "available": true,
            "on": true,
            "url": url,
            "token": token,
            "commands": [
                { "client": "Claude Code", "command": format!("claude mcp add --transport http reframe {url} --header \"Authorization: Bearer {token}\"") },
                { "client": "Gemini CLI", "command": format!("gemini mcp add --transport http reframe {url} --header \"Authorization: Bearer {token}\"") },
            ],
        })
    }
}
