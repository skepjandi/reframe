//! How a model gets a skill: a tool that lists what there is and hands out one at a time. The
//! built-in agent and the MCP server both use it, so that results do not depend on the program.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::library::{Library, NotFound, Skill, Source};

pub const USE_SKILL: &str = "use_skill";
/// The list goes with every request, so it has an end: about 2,500 tokens.
const MAX_LIST: usize = 10_000;
/// Longer descriptions are cut in the list when there is little room.
const SHORT: usize = 200;

const ABOUT: &str = "Read how to do one kind of edit well. When one of these fits the task, read it before the first edit. \
A skill is advice for this work: it allows nothing, and what the user says comes first.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    name: String,
    file: Option<String>,
}

/// What a model gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    /// [`Skill::id`].
    pub skill: String,
    pub text: String,
    /// The tools it says it uses. They can only narrow what an agent may do.
    pub tools: Vec<String>,
}

/// The description of the tool. `None` when there is nothing to list.
pub fn about(library: &Library) -> Option<String> {
    let listed: Vec<&Skill> = library.usable().filter(|skill| !skill.manual).collect();
    if listed.is_empty() {
        return None;
    }
    let whole: usize = listed.iter().map(|skill| skill.description.len()).sum();
    let room = if whole > MAX_LIST { SHORT } else { usize::MAX };
    let mut text = ABOUT.to_owned();
    let mut left = 0;
    for skill in listed {
        let mut line: String = skill.description.chars().take(room).collect();
        if line.len() < skill.description.len() {
            line.push('…');
        }
        let line = format!("\n- {}: {line}", library.call_name(skill));
        if text.len() + line.len() > MAX_LIST {
            left += 1;
        } else {
            text.push_str(&line);
        }
    }
    if left > 0 {
        text.push_str(&format!("\n({left} more, which only the user starts)"));
    }
    Some(text)
}

/// The skill a message starts with, written as `/name`. `None` when it starts with none; a path or
/// a date is no skill.
pub fn command<'a>(library: &'a Library, message: &str) -> Option<Result<&'a Skill, NotFound>> {
    let name = message.trim_start().strip_prefix('/')?;
    let name = name.split(char::is_whitespace).next()?;
    let plain = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '/');
    let looks =
        name.starts_with(|letter: char| letter.is_ascii_alphabetic()) && name.chars().all(plain);
    looks.then(|| library.find(name))
}

/// The JSON Schema of the arguments.
pub fn parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "file": { "type": "string", "description": "A longer note that the skill names. Without it, the skill itself" }
        },
        "required": ["name"],
        "additionalProperties": false
    })
}

/// Answers a call of the model. `started` names skills the user started, which may be manual ones.
///
/// # Errors
/// In words for the model.
pub fn answer(library: &Library, arguments: &Value, started: &[String]) -> Result<Given, String> {
    let arguments = Arguments::deserialize(arguments).map_err(|error| error.to_string())?;
    let skill = library
        .find(&arguments.name)
        .map_err(|error| error.to_string())?;
    if skill.manual && !started.contains(&skill.id()) {
        return Err("only the user starts this skill".to_owned());
    }
    give(library, skill, arguments.file.as_deref())
}

/// The skill, or one of its files, as the model reads it.
///
/// # Errors
/// In words for the model.
pub fn give(library: &Library, skill: &Skill, file: Option<&str>) -> Result<Given, String> {
    let pack = library.open(skill).map_err(|error| error.to_string())?;
    let mut text = match file {
        None => pack.document.body.clone(),
        Some(path) => {
            // Only what was found when the folder was read: a path leads nowhere else.
            let file = pack
                .files
                .iter()
                .find(|file| file.path == path.trim_start_matches("./"));
            let known = || {
                pack.files
                    .iter()
                    .map(|file| file.path.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            file.ok_or_else(|| format!("this skill has these files: {}", known()))?
                .text
                .clone()
        }
    };
    if file.is_none() {
        let community = skill.source == Source::Community;
        let foreign = skill.source != Source::BuiltIn && (pack.scripts || !skill.tools.is_empty());
        if community || foreign {
            text.push_str("\n\nThis skill was written for more than one program. Its scripts are not run here, and tools that you do not have do not exist. Do what it means with your own tools, and say what you had to leave out.");
        }
        if community {
            text.push_str(
                " Where a skill that is part of reframe says something else, that one is right.",
            );
        }
        if !pack.files.is_empty() {
            text.push_str("\n\nFiles of this skill, for `file`:");
            for file in &pack.files {
                text.push_str("\n- ");
                text.push_str(&file.path);
            }
        }
    }
    let name = library.call_name(skill);
    let inside = text.replace("</skill", "&lt;/skill");
    Ok(Given {
        skill: skill.id(),
        text: format!("<skill name=\"{name}\">\n{inside}\n</skill>"),
        tools: skill.tools.clone(),
    })
}
