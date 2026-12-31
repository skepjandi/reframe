//! Which agents there are on this computer, and how each is started.

use std::path::{Path, PathBuf};

/// A program and its arguments. Never goes through a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Command {
    /// What the user typed. Quotes keep words together; nothing else has a meaning, so what is shown
    /// is what runs.
    pub fn parse(line: &str) -> Option<Command> {
        let mut words: Vec<String> = Vec::new();
        let (mut quote, mut open) = (None, false);
        for c in line.chars() {
            match quote {
                Some(q) if c == q => quote = None,
                None if c == '"' || c == '\'' => {
                    quote = Some(c);
                    if !open {
                        words.push(String::new());
                        open = true;
                    }
                }
                None if c.is_whitespace() => open = false,
                _ => {
                    if !open {
                        words.push(String::new());
                        open = true;
                    }
                    if let Some(word) = words.last_mut() {
                        word.push(c);
                    }
                }
            }
        }
        let mut words = words.into_iter();
        let program = words.next().filter(|word| !word.is_empty())?;
        (quote.is_none()).then(|| Command {
            program: program.into(),
            args: words.collect(),
        })
    }
}

/// As [`Command::parse`] reads it.
impl std::fmt::Display for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let program = self.program.to_string_lossy();
        let words = std::iter::once(program.as_ref()).chain(self.args.iter().map(String::as_str));
        for (index, word) in words.enumerate() {
            let gap = if index == 0 { "" } else { " " };
            if word.is_empty() || word.contains(char::is_whitespace) {
                write!(f, "{gap}\"{word}\"")?;
            } else {
                write!(f, "{gap}{word}")?;
            }
        }
        Ok(())
    }
}

enum Run {
    /// It speaks the protocol with these arguments.
    Itself(&'static [&'static str]),
    /// Another program speaks for it: one of this name, else this npm package, which `npx`
    /// downloads the first time.
    Adapter(&'static str, &'static str),
}

struct Known {
    id: &'static str,
    name: &'static str,
    program: &'static str,
    run: Run,
    /// The vendor's own instructions.
    help: &'static str,
}

const KNOWN: [Known; 5] = [
    Known {
        id: "claude-code",
        name: "Claude Code",
        program: "claude",
        run: Run::Adapter(
            "claude-agent-acp",
            "@agentclientprotocol/claude-agent-acp@0.119.2",
        ),
        help: "https://code.claude.com/docs/en/setup",
    },
    Known {
        id: "codex",
        name: "Codex",
        program: "codex",
        run: Run::Adapter("codex-acp", "@agentclientprotocol/codex-acp@2.17.0"),
        help: "https://developers.openai.com/codex/cli",
    },
    Known {
        id: "gemini",
        name: "Gemini CLI",
        program: "gemini",
        run: Run::Itself(&["--acp"]),
        help: "https://geminicli.com/docs/get-started/installation",
    },
    Known {
        id: "opencode",
        name: "opencode",
        program: "opencode",
        run: Run::Itself(&["acp"]),
        help: "https://opencode.ai/docs",
    },
    Known {
        id: "omp",
        name: "omp",
        program: "omp",
        run: Run::Itself(&["acp"]),
        help: "https://omp.sh/docs/install",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Ready {
        command: Command,
        /// The first start downloads the program that speaks for the agent.
        downloads: bool,
    },
    NotInstalled,
    /// The agent is there. What connects it needs Node.js.
    NeedsNode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    pub state: State,
}

/// The agents reframe knows, those that can be used first.
pub fn find(places: &Places) -> Vec<Found> {
    let mut found: Vec<Found> = KNOWN.iter().map(|known| look_for(known, places)).collect();
    found.sort_by_key(|found| !matches!(found.state, State::Ready { .. }));
    found
}

fn look_for(known: &Known, places: &Places) -> Found {
    let ready = |program: PathBuf, args: &[&str], downloads| State::Ready {
        command: Command {
            program,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        },
        downloads,
    };
    let state = match (places.program(known.program), &known.run) {
        (None, _) => State::NotInstalled,
        (Some(program), Run::Itself(args)) => ready(program, args, false),
        (Some(_), Run::Adapter(adapter, package)) => {
            if let Some(adapter) = places.program(adapter) {
                ready(adapter, &[], false)
            } else if let Some(npx) = places.program("npx") {
                ready(npx, &["-y", package], true)
            } else {
                State::NeedsNode
            }
        }
    };
    Found {
        id: known.id,
        name: known.name,
        help: known.help,
        state,
    }
}

/// The folders where programs are looked for.
#[derive(Debug, Clone, Default)]
pub struct Places(Vec<PathBuf>);

impl Places {
    pub fn new(folders: impl IntoIterator<Item = PathBuf>) -> Places {
        let mut places = Places::default();
        for folder in folders {
            // A relative one would mean a different place depending on where reframe was started.
            if folder.is_absolute() && !places.0.contains(&folder) {
                places.0.push(folder);
            }
        }
        places
    }

    /// `PATH`, and where installers put programs. An app that was not started from a terminal gets a
    /// `PATH` without those.
    pub fn of_this_computer() -> Places {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
        if let Some(home) = std::env::home_dir() {
            let usual = [
                ".local/bin",
                ".opencode/bin",
                ".bun/bin",
                ".npm-global/bin",
                ".volta/bin",
                ".cargo/bin",
                "AppData/Roaming/npm",
            ];
            folders.extend(usual.map(|folder| home.join(folder)));
            folders.extend(newest_node(&home.join(".nvm/versions/node")));
        }
        if cfg!(unix) {
            folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        Places::new(folders.into_iter().filter(|folder| folder.is_dir()))
    }

    pub fn program(&self, name: &str) -> Option<PathBuf> {
        let endings: &[&str] = if cfg!(windows) {
            &["exe", "cmd", "bat"]
        } else {
            &[""]
        };
        self.0.iter().find_map(|folder| {
            let named = |ending: &&str| folder.join(name).with_extension(ending);
            endings.iter().map(named).find(|path| can_run(path))
        })
    }

    /// The command with the path of its program, so that nothing else is started than was found.
    pub fn resolve(&self, command: &Command) -> Option<Command> {
        let program = if command.program.is_absolute() {
            Some(command.program.clone()).filter(|path| can_run(path))
        } else if command.program.components().count() == 1 {
            let name = command.program.to_str()?;
            let as_typed = || {
                let mut there = self.0.iter().map(|folder| folder.join(name));
                there.find(|path| cfg!(windows) && can_run(path))
            };
            as_typed().or_else(|| self.program(name))
        } else {
            None
        };
        Some(Command {
            program: program?,
            args: command.args.clone(),
        })
    }

    /// For the `PATH` of the program: `npx` needs to find `node`.
    pub(crate) fn as_path(&self) -> Option<String> {
        std::env::join_paths(&self.0).ok()?.into_string().ok()
    }
}

#[cfg(unix)]
fn can_run(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn can_run(path: &Path) -> bool {
    path.is_file()
}

/// `bin` of the newest version that nvm installed.
fn newest_node(versions: &Path) -> Option<PathBuf> {
    let version = |path: &PathBuf| -> Option<Vec<u32>> {
        let name = path.file_name()?.to_str()?.strip_prefix('v')?;
        name.split('.').map(|part| part.parse().ok()).collect()
    };
    let found = std::fs::read_dir(versions).ok()?.flatten();
    let newest = found.map(|entry| entry.path()).max_by_key(version)?;
    Some(newest.join("bin"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_typed_command_means_what_it_shows() {
        let command =
            Command::parse(r#"  omp acp --name "my agent" 'a "b"' $(rm -rf) "" "#).unwrap();
        assert_eq!(command.program, Path::new("omp"));
        let args = ["acp", "--name", "my agent", "a \"b\"", "$(rm", "-rf)", ""];
        assert_eq!(command.args, args);
        let shown = Command::parse("omp \"my agent\" \"\"").unwrap();
        assert_eq!(shown.to_string(), "omp \"my agent\" \"\"");
        assert_eq!(
            Command::parse(r"C:\x\y.exe acp").unwrap().program,
            Path::new(r"C:\x\y.exe")
        );
        for wrong in ["", "   ", "omp \"acp", "\"\" acp"] {
            assert_eq!(Command::parse(wrong), None, "{wrong}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_is_installed_comes_first_and_the_rest_says_what_is_missing() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str, mode| {
            let path = folder.path().join(name);
            std::fs::write(&path, "").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        let places = Places::new([PathBuf::from("bin"), folder.path().to_owned()]);
        let state = |id: &str| {
            let mut found = find(&places).into_iter();
            found.find(|found| found.id == id).unwrap().state
        };
        let opencode = place("opencode", 0o755);
        place("claude", 0o755);
        place("codex", 0o644);
        assert_eq!(find(&places)[0].id, "opencode");
        assert_eq!(state("claude-code"), State::NeedsNode);
        assert_eq!(state("codex"), State::NotInstalled, "it cannot be started");
        assert_eq!(state("omp"), State::NotInstalled);
        let omp = place("omp", 0o755);
        assert_eq!(
            state("omp"),
            State::Ready {
                command: Command {
                    program: omp,
                    args: vec!["acp".into()],
                },
                downloads: false,
            }
        );
        let command = Command {
            program: opencode,
            args: vec!["acp".into()],
        };
        assert_eq!(
            state("opencode"),
            State::Ready {
                command,
                downloads: false
            }
        );

        place("npx", 0o755);
        let State::Ready { command, downloads } = state("claude-code") else {
            panic!("not found");
        };
        assert!(downloads && command.args[1].starts_with("@agentclientprotocol/claude-agent-acp@"));
        let adapter = place("claude-agent-acp", 0o755);
        let command = Command {
            program: adapter,
            args: Vec::new(),
        };
        assert_eq!(
            state("claude-code"),
            State::Ready {
                command,
                downloads: false
            }
        );

        // A relative path is not looked for: it would depend on the folder.
        let resolve = |line| places.resolve(&Command::parse(line).unwrap());
        assert_eq!(
            resolve("opencode acp").unwrap().program,
            folder.path().join("opencode")
        );
        assert_eq!(resolve("./opencode acp"), None);
        assert_eq!(resolve("nothing acp"), None);
    }
}
