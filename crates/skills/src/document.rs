//! One `SKILL.md`. Small mistakes are forgiven and noted; what is missing or too large is not.

use crate::folder::Refusal;
use crate::front::{self, Value};

pub const MAX_NAME: usize = 64;
pub const MAX_DESCRIPTION: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub name: String,
    /// What it is good for and when to use it, on one line.
    pub description: String,
    pub license: Option<String>,
    /// What it needs, in the words of its author.
    pub compatibility: Option<String>,
    /// The tools it says it uses.
    pub tools: Vec<String>,
    /// Only the user starts it; the model is not told about it.
    pub manual: bool,
    /// It belongs to reframe: [`crate::install`] put it there.
    pub ours: bool,
    pub body: String,
    /// Mistakes that were forgiven, for whoever wrote it.
    pub notes: Vec<String>,
}

impl Document {
    /// Reads the text of a `SKILL.md`. `folder` is the name of its folder, if it has one.
    pub fn parse(text: &str, folder: Option<&str>) -> Result<Document, Refusal> {
        let (front, body) = front::split(text).ok_or(Refusal::NoFront)?;
        let fields = front::parse(front);
        let text = |name: &str| match fields.get(name) {
            Some(Value::Text(text)) if !text.trim().is_empty() => Some(text.trim().to_owned()),
            _ => None,
        };
        let metadata = |name: &str| match fields.get("metadata") {
            Some(Value::Map(map)) => map.get(name).cloned(),
            _ => None,
        };
        let mut notes = Vec::new();

        let written = text("name").or_else(|| folder.map(str::to_owned));
        let written = written.ok_or(Refusal::BadName)?;
        let name = tidy(&written).ok_or(Refusal::BadName)?;
        if name != written {
            notes.push(format!(
                "a name has small letters, digits and single hyphens; read as {name}"
            ));
        }
        if folder.is_some_and(|folder| folder != name) {
            notes.push("the folder should have the name of the skill".to_owned());
        }

        let description = text("description").ok_or(Refusal::NoDescription)?;
        let mut description = one_line(&description);
        if description.chars().count() > MAX_DESCRIPTION {
            description = description.chars().take(MAX_DESCRIPTION).collect();
            notes.push(format!(
                "the description is cut after {MAX_DESCRIPTION} letters"
            ));
        }

        let tools = match fields.get("allowed-tools") {
            Some(Value::Text(text)) => split_tools(text),
            Some(Value::List(list)) => list.iter().flat_map(|text| split_tools(text)).collect(),
            _ => Vec::new(),
        };
        let yes = |text: Option<String>| text.is_some_and(|text| text.eq_ignore_ascii_case("true"));
        Ok(Document {
            name,
            description,
            license: text("license").map(|text| one_line(&text)),
            compatibility: text("compatibility").map(|text| one_line(&text)),
            tools,
            manual: yes(text("disable-model-invocation")),
            ours: metadata("from").is_some_and(|from| from == "reframe"),
            body: body.trim().to_owned(),
            notes,
        })
    }
}

/// `Read Bash(git:*)`, with spaces or commas. What stands in brackets is one tool.
fn split_tools(text: &str) -> Vec<String> {
    let mut depth = 0_u32;
    let parts = text.split(|letter: char| {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && (letter.is_whitespace() || letter == ',')
    });
    parts
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name as the format wants it: `My Skill` is `my-skill`.
fn tidy(name: &str) -> Option<String> {
    let mut out = String::new();
    for letter in name.trim().chars() {
        match letter {
            'a'..='z' | '0'..='9' => out.push(letter),
            'A'..='Z' => out.push(letter.to_ascii_lowercase()),
            '-' | '_' | ' ' => {
                if !out.is_empty() && !out.ends_with('-') {
                    out.push('-');
                }
            }
            _ => return None,
        }
    }
    let name = out.trim_end_matches('-');
    (!name.is_empty() && name.len() <= MAX_NAME).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_mistakes_are_forgiven_and_noted() {
        let text = "---\nname: My_Skill \ndescription: |\n  Cuts.\n  Use when: cutting\nallowed-tools: Read, Bash(git log:*) look\ndisable-model-invocation: true\n---\n\n# Do it\n";
        let skill = Document::parse(text, Some("other")).unwrap();
        assert_eq!(skill.name, "my-skill");
        assert_eq!(skill.description, "Cuts. Use when: cutting");
        assert_eq!(skill.tools, ["Read", "Bash(git log:*)", "look"]);
        assert!(skill.manual && !skill.ours);
        assert_eq!(skill.body, "# Do it");
        assert_eq!(skill.notes.len(), 2);
    }

    #[test]
    fn a_name_can_come_from_the_folder_and_nothing_else_is_guessed() {
        let named = |name: &str| format!("---\nname: {name}\ndescription: d\n---\n");
        let text = "---\ndescription: d\n---\n";
        assert_eq!(Document::parse(text, Some("cuts")).unwrap().name, "cuts");
        assert_eq!(Document::parse(text, None), Err(Refusal::BadName));
        for bad in ["../../etc", "a/b", "a\\b", ".", "--", "é", &"a".repeat(65)] {
            assert_eq!(
                Document::parse(&named(bad), None),
                Err(Refusal::BadName),
                "{bad}"
            );
        }
        let without = "---\nname: a\n---\nText";
        assert_eq!(Document::parse(without, None), Err(Refusal::NoDescription));
        assert_eq!(Document::parse("# Just text", None), Err(Refusal::NoFront));
    }
}
