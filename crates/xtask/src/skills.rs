//! `cargo xtask skills`: copies the skills of others that reframe brings along from where they are
//! written, and packs them into the one file that the app contains and later loads newer ones from.
//! What it changes is instructions for the agent: read the diff before it is merged.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use reframe_skills::{Community, Entry, FORMAT};
use serde::Deserialize;

use crate::build::{host_tool, io_error};
use crate::error::XtaskError;

pub const FOLDER: &str = "crates/skills/community";
const SOURCES: &str = "sources.toml";
pub const PACKED: &str = "crates/skills/community.json";
const MAIN: &str = "SKILL.md";
pub const NOTICE: &str = "LICENSE";
const LICENSE: &str = "MIT";
/// Stands in every copy of that licence.
const GRANT: &str = "Permission is hereby granted, free of charge";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    skill: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    name: String,
    /// `owner/name` on GitHub.
    repository: String,
    /// Where the skill is in there.
    folder: String,
    /// What is copied besides `SKILL.md`. A new file is only taken when somebody adds it here.
    #[serde(default)]
    files: Vec<String>,
    /// Left out: lines that begin like this, and for a heading its whole section.
    #[serde(default)]
    cut: Vec<String>,
}

fn problem(message: impl Into<String>) -> XtaskError {
    XtaskError::Skills(message.into())
}

/// Loads the newest texts, or with `offline` only packs what is in the folder.
pub fn run(root: &Path, offline: bool) -> Result<(), XtaskError> {
    let before = packed(root)?;
    let next = if offline {
        from_folder(root)?
    } else {
        let next = from_authors(root, &before)?;
        for entry in &next.skills {
            write_entry(&root.join(FOLDER).join(&entry.name), entry)?;
        }
        next
    };
    let changes = before.changes(&next);
    let path = root.join(PACKED);
    std::fs::write(&path, text_of(&next)?).map_err(io_error(&path))?;
    if changes.is_empty() {
        println!("all skills are up to date (revision {})", next.revision);
    } else {
        println!("revision {}: {}", next.revision, changes.join(", "));
    }
    Ok(())
}

/// The packed file as it is; an empty one when there is none yet.
pub fn packed(root: &Path) -> Result<Community, XtaskError> {
    let path = root.join(PACKED);
    match std::fs::read_to_string(&path) {
        Ok(text) => Community::parse(&text).map_err(|error| problem(error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Community::default()),
        Err(error) => Err(io_error(&path)(error)),
    }
}

/// What the packed file has to be for the texts in the folder.
pub fn from_folder(root: &Path) -> Result<Community, XtaskError> {
    let before = packed(root)?;
    let mut skills = Vec::new();
    for source in sources(root)? {
        let known = before.skills.iter().find(|old| old.name == source.name);
        let known = known.ok_or_else(|| {
            problem(format!(
                "{} was never loaded; run without --offline",
                source.name
            ))
        })?;
        let folder = root.join(FOLDER).join(&source.name);
        let read = |file: &str| {
            let path = folder.join(file);
            let text = std::fs::read_to_string(&path).map_err(io_error(&path))?;
            Ok(text.replace("\r\n", "\n"))
        };
        skills.push(entry(&source, known.commit.clone(), read)?);
    }
    next(&before, skills)
}

fn from_authors(root: &Path, before: &Community) -> Result<Community, XtaskError> {
    let mut commits: BTreeMap<String, String> = BTreeMap::new();
    let mut skills = Vec::new();
    for source in sources(root)? {
        let commit = match commits.get(&source.repository) {
            Some(commit) => commit.clone(),
            None => newest(&source.repository)?,
        };
        commits.insert(source.repository.clone(), commit.clone());
        let base = format!(
            "https://raw.githubusercontent.com/{}/{commit}",
            source.repository
        );
        let load = |file: &str| {
            let address = match file {
                NOTICE => format!("{base}/{NOTICE}"),
                _ => format!("{base}/{}/{file}", source.folder),
            };
            let text = output(host_tool("curl").args([
                "--fail",
                "--silent",
                "--show-error",
                "--retry",
                "3",
                "--max-time",
                "60",
                &address,
            ]))?;
            let text = text.replace("\r\n", "\n");
            if file == MAIN {
                return without(&text, &source.cut)
                    .map_err(|error| problem(format!("{}: {error}", source.name)));
            }
            Ok(text)
        };
        let new = entry(&source, commit.clone(), load)?;
        // A new version of the repository in which this skill is the same is not a change.
        let same = before.skills.iter().find(|old| {
            let old = (&old.name, &old.repository, &old.notice, &old.files);
            old == (&new.name, &new.repository, &new.notice, &new.files)
        });
        skills.push(same.cloned().unwrap_or(new));
    }
    next(before, skills)
}

/// Checked the way the app will check it.
fn next(before: &Community, skills: Vec<Entry>) -> Result<Community, XtaskError> {
    let changed = u64::from(before.skills != skills);
    let next = Community {
        format: FORMAT,
        revision: before.revision + changed,
        skills,
    };
    Community::parse(&text_of(&next)?).map_err(|error| problem(error.to_string()))
}

fn text_of(community: &Community) -> Result<String, XtaskError> {
    let text = serde_json::to_string_pretty(community);
    let text = text.map_err(|error| problem(error.to_string()))?;
    Ok(format!("{text}\n"))
}

fn sources(root: &Path) -> Result<Vec<Source>, XtaskError> {
    let path = root.join(FOLDER).join(SOURCES);
    let text = std::fs::read_to_string(&path).map_err(io_error(&path))?;
    let sources: Sources =
        toml::from_str(&text).map_err(|error| problem(format!("{SOURCES}: {error}")))?;
    Ok(sources.skill)
}

fn entry(
    source: &Source,
    commit: String,
    read: impl Fn(&str) -> Result<String, XtaskError>,
) -> Result<Entry, XtaskError> {
    let notice = read(NOTICE)?;
    if !notice.contains(GRANT) {
        return Err(problem(format!(
            "{} is not under the {LICENSE} licence any more; it cannot be part of reframe",
            source.name
        )));
    }
    let mut files = BTreeMap::new();
    for file in std::iter::once(MAIN).chain(source.files.iter().map(String::as_str)) {
        files.insert(file.to_owned(), read(file)?);
    }
    Ok(Entry {
        name: source.name.clone(),
        repository: source.repository.clone(),
        commit,
        license: LICENSE.to_owned(),
        notice,
        files,
    })
}

fn write_entry(folder: &Path, entry: &Entry) -> Result<(), XtaskError> {
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(io_error(folder)(error));
        }
        _ => {}
    }
    let notice = (PathBuf::from(NOTICE), &entry.notice);
    let files = entry.files.iter();
    let files = files.map(|(path, text)| (PathBuf::from(path), text));
    for (path, text) in files.chain([notice]) {
        let path = folder.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error(parent))?;
        }
        std::fs::write(&path, text).map_err(io_error(&path))?;
    }
    Ok(())
}

/// The newest commit of a repository's main branch.
fn newest(repository: &str) -> Result<String, XtaskError> {
    let address = format!("https://github.com/{repository}");
    let answer = output(host_tool("git").args(["ls-remote", &address, "HEAD"]))?;
    let commit = answer.split_whitespace().next().unwrap_or_default();
    if commit.len() != 40 || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(problem(format!("{repository} has no newest version")));
    }
    Ok(commit.to_owned())
}

fn output(command: &mut Command) -> Result<String, XtaskError> {
    let text = format!("{command:?}");
    let answer = command
        .output()
        .map_err(|source| XtaskError::CommandStart {
            command: text.clone(),
            source,
        })?;
    if !answer.status.success() {
        eprint!("{}", String::from_utf8_lossy(&answer.stderr));
        return Err(XtaskError::CommandFailed {
            command: text,
            status: answer.status.to_string(),
        });
    }
    String::from_utf8(answer.stdout).map_err(|_| problem(format!("{text}: it is not text")))
}

/// `text` without the parts that `cut` names. Each has to be there, so that a person looks again when
/// the author has rewritten it.
fn without(text: &str, cut: &[String]) -> Result<String, String> {
    let mut kept: Vec<&str> = text.split_inclusive('\n').collect();
    for start in cut {
        let at = kept.iter().position(|line| line.starts_with(start));
        let at = at.ok_or_else(|| format!("there is no line that begins with {start:?}"))?;
        let end = match level(start) {
            0 => at + 1,
            depth => {
                let rest = kept[at + 1..].iter();
                let next = rest
                    .map(|line| level(line))
                    .position(|other| other > 0 && other <= depth);
                next.map_or(kept.len(), |next| at + 1 + next)
            }
        };
        kept.drain(at..end);
    }
    Ok(kept.concat())
}

/// How deep a heading is; 0 for any other line.
fn level(line: &str) -> usize {
    let depth = line.len() - line.trim_start_matches('#').len();
    if line[depth..].starts_with(' ') {
        depth
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_or_a_line_is_cut_and_has_to_be_there() {
        let text = "# A\none\n## Ad\nbuy\n### More\nnow\n## B\n- keep\n- [ad.md](x)\n";
        let cut = |parts: &[&str]| {
            let parts: Vec<String> = parts.iter().map(|&part| part.to_owned()).collect();
            without(text, &parts)
        };
        assert_eq!(
            cut(&["## Ad", "- [ad.md]"]).unwrap(),
            "# A\none\n## B\n- keep\n"
        );
        assert_eq!(cut(&["## B"]).unwrap().lines().last(), Some("now"));
        assert_eq!(cut(&[]).unwrap(), text);
        assert!(cut(&["## Gone"]).unwrap_err().contains("## Gone"));
    }

    #[test]
    fn a_skill_under_another_licence_is_refused() {
        let source = Source {
            name: "a".to_owned(),
            repository: "o/a".to_owned(),
            folder: "a".to_owned(),
            files: Vec::new(),
            cut: Vec::new(),
        };
        let read = |notice: &'static str| {
            let read = move |file: &str| Ok(if file == NOTICE { notice } else { "x" }.to_owned());
            entry(&source, "c".to_owned(), read)
        };
        assert!(read("MIT License\n\nPermission is hereby granted, free of charge, …").is_ok());
        assert!(read("All rights reserved.").is_err());
    }
}
