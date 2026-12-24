//! One conversation: what was said, in a file that only grows.
//!
//! Every step is written before the next one begins, so the app can vanish at any moment. What a
//! model gets is always the whole conversation from its last [`Record::Summary`] on, and nothing in
//! it is ever changed: providers keep what a request starts with, and refuse reasoning whose
//! history was edited.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::model::{Block, ProviderKind, Role, ToolCall, ToolResult, Turn, Usage};
use crate::plan::PlanStep;

const FORMAT: u32 = 1;
/// Pictures the agent looked at are kept, because the conversation has to stay as it was sent.
pub const MAX_BYTES: u64 = 96 * 1024 * 1024;
const MAX_LINE: u64 = 64 * 1024 * 1024;
const MAX_TITLE: usize = 80;
const ENDING: &str = "jsonl";

/// How a turn ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The model had nothing more to do.
    Finished,
    /// The user stopped it.
    Stopped,
    /// One of the limits was reached; it can go on when the user says so.
    Limit(LimitKind),
    /// `code` is a [`crate::model::ModelError::code`], or `conversation`; the message is in fixed
    /// words, never the provider's.
    Failed { code: String, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    Rounds,
    Time,
    Tokens,
    Cost,
    /// The same call failed again and again.
    Repeats,
    /// The conversation does not fit into the model any more, even in short.
    Context,
}

/// Who a message in the conversation comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    User,
    /// The program: tool results and what changed meanwhile.
    Program,
    Model,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Record {
    Start {
        format: u32,
        /// Seconds since 1970.
        at: u64,
    },
    Title {
        title: String,
    },
    /// The model from here on. Another provider cannot read the reasoning of the one before.
    Model {
        provider: ProviderKind,
        model: String,
    },
    /// A turn of the agent begins. Without its end, the program stopped in the middle.
    Begin {
        turn: String,
        at: u64,
    },
    Message {
        by: Speaker,
        message: Turn,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    Used {
        usage: Usage,
        /// In millionths of a dollar, when the price is known.
        cost: Option<u64>,
    },
    /// What came before in short. The model reads the conversation from here.
    Summary {
        text: String,
    },
    End {
        turn: String,
        outcome: Outcome,
    },
}

/// A conversation in the list of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub id: String,
    pub title: String,
    pub bytes: u64,
    pub interrupted: bool,
}

#[derive(Debug)]
pub struct Conversation {
    id: String,
    /// `None` for a conversation that is not kept, such as a helper's.
    file: Option<File>,
    bytes: u64,
    records: Vec<Record>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConversationError {
    #[error("the conversation could not be saved or read: {0}")]
    Io(#[from] io::Error),
    #[error("this conversation is full; start a new one")]
    Full,
    #[error("this file is not a conversation of this version")]
    Unknown,
}

pub type Result<T> = std::result::Result<T, ConversationError>;

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

/// An id is a file name: only what [`Conversation::create`] makes is accepted.
fn path(folder: &Path, id: &str) -> Result<PathBuf> {
    let plain = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit());
    if plain {
        Ok(folder.join(format!("{id}.{ENDING}")))
    } else {
        Err(ConversationError::Unknown)
    }
}

impl Conversation {
    /// A new conversation in `folder`.
    pub fn create(folder: &Path) -> Result<Conversation> {
        fs::create_dir_all(folder)?;
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut id = since.map_or(0, |since| since.as_nanos());
        let file = loop {
            let place = path(folder, &format!("{id:x}"))?;
            match OpenOptions::new().append(true).create_new(true).open(place) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => id += 1,
                file => break file?,
            }
        };
        let mut conversation = Conversation {
            id: format!("{id:x}"),
            file: Some(file),
            ..Conversation::unsaved()
        };
        conversation.add(Record::Start {
            format: FORMAT,
            at: now(),
        })?;
        Ok(conversation)
    }

    /// A conversation in memory only.
    pub fn unsaved() -> Conversation {
        Conversation {
            id: String::new(),
            file: None,
            bytes: 0,
            records: Vec::new(),
        }
    }

    /// Begins to save a conversation that was only in memory: the project got a folder.
    pub fn keep_in(&mut self, folder: &Path) -> Result<()> {
        if self.file.is_some() {
            return Ok(());
        }
        let mut kept = Conversation::create(folder)?;
        for record in self.records.drain(..) {
            // The new file has its own beginning.
            if !matches!(record, Record::Start { .. }) {
                kept.add(record)?;
            }
        }
        *self = kept;
        Ok(())
    }

    /// Reads a conversation and goes on with it. A last line that was cut off is dropped.
    pub fn open(folder: &Path, id: &str) -> Result<Conversation> {
        let place = path(folder, id)?;
        let (records, good) = read(&place)?;
        if !matches!(records.first(), Some(Record::Start { format: FORMAT, .. })) {
            return Err(ConversationError::Unknown);
        }
        let file = OpenOptions::new().append(true).open(&place)?;
        if file.metadata()?.len() > good {
            file.set_len(good)?;
        }
        let mut conversation = Conversation {
            id: id.to_owned(),
            file: Some(file),
            bytes: good,
            records,
        };
        conversation.close_open_calls()?;
        Ok(conversation)
    }

    /// The same conversation in memory only, for reading it on another thread.
    pub fn copy(&self) -> Conversation {
        Conversation {
            id: self.id.clone(),
            file: None,
            bytes: self.bytes,
            records: self.records.clone(),
        }
    }

    /// Everything a saved conversation holds, without touching it: somebody may be writing.
    pub fn peek(folder: &Path, id: &str) -> Result<Vec<Record>> {
        Ok(read(&path(folder, id)?)?.0)
    }

    /// Where the helpers of the conversation `id` are kept.
    pub fn helpers_folder(folder: &Path, id: &str) -> Result<PathBuf> {
        Ok(path(folder, id)?.with_extension("helpers"))
    }

    /// The conversations in `folder`, newest first.
    pub fn list(folder: &Path) -> Vec<Listed> {
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let listed = |entry: fs::DirEntry| {
            let place = entry.path();
            let id = place.file_stem()?.to_str()?.to_owned();
            if place.extension()? != ENDING || path(folder, &id).is_err() {
                return None;
            }
            let (records, bytes) = read(&place).ok()?;
            let conversation = Conversation {
                id: id.clone(),
                file: None,
                bytes,
                records,
            };
            Some(Listed {
                id,
                title: conversation.title(),
                bytes,
                interrupted: conversation.interrupted().is_some(),
            })
        };
        let mut found: Vec<Listed> = entries.flatten().filter_map(listed).collect();
        found.sort_by(|a, b| (b.id.len(), &b.id).cmp(&(a.id.len(), &a.id)));
        found
    }

    pub fn delete(folder: &Path, id: &str) -> Result<()> {
        fs::remove_file(path(folder, id)?)?;
        match fs::remove_dir_all(Conversation::helpers_folder(folder, id)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Writes a record down before anything is built on it.
    pub fn add(&mut self, record: Record) -> Result<()> {
        if let Some(file) = &mut self.file {
            let mut line = serde_json::to_vec(&record).map_err(io::Error::other)?;
            line.push(b'\n');
            let ends = matches!(record, Record::End { .. } | Record::Title { .. });
            // The end of a turn is always written, or it would look interrupted.
            if self.bytes + line.len() as u64 > MAX_BYTES && !ends {
                return Err(ConversationError::Full);
            }
            file.write_all(&line)?;
            file.sync_data()?;
            self.bytes += line.len() as u64;
        }
        self.records.push(record);
        Ok(())
    }

    /// The title, or the start of the first message.
    pub fn title(&self) -> String {
        let named = self.records.iter().rev().find_map(|record| match record {
            Record::Title { title } => Some(title.as_str()),
            _ => None,
        });
        let first = || {
            self.records.iter().find_map(|record| match record {
                Record::Message {
                    by: Speaker::User,
                    message,
                } => message.blocks.iter().find_map(|block| match block {
                    Block::Text(text) => Some(text.as_str()),
                    _ => None,
                }),
                _ => None,
            })
        };
        let title = named.or_else(first).unwrap_or_default();
        let line = title.lines().next().unwrap_or_default();
        line.chars().take(MAX_TITLE).collect()
    }

    /// The model that answered last.
    pub fn model(&self) -> Option<(ProviderKind, &str)> {
        self.records.iter().rev().find_map(|record| match record {
            Record::Model { provider, model } => Some((*provider, model.as_str())),
            _ => None,
        })
    }

    pub fn plan(&self) -> &[PlanStep] {
        let plan = self.records.iter().rev().find_map(|record| match record {
            Record::Plan { steps } => Some(steps.as_slice()),
            _ => None,
        });
        plan.unwrap_or_default()
    }

    /// The turn the program stopped in the middle of.
    pub fn interrupted(&self) -> Option<&str> {
        self.records.iter().rev().find_map(|record| match record {
            Record::Begin { turn, .. } => Some(Some(turn.as_str())),
            Record::End { .. } => Some(None),
            _ => None,
        })?
    }

    /// Tokens and money of the whole conversation.
    pub fn used(&self) -> (Usage, Option<u64>) {
        let mut all = (Usage::default(), None);
        for record in &self.records {
            if let Record::Used { usage, cost } = record {
                all.0 = sum(all.0, *usage);
                all.1 = match (all.1, *cost) {
                    (Some(before), Some(cost)) => Some(before + cost),
                    (before, cost) => before.or(cost),
                };
            }
        }
        all
    }

    /// What a model gets: everything since the last summary. Two messages of the same side in a row
    /// become one, as some providers demand.
    pub fn context(&self) -> Vec<Turn> {
        let summary = |record: &Record| matches!(record, Record::Summary { .. });
        let start = self.records.iter().rposition(summary).unwrap_or(0);
        let mut turns: Vec<Turn> = Vec::new();
        for record in &self.records[start..] {
            let message = match record {
                Record::Message { message, .. } => message.clone(),
                Record::Summary { text } => Turn::user(text.clone()),
                _ => continue,
            };
            match turns.last_mut() {
                Some(last) if last.role == message.role && message.role == Role::User => {
                    last.blocks.extend(message.blocks);
                }
                _ => turns.push(message),
            }
        }
        turns
    }

    /// A tool call without a result makes a conversation unusable. If the program stopped between
    /// the two, the result says so; the model has to look what happened.
    fn close_open_calls(&mut self) -> Result<()> {
        let open = open_calls(&self.records);
        if open.is_empty() {
            return Ok(());
        }
        let results = open.iter().map(|call| {
            Block::ToolResult(ToolResult {
                call_id: call.id.clone(),
                name: call.name.clone(),
                content: vec![Block::Text(
                    "The program was closed before the result was written down. Look whether it happened; do not simply repeat it.".to_owned(),
                )],
                is_error: true,
            })
        });
        let message = Turn {
            role: Role::User,
            blocks: results.collect(),
        };
        self.add(Record::Message {
            by: Speaker::Program,
            message,
        })
    }
}

pub(crate) fn sum(a: Usage, b: Usage) -> Usage {
    Usage {
        input: a.input + b.input,
        cached_input: a.cached_input + b.cached_input,
        cache_write: a.cache_write + b.cache_write,
        output: a.output + b.output,
    }
}

/// Calls of the last message of the model that have no result after it.
fn open_calls(records: &[Record]) -> Vec<ToolCall> {
    let last = records.iter().rposition(|record| {
        matches!(
            record,
            Record::Message {
                by: Speaker::Model,
                ..
            } | Record::Summary { .. }
        )
    });
    let Some(Record::Message { message, .. }) = last.map(|at| &records[at]) else {
        return Vec::new();
    };
    let later = records[last.unwrap_or(0)..].iter();
    let answered: Vec<&str> = later
        .filter_map(|record| match record {
            Record::Message { message, .. } => Some(&message.blocks),
            _ => None,
        })
        .flatten()
        .filter_map(|block| match block {
            Block::ToolResult(result) => Some(result.call_id.as_str()),
            _ => None,
        })
        .collect();
    let calls = message.blocks.iter().filter_map(|block| match block {
        Block::ToolCall(call) => Some(call),
        _ => None,
    });
    let open = calls.filter(|call| !answered.contains(&call.id.as_str()));
    open.cloned().collect()
}

/// The records of a file, and how many bytes of it are good.
fn read(path: &Path) -> io::Result<(Vec<Record>, u64)> {
    let mut lines = BufReader::new(File::open(path)?.take(MAX_BYTES + MAX_LINE));
    let (mut records, mut good) = (Vec::new(), 0);
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = lines.read_until(b'\n', &mut line)?;
        let whole = line.strip_suffix(b"\n");
        let Some(record) = whole.and_then(|line| serde_json::from_slice(line).ok()) else {
            return Ok((records, good));
        };
        records.push(record);
        good += count as u64;
    }
}
