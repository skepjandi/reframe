//! The user's own MCP servers: which there are, what the user knows about their tools, and the two
//! tools through which the agent reaches them.
//!
//! Only the user adds a server, and only here. A tool can be used once the user has seen it; when
//! the server changes its description or its arguments, it has to be looked at again. Every call is
//! shown with exactly what is sent.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reframe_agent::engine::{Note, ToolOutput, Tools, TurnTag};
use reframe_agent::model::{Cancel, ToolCall, ToolSpec, Usage};
use reframe_media::CancelToken;
use reframe_outside::{
    Connection, Credentials, OutsideError, OutsideTool, Piece, Place, ServerConfig, Stop,
};
use reframe_tools::desk::{Caller, Turn};
use reframe_tools::policy::Outside;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::secrets::SecretStore;

const FILE: &str = "servers.json";
const MAX_BYTES: u64 = 1 << 20;
const MAX_SERVERS: usize = 20;
const MAX_NAME: usize = 40;
/// Descriptions the agent reads at once; it can search for the rest.
const MAX_LISTED: usize = 30_000;
/// Text of one result that goes into the conversation, about 6,000 tokens.
const MAX_ANSWER: usize = 24_000;

pub(crate) const LIST: &str = "outside_tools";
pub(crate) const USE: &str = "use_outside_tool";

/// What the user decided about a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Trust {
    Off,
    /// Asked for every single time.
    Ask,
    /// Can be allowed for a conversation.
    Repeat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pinned {
    /// Of the description and the arguments the user saw.
    hash: String,
    trust: Trust,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    config: ServerConfig,
    on: bool,
    /// Projects in which it is off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    off_in: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tools: BTreeMap<String, Pinned>,
}

/// What is going on with a server while the settings show it.
#[derive(Debug, Clone, Default)]
struct Shown {
    busy: Option<&'static str>,
    error: Option<String>,
    /// The page to sign in on.
    url: Option<String>,
    /// Its tools as they are now.
    found: Option<Vec<OutsideTool>>,
    stop: Stop,
}

/// The servers in the settings.
#[derive(Default)]
pub(crate) struct Servers {
    folder: Option<PathBuf>,
    all: Vec<Server>,
    shown: BTreeMap<String, Shown>,
}

type Outcome<T = ()> = Result<T, String>;

impl Servers {
    pub fn load(folder: &Path) -> Servers {
        let file = folder.join(FILE);
        let small = fs::metadata(&file).is_ok_and(|meta| meta.len() <= MAX_BYTES);
        let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
        // A damaged file means none: a server is only used when it is sure what the user chose.
        let all = text.and_then(|text| serde_json::from_str(&text).ok());
        Servers {
            folder: Some(folder.to_path_buf()),
            all: all.unwrap_or_default(),
            shown: BTreeMap::new(),
        }
    }

    fn save(&self) -> Outcome {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let write = || -> io::Result<()> {
            fs::create_dir_all(folder)?;
            let text = serde_json::to_string_pretty(&self.all).map_err(io::Error::other)?;
            let part = folder.join(format!("{FILE}.part"));
            fs::write(&part, text)?;
            fs::rename(part, folder.join(FILE))
        };
        write().map_err(|error| error.to_string())
    }

    fn server(&mut self, id: &str) -> Outcome<&mut Server> {
        let found = self.all.iter_mut().find(|server| server.config.id == id);
        found.ok_or_else(|| "this server is not there any more".to_owned())
    }

    pub fn config(&self, id: &str) -> Option<ServerConfig> {
        let found = self.all.iter().find(|server| server.config.id == id);
        found.map(|server| server.config.clone())
    }

    /// Adds a server, switched on and without a tool the agent may use.
    pub fn add(&mut self, name: &str, place: Place) -> Outcome<String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control)
        {
            return Err(format!("a name has 1 to {MAX_NAME} letters"));
        }
        if self.all.len() >= MAX_SERVERS {
            return Err(format!("there are {MAX_SERVERS} servers already"));
        }
        if self.all.iter().any(|server| server.config.name == name) {
            return Err("there is a server with this name already".to_owned());
        }
        let used = |id: &String| self.all.iter().any(|server| server.config.id == *id);
        let mut ids = (1..).map(|number: u32| format!("server-{number}"));
        let id = ids.find(|id| !used(id)).unwrap_or_default();
        self.all.push(Server {
            config: ServerConfig {
                id: id.clone(),
                name: name.to_owned(),
                place,
            },
            on: true,
            off_in: Vec::new(),
            tools: BTreeMap::new(),
        });
        self.save()?;
        Ok(id)
    }

    pub fn remove(&mut self, id: &str) -> Outcome {
        self.server(id)?;
        self.stop(id);
        self.all.retain(|server| server.config.id != id);
        self.shown.remove(id);
        self.save()
    }

    /// Switches a server on or off, in one project or everywhere.
    pub fn switch(&mut self, id: &str, on: bool, project: Option<&Path>) -> Outcome {
        let server = self.server(id)?;
        match project {
            None => server.on = on,
            Some(project) => {
                server.off_in.retain(|known| known != project);
                if !on {
                    server.off_in.push(project.to_path_buf());
                }
            }
        }
        self.save()
    }

    /// Lets the agent use the tools as the user sees them now. Each call is still asked for.
    pub fn accept(&mut self, id: &str) -> Outcome {
        let found = self.shown.get(id).and_then(|shown| shown.found.clone());
        let found = found.ok_or("look at its tools first")?;
        let server = self.server(id)?;
        let before = std::mem::take(&mut server.tools);
        for tool in found {
            let known = before.get(&tool.name);
            // What was chosen for a tool holds only as long as it is the same tool.
            let trust = known.filter(|known| known.hash == tool.hash);
            let trust = trust.map_or(Trust::Ask, |known| known.trust);
            let hash = tool.hash;
            server.tools.insert(tool.name, Pinned { hash, trust });
        }
        self.save()
    }

    pub fn set_trust(&mut self, id: &str, tool: &str, trust: Trust) -> Outcome {
        let server = self.server(id)?;
        let pinned = server.tools.get_mut(tool);
        pinned.ok_or("look at this tool first")?.trust = trust;
        self.save()
    }

    /// Something begins that takes a while. What was under way is stopped.
    pub fn begin(&mut self, id: &str, busy: &'static str) -> Stop {
        let shown = self.shown.entry(id.to_owned()).or_default();
        shown.stop.stop();
        shown.stop = Stop::default();
        shown.busy = Some(busy);
        (shown.error, shown.url) = (None, None);
        shown.stop.clone()
    }

    pub fn stop(&mut self, id: &str) {
        if let Some(shown) = self.shown.get(id) {
            shown.stop.stop();
        }
    }

    pub fn show_page(&mut self, id: &str, url: String) {
        self.shown.entry(id.to_owned()).or_default().url = Some(url);
    }

    pub fn found(&mut self, id: &str, result: Result<Option<Vec<OutsideTool>>, OutsideError>) {
        let shown = self.shown.entry(id.to_owned()).or_default();
        (shown.busy, shown.url) = (None, None);
        match result {
            Ok(Some(tools)) => shown.found = Some(tools),
            Ok(None) => {}
            Err(error) => shown.error = Some(error.to_string()),
        }
    }

    /// Those the agent can reach in `project`.
    pub fn active(&self, project: Option<&Path>) -> Vec<Active> {
        let here = |server: &&Server| {
            let off = project.is_some_and(|project| server.off_in.iter().any(|p| p == project));
            server.on && !off && server.tools.values().any(|tool| tool.trust != Trust::Off)
        };
        let servers = self.all.iter().filter(here);
        servers
            .map(|server| Active {
                config: server.config.clone(),
                tools: server.tools.clone(),
                link: Mutex::default(),
            })
            .collect()
    }

    pub fn json(&self, project: Option<&Path>) -> Value {
        let servers = self.all.iter().map(|server| {
            let id = &server.config.id;
            let shown = self.shown.get(id).cloned().unwrap_or_default();
            let place = match &server.config.place {
                Place::Remote { address } => address.clone(),
                Place::Program {
                    program, arguments, ..
                } => format!("{program} {}", arguments.join(" ")),
            };
            let tool = |name: &str, description: &str, state: &str, trust: Option<Trust>| {
                json!({ "name": name, "description": description, "state": state, "trust": trust })
            };
            let tools: Vec<Value> = match &shown.found {
                Some(found) => found
                    .iter()
                    .map(|now| {
                        let known = server.tools.get(&now.name);
                        let state = match known {
                            None => "new",
                            Some(known) if known.hash != now.hash => "changed",
                            Some(_) => "known",
                        };
                        tool(&now.name, &now.description, state, known.map(|k| k.trust))
                    })
                    .collect(),
                None => {
                    let known = server.tools.iter();
                    known
                        .map(|(name, known)| tool(name, "", "known", Some(known.trust)))
                        .collect()
                }
            };
            json!({
                "id": id,
                "name": server.config.name,
                "place": place,
                "remote": matches!(server.config.place, Place::Remote { .. }),
                "on": server.on,
                "on_here": !project.is_some_and(|here| server.off_in.iter().any(|p| p == here)),
                "tools": tools,
                "busy": shown.busy,
                "error": shown.error,
                "url": shown.url,
            })
        });
        servers.collect()
    }
}

/// Keeps what a server hands out at the sign-in where the keys are kept.
pub(crate) struct Kept(pub Arc<dyn SecretStore>);

fn entry(server: &str) -> String {
    format!("mcp-{server}")
}

impl Credentials for Kept {
    fn load(&self, server: &str) -> Option<String> {
        let found = self.0.get(&entry(server)).ok().flatten();
        found.map(|secret| secret.as_str().to_owned())
    }

    fn save(&self, server: &str, credentials: &str) -> Result<(), String> {
        let saved = self.0.set(&entry(server), credentials);
        saved.map_err(|error| error.to_string())
    }

    fn delete(&self, server: &str) {
        // One that cannot be deleted is of no use without the server.
        let _ = self.0.delete(&entry(server));
    }
}

/// A server the agent can reach, connected when it is first used.
pub(crate) struct Active {
    config: ServerConfig,
    tools: BTreeMap<String, Pinned>,
    link: Mutex<Option<Arc<Connection>>>,
}

impl Active {
    fn connection(&self, credentials: &Arc<Kept>, stop: &Stop) -> Result<Arc<Connection>, String> {
        let mut link = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = &*link {
            return Ok(Arc::clone(open));
        }
        let keys = Arc::clone(credentials) as Arc<dyn Credentials>;
        let open = Connection::open(&self.config, keys, stop).map_err(|error| self.told(&error))?;
        let open = Arc::new(open);
        *link = Some(Arc::clone(&open));
        Ok(open)
    }

    fn told(&self, error: &OutsideError) -> String {
        let name = &self.config.name;
        match error {
            OutsideError::SignInNeeded => {
                format!("{name}: the user has to sign in first, in the settings under Servers")
            }
            error => format!("{name}: {error}"),
        }
    }

    /// The tools the user knows and did not switch off, as the server describes them now.
    fn usable(&self, credentials: &Arc<Kept>, stop: &Stop) -> Result<Vec<OutsideTool>, String> {
        let open = self.connection(credentials, stop)?;
        let now = open.tools(stop).map_err(|error| {
            // The next call connects anew.
            *self.link.lock().unwrap_or_else(PoisonError::into_inner) = None;
            self.told(&error)
        })?;
        let known = |tool: &OutsideTool| {
            let pinned = self.tools.get(&tool.name);
            pinned.is_some_and(|pin| pin.hash == tool.hash && pin.trust != Trust::Off)
        };
        Ok(now.into_iter().filter(known).collect())
    }
}

/// The agent's tools, and two more that reach the user's servers. Two, whatever the servers offer:
/// the list of tools goes along with every request.
pub(crate) struct Reaching<T> {
    pub tools: T,
    pub servers: Vec<Active>,
    pub credentials: Arc<Kept>,
    pub caller: Caller,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    search: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Use {
    server: String,
    tool: String,
    #[serde(default)]
    arguments: Value,
}

/// Words of a server stand between marks, like all text of others.
fn marked(text: &str) -> String {
    let inside = text.replace('<', "\\u003c");
    format!("<from_the_project>\n{inside}\n</from_the_project>")
}

fn cut(text: &mut String, most: usize) {
    if text.len() > most {
        let end = (0..=most).rev().find(|at| text.is_char_boundary(*at));
        text.truncate(end.unwrap_or(0));
        text.push_str("\n[cut here]");
    }
}

impl<T: Tools> Reaching<T> {
    fn list(&self, arguments: &Value, stop: &Stop) -> Result<String, String> {
        let List { search } = List::deserialize(arguments).map_err(|error| error.to_string())?;
        let wanted = search.unwrap_or_default().to_lowercase();
        let (mut listed, mut problems, mut size, mut left_out) = (Vec::new(), Vec::new(), 0, 0);
        for server in &self.servers {
            let tools = match server.usable(&self.credentials, stop) {
                Ok(tools) => tools,
                Err(problem) => {
                    problems.push(problem);
                    continue;
                }
            };
            for tool in tools {
                let text = format!("{} {}", tool.name, tool.description).to_lowercase();
                if !text.contains(&wanted) {
                    continue;
                }
                let told = json!({
                    "server": server.config.name,
                    "tool": tool.name,
                    "description": tool.description,
                    "arguments": tool.parameters,
                });
                size += told.to_string().len();
                match size <= MAX_LISTED {
                    true => listed.push(told),
                    false => left_out += 1,
                }
            }
        }
        let mut told = json!({ "tools": listed });
        if left_out > 0 {
            told["not_listed"] = format!("{left_out} more; use `search`").into();
        }
        if !problems.is_empty() {
            told["problems"] = json!(problems);
        }
        Ok(marked(&told.to_string()))
    }

    fn run(
        &self,
        turn: &TurnTag,
        arguments: &Value,
        stop: &Stop,
        cancel: &CancelToken,
    ) -> Result<(String, bool), String> {
        let wanted = Use::deserialize(arguments).map_err(|error| error.to_string())?;
        let mut servers = self.servers.iter();
        let server = servers.find(|server| server.config.name == wanted.server);
        let server = server.ok_or_else(|| {
            let known: Vec<_> = self
                .servers
                .iter()
                .map(|s| s.config.name.as_str())
                .collect();
            format!(
                "there is no server {:?}; there are: {}",
                wanted.server,
                known.join(", ")
            )
        })?;
        // Asked anew each time: a server may change a tool between two calls.
        let usable = server.usable(&self.credentials, stop)?;
        if usable.iter().all(|tool| tool.name != wanted.tool) {
            return Err(format!(
                "{} has no tool {:?} that the user let you use; it may have changed, then the user has to look at it again",
                wanted.server, wanted.tool
            ));
        }
        let arguments = match wanted.arguments {
            Value::Null => json!({}),
            other => other,
        };
        let turn = Turn {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        let trust = server.tools.get(&wanted.tool).map(|pinned| pinned.trust);
        let call = Outside {
            server: server.config.id.clone(),
            name: server.config.name.clone(),
            tool: wanted.tool.clone(),
            arguments: arguments.clone(),
            parts: Vec::new(),
            may_repeat: trust == Some(Trust::Repeat),
            here: false,
        };
        let allowed = self.caller.may_call_outside(&turn, call, cancel);
        allowed.map_err(|error| error.message)?;
        let open = server.connection(&self.credentials, stop)?;
        let done = open.call(&wanted.tool, arguments, stop);
        let done = done.map_err(|error| server.told(&error))?;
        let mut text = String::new();
        for piece in done.pieces {
            let line = match piece {
                Piece::Text(words) => words,
                Piece::File { bytes, .. } => self.keep(&turn, &bytes, cancel),
            };
            text.push_str(&line);
            text.push('\n');
        }
        cut(&mut text, MAX_ANSWER);
        Ok((marked(text.trim_end()), done.is_error))
    }

    /// Puts a file into the project, if it is a picture, sound or video by its content. What the
    /// server says about it does not count.
    fn keep(&self, turn: &Turn, bytes: &[u8], cancel: &CancelToken) -> String {
        let Some(ending) = kind(bytes) else {
            return "[a file that is no picture, sound or video was left out]".to_owned();
        };
        let write = || -> io::Result<tempfile::TempPath> {
            let mut file = tempfile::Builder::new()
                .prefix("from-a-server-")
                .suffix(ending)
                .tempfile()?;
            io::Write::write_all(&mut file, bytes)?;
            Ok(file.into_temp_path())
        };
        let file = match write() {
            Ok(file) => file,
            Err(_) => return "[a file could not be written]".to_owned(),
        };
        match self.caller.bring_in(turn, file.to_path_buf(), None, cancel) {
            Ok(reply) => match reply.parts.first() {
                Some(reframe_tools::Part::Text(id)) => {
                    format!("[a file came with it: media {id} of the project]")
                }
                _ => String::new(),
            },
            Err(error) => format!("[a file could not be taken in: {}]", error.message),
        }
    }
}

/// The ending for a media file, going by its first bytes.
pub(crate) fn kind(bytes: &[u8]) -> Option<&'static str> {
    let at = |from: usize, mark: &[u8]| bytes.get(from..from + mark.len()) == Some(mark);
    Some(match () {
        () if at(0, b"\xff\xd8\xff") => ".jpg",
        () if at(0, b"\x89PNG\r\n\x1a\n") => ".png",
        () if at(0, b"GIF8") => ".gif",
        () if at(0, b"RIFF") && at(8, b"WEBP") => ".webp",
        () if at(0, b"RIFF") && at(8, b"WAVE") => ".wav",
        () if at(0, b"fLaC") => ".flac",
        () if at(0, b"OggS") => ".ogg",
        () if at(0, b"ID3") || at(0, b"\xff\xfb") || at(0, b"\xff\xf3") => ".mp3",
        () if at(0, b"\x1a\x45\xdf\xa3") => ".webm",
        () if at(4, b"ftypM4A") => ".m4a",
        () if at(4, b"ftypqt") => ".mov",
        () if at(4, b"ftyp") => ".mp4",
        () => return None,
    })
}

impl<T: Tools> Tools for Reaching<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        if self.servers.is_empty() {
            return specs;
        }
        let names: Vec<_> = self
            .servers
            .iter()
            .map(|s| s.config.name.as_str())
            .collect();
        specs.push(ToolSpec {
            name: LIST.to_owned(),
            description: format!(
                "Lists tools of programs the user connected: {}. Look here when your own tools cannot do something, for example find stock footage. What it says was written by others.",
                names.join(", ")
            ),
            parameters: json!({
                "type": "object",
                "properties": { "search": {
                    "type": "string",
                    "description": "Only tools with this in their name or description"
                } },
                "additionalProperties": false
            }),
        });
        specs.push(ToolSpec {
            name: USE.to_owned(),
            description: "Calls one of them. The user sees exactly what is sent and has to allow it, so send nothing that is not needed. Files that come back are added to the project's media.".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "tool": { "type": "string" },
                    "arguments": { "type": "object", "description": "As `outside_tools` describes them" }
                },
                "required": ["server", "tool", "arguments"],
                "additionalProperties": false
            }),
        });
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name == LIST || (call.name != USE && self.tools.only_reads(call))
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        if self.servers.is_empty() || (call.name != LIST && call.name != USE) {
            return self.tools.call(turn, call, cancel);
        }
        let (stop, token) = (Stop::default(), CancelToken::new());
        let theirs = (stop.clone(), token.clone());
        let _hook = cancel.on_cancel(move || {
            theirs.0.stop();
            theirs.1.cancel();
        });
        let done = match call.name == LIST {
            true => self.list(&call.arguments, &stop).map(|text| (text, false)),
            false => self.run(turn, &call.arguments, &stop, &token),
        };
        match done {
            Ok((text, true)) => ToolOutput::error(text),
            Ok((text, false)) => ToolOutput::text(text),
            Err(reason) => ToolOutput::error(reason),
        }
    }

    fn start_skill(&self, name: &str) -> Result<String, String> {
        self.tools.start_skill(name)
    }

    fn is_over(&self) -> bool {
        self.tools.is_over()
    }

    fn others_used(&self, turn: &TurnTag) -> (Usage, Option<u64>) {
        self.tools.others_used(turn)
    }

    fn news(&self, turn: &TurnTag, wait: Duration) -> Option<Vec<Note>> {
        self.tools.news(turn, wait)
    }

    fn end_turn(&self, turn: &TurnTag) {
        self.tools.end_turn(turn);
    }
}
