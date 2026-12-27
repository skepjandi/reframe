//! The switch that lets other programs of this computer into the open project.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reframe_agent::engine::TurnTag;
use reframe_agent::model::Cancel;
use reframe_mcp::{Extra, Live, Outcome, Token};
use reframe_media::CancelToken;
use reframe_tools::desk::{Caller, Desk, Turn};
use reframe_tools::policy::{Mode, Policy};
use reframe_tools::{Reply, ToolError};
use serde_json::{Value, json};

use crate::making::{ForAgent, MAKE, Works, for_agent, spec};

#[derive(Default)]
pub struct Connection {
    live: Option<(Live, Token)>,
    error: Option<String>,
}

/// What makes media now, and for which project. The assistant keeps it up to date.
#[derive(Clone, Default)]
pub struct Makers(Arc<Mutex<Option<(Works, PathBuf)>>>);

impl Makers {
    pub fn set(&self, works: &Works, project: Option<&Path>) {
        let now = project.map(|project| (works.clone(), project.to_path_buf()));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }

    fn get(&self) -> Option<(Works, PathBuf)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The tool that makes media, for a program that comes in with `caller`.
    pub fn for_others(&self, caller: &Caller) -> Arc<dyn Extra> {
        Arc::new(ForOthers {
            makers: self.clone(),
            caller: caller.clone(),
        })
    }
}

struct ForOthers {
    makers: Makers,
    caller: Caller,
}

impl Extra for ForOthers {
    fn tools(&self) -> Vec<(String, String, Value)> {
        let works = self.makers.get().map(|(works, _)| works);
        let works = works.filter(|works| !for_agent(works).is_empty());
        let spec = works.map(|works| spec(&works));
        let tools = spec.map(|spec| (spec.name, spec.description, spec.parameters));
        tools.into_iter().collect()
    }

    fn call(
        &self,
        turn: &Turn,
        name: &str,
        arguments: &Value,
        token: &CancelToken,
    ) -> Option<Outcome> {
        let (works, project) = self.makers.get().filter(|_| name == MAKE)?;
        let studio = ForAgent {
            works,
            project,
            caller: self.caller.clone(),
        };
        let turn = TurnTag {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        let cancel = Cancel::new();
        let (done, over) = std::sync::mpsc::channel::<()>();
        let made = std::thread::scope(|scope| {
            // A request that is under way is only stopped by the other kind.
            let theirs = &cancel;
            scope.spawn(move || {
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    over.recv_timeout(Duration::from_millis(100))
                {
                    if token.is_cancelled() {
                        theirs.cancel();
                    }
                }
            });
            let made = studio.run(&turn, arguments, &cancel, token);
            drop(done);
            made
        });
        Some(made.map(Reply::text).map_err(ToolError::invalid))
    }
}

impl Connection {
    /// Opens or closes the port. `folder` keeps the token.
    pub fn set(&mut self, on: bool, desk: &mut Desk, folder: Option<&Path>, makers: &Makers) {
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
                let live = Live::start(&caller, &token, Some(&makers.for_others(&caller)));
                let live = live.map_err(|error| error.to_string())?;
                Ok((live, token))
            });
        match opened {
            Ok(live) => self.live = Some(live),
            Err(error) => self.error = Some(error),
        }
    }

    /// Locks out every program that knows the token.
    pub fn renew(&mut self, desk: &mut Desk, folder: &Path, makers: &Makers) {
        self.live = None;
        match Token::renew(folder) {
            Ok(_) => self.set(true, desk, Some(folder), makers),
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
