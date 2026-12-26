//! The keyboard-shortcut registry and the user's keymap: the list of bindable actions with their
//! default sequences, plus a small JSON file in the app's config directory (the same pattern as
//! [`crate::recent`]) that overrides them. The session publishes the merged result as the
//! `shortcuts` snapshot; QML matches key events against the published sequence strings (the
//! names agree with `KeyMatch.qml` — one name per Qt key, modifiers `Ctrl`/`Alt`/`Shift`, always
//! in that order, joined with `+`; `Ctrl` covers Qt's Control and Meta so the Mac command key
//! and the PC control key are the same binding).
//!
//! A damaged, oversized or wrong-version file reads as the defaults; losing a keymap must never
//! stop the editor, the same way a damaged recent list reads as empty. Saving is atomic
//! (`.part` then rename). Rebinding an action to a sequence another action owns takes the
//! sequence away from it and reports which action lost its key, so a keymap is always
//! conflict-free.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

/// The keymap file inside the config directory.
pub const KEYMAP_FILE: &str = "keymap.json";
/// The file format version; a file with any other version is ignored.
pub const VERSION: u32 = 1;
/// A keymap larger than this is treated as damaged.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// Every key name a sequence may end with. `Plus` and friends are words, not symbols, so the
/// separator `+` is never ambiguous (`Ctrl++` is invalid; `Ctrl+Plus` is the binding).
const KEY_NAMES: &[&str] = &[
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "Space",
    "Left",
    "Right",
    "Up",
    "Down",
    "Home",
    "End",
    "Delete",
    "Backspace",
    "Plus",
    "Minus",
    "Equal",
    "BracketLeft",
    "BracketRight",
    "Slash",
    "Question",
    "Comma",
    "Period",
    "Semicolon",
    "Apostrophe",
    "Backslash",
];

/// One bindable action: a stable id, the label the shortcut sheet shows, its group, and the
/// default sequences (a second sequence is a documented alias, not a separate action).
#[derive(Debug)]
pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub keys: &'static [&'static str],
}

/// The registry, in sheet order.
pub const REGISTRY: &[Shortcut] = &[
    // playback
    Shortcut {
        id: "play",
        label: "Play / pause",
        group: "Playback",
        keys: &["Space"],
    },
    Shortcut {
        id: "prev_frame",
        label: "Previous frame",
        group: "Playback",
        keys: &["Left"],
    },
    Shortcut {
        id: "next_frame",
        label: "Next frame",
        group: "Playback",
        keys: &["Right"],
    },
    Shortcut {
        id: "jump_back",
        label: "Back ten frames",
        group: "Playback",
        keys: &["Shift+Left"],
    },
    Shortcut {
        id: "jump_forward",
        label: "Forward ten frames",
        group: "Playback",
        keys: &["Shift+Right"],
    },
    Shortcut {
        id: "start",
        label: "Go to start",
        group: "Playback",
        keys: &["Home"],
    },
    Shortcut {
        id: "end",
        label: "Go to end",
        group: "Playback",
        keys: &["End"],
    },
    // editing
    Shortcut {
        id: "split",
        label: "Split at playhead",
        group: "Editing",
        keys: &["Ctrl+B", "S"],
    },
    Shortcut {
        id: "trim_start",
        label: "Trim start to playhead",
        group: "Editing",
        keys: &["BracketLeft"],
    },
    Shortcut {
        id: "trim_end",
        label: "Trim end to playhead",
        group: "Editing",
        keys: &["BracketRight"],
    },
    Shortcut {
        id: "delete",
        label: "Delete selection",
        group: "Editing",
        keys: &["Delete", "Backspace"],
    },
    Shortcut {
        id: "undo",
        label: "Undo",
        group: "Editing",
        keys: &["Ctrl+Z"],
    },
    Shortcut {
        id: "redo",
        label: "Redo",
        group: "Editing",
        keys: &["Ctrl+Shift+Z"],
    },
    // timeline
    Shortcut {
        id: "select_all",
        label: "Select all",
        group: "Timeline",
        keys: &["Ctrl+A"],
    },
    Shortcut {
        id: "zoom_in",
        label: "Zoom in",
        group: "Timeline",
        keys: &["Plus", "Equal"],
    },
    Shortcut {
        id: "zoom_out",
        label: "Zoom out",
        group: "Timeline",
        keys: &["Minus"],
    },
    Shortcut {
        id: "marker",
        label: "Add marker",
        group: "Timeline",
        keys: &["M"],
    },
    Shortcut {
        id: "nudge_back",
        label: "Nudge selection back",
        group: "Timeline",
        keys: &["Alt+Left", "Alt+Shift+Left"],
    },
    Shortcut {
        id: "nudge_forward",
        label: "Nudge selection forward",
        group: "Timeline",
        keys: &["Alt+Right", "Alt+Shift+Right"],
    },
    // canvas of a still: only while it has the focus
    Shortcut {
        id: "canvas_select",
        label: "Select and move",
        group: "Canvas",
        keys: &["V"],
    },
    Shortcut {
        id: "canvas_rectangle",
        label: "Draw a rectangle",
        group: "Canvas",
        keys: &["R"],
    },
    Shortcut {
        id: "canvas_ellipse",
        label: "Draw an ellipse",
        group: "Canvas",
        keys: &["O"],
    },
    Shortcut {
        id: "canvas_pen",
        label: "Draw with the pen",
        group: "Canvas",
        keys: &["P"],
    },
    Shortcut {
        id: "canvas_text",
        label: "Write a text",
        group: "Canvas",
        keys: &["T"],
    },
    Shortcut {
        id: "canvas_fit",
        label: "Show all of the picture",
        group: "Canvas",
        keys: &["Ctrl+0"],
    },
    Shortcut {
        id: "canvas_actual",
        label: "Show the picture at 100%",
        group: "Canvas",
        keys: &["Ctrl+1"],
    },
    Shortcut {
        id: "canvas_selection",
        label: "Show what is selected",
        group: "Canvas",
        keys: &["Ctrl+2"],
    },
    // project
    Shortcut {
        id: "save",
        label: "Save project",
        group: "Project",
        keys: &["Ctrl+S"],
    },
    Shortcut {
        id: "open",
        label: "Open project",
        group: "Project",
        keys: &["Ctrl+O"],
    },
    Shortcut {
        id: "new",
        label: "New project",
        group: "Project",
        keys: &["Ctrl+N"],
    },
    Shortcut {
        id: "export",
        label: "Export",
        group: "Project",
        keys: &["Ctrl+E"],
    },
    Shortcut {
        id: "workspace",
        label: "Switch between Chat and Edit",
        group: "Project",
        keys: &["Ctrl+J"],
    },
    Shortcut {
        id: "sheet",
        label: "Keyboard shortcuts",
        group: "Project",
        keys: &["Question"],
    },
];

pub fn shortcut(id: &str) -> Option<&'static Shortcut> {
    REGISTRY.iter().find(|s| s.id == id)
}

/// Parses one sequence to its canonical form (`Ctrl+Alt+Shift+Key`, tokens case-insensitive,
/// modifiers reordered, duplicates rejected). A modifier-only or key-less string is refused.
pub fn normalize(sequence: &str) -> Result<String> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key: Option<String> = None;
    for token in sequence.split('+') {
        let token = token.trim();
        if token.is_empty() {
            return Err(AppError::invalid(format!(
                "{sequence:?} is not a key sequence (write Ctrl+Plus, not Ctrl++)"
            )));
        }
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "cmd" | "meta" if !ctrl => ctrl = true,
            "alt" if !alt => alt = true,
            "shift" if !shift => shift = true,
            _ => {
                let canonical = match lower.as_str() {
                    "?" => "Question",
                    "[" => "BracketLeft",
                    "]" => "BracketRight",
                    "/" => "Slash",
                    "," => "Comma",
                    "." => "Period",
                    ";" => "Semicolon",
                    "'" => "Apostrophe",
                    "\\" => "Backslash",
                    _ => KEY_NAMES
                        .iter()
                        .find(|n| n.to_ascii_lowercase() == lower)
                        .copied()
                        .ok_or_else(|| {
                            AppError::invalid(format!("{sequence:?} has an unknown key"))
                        })?,
                };
                if key.is_some() {
                    return Err(AppError::invalid(format!(
                        "{sequence:?} has more than one key"
                    )));
                }
                key = Some(canonical.to_owned());
            }
        }
    }
    let Some(key) = key else {
        return Err(AppError::invalid(format!(
            "{sequence:?} has no key (a modifier alone is not a shortcut)"
        )));
    };
    let mut key = key;
    if key == "Slash" && shift {
        key = "Question".to_owned();
    }
    if [
        "Plus",
        "Minus",
        "Equal",
        "BracketLeft",
        "BracketRight",
        "Slash",
        "Question",
        "Comma",
        "Period",
        "Semicolon",
        "Apostrophe",
        "Backslash",
    ]
    .contains(&key.as_str())
    {
        shift = false;
    }
    let mut parts = Vec::with_capacity(4);
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    parts.push(&key);
    Ok(parts.join("+"))
}

/// A merged keymap: every registry action with its current sequences (empty means unbound).
#[derive(Debug, Clone, PartialEq)]
pub struct Keymap {
    sequences: BTreeMap<String, Vec<String>>,
}

impl Default for Keymap {
    fn default() -> Keymap {
        Keymap::defaults()
    }
}

impl Keymap {
    pub fn defaults() -> Keymap {
        Keymap {
            sequences: REGISTRY
                .iter()
                .map(|s| {
                    (
                        s.id.to_owned(),
                        s.keys.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
                    )
                })
                .collect(),
        }
    }

    /// The sequences bound to `id` (empty for an unknown id or an unbound action).
    pub fn sequences(&self, id: &str) -> &[String] {
        self.sequences.get(id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The id of the action `sequence` is bound to, in registry order.
    pub fn action_for(&self, sequence: &str) -> Option<&str> {
        REGISTRY
            .iter()
            .find(|s| self.sequences(s.id).iter().any(|k| k == sequence))
            .map(|s| s.id)
    }

    /// Rebinds `id` to `keys`, taking each sequence away from the action that holds it. Returns
    /// the ids of the actions that lost a sequence (conflicts are stolen, never duplicated).
    /// The keymap is unchanged when the input is refused.
    pub fn rebind(&mut self, id: &str, keys: &[String]) -> Result<Vec<String>> {
        let entry = shortcut(id)
            .ok_or_else(|| AppError::missing(format!("{id:?} is not a bindable action")))?;
        let mut bound: Vec<String> = Vec::with_capacity(keys.len());
        for key in keys {
            let key = normalize(key)?;
            if bound.contains(&key) {
                return Err(AppError::invalid(format!(
                    "{key:?} is bound twice in the same action"
                )));
            }
            bound.push(key);
        }
        if bound.is_empty() {
            return Err(AppError::invalid(format!(
                "{id:?} needs at least one key (an empty list unbinds nothing)"
            )));
        }
        let mut cleared = Vec::new();
        for other in REGISTRY {
            if other.id == entry.id {
                continue;
            }
            if let Some(held) = self.sequences.get_mut(other.id) {
                let before = held.len();
                held.retain(|k| !bound.contains(k));
                if held.len() != before {
                    cleared.push(other.id.to_owned());
                }
            }
        }
        self.sequences.insert(id.to_owned(), bound);
        Ok(cleared)
    }

    /// Restores the default sequences.
    pub fn reset(&mut self) {
        self.sequences = Keymap::defaults().sequences;
    }

    /// The entries that differ from the defaults (what `store` writes).
    fn custom(&self) -> BTreeMap<&str, Vec<String>> {
        self.sequences
            .iter()
            .filter(|(id, keys)| {
                shortcut(id)
                    .map(|s| {
                        s.keys
                            .iter()
                            .map(|key| (*key).to_owned())
                            .collect::<Vec<_>>()
                    })
                    .as_deref()
                    != Some(keys.as_slice())
            })
            .map(|(id, keys)| (id.as_str(), keys.clone()))
            .collect()
    }

    /// Reads the keymap from `dir`; a missing, damaged, oversized or wrong-version file, an
    /// unknown action id, an invalid sequence and a sequence held by an earlier action are all
    /// ignored (the defaults hold for those actions), so the result is always conflict-free.
    pub fn load(dir: &Path) -> Keymap {
        let mut keymap = Keymap::defaults();
        let path = dir.join(KEYMAP_FILE);
        let Ok(meta) = fs::metadata(&path) else {
            return keymap;
        };
        if meta.len() > MAX_FILE_BYTES {
            return keymap;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            return keymap;
        };
        let file: KeymapFile = serde_json::from_str(&text).unwrap_or_default();
        if file.version != VERSION {
            return keymap;
        }
        // Registry order decides which hand-edited duplicate wins, not JSON order.
        for entry in REGISTRY {
            let Some(raw) = file.bindings.get(entry.id) else {
                continue;
            };
            let raw = match raw {
                KeymapValue::One(text) => vec![text.clone()],
                KeymapValue::Many(list) => list.clone(),
            };
            let mut keys = Vec::with_capacity(raw.len());
            for key in &raw {
                match normalize(key) {
                    Ok(key) => {
                        let taken = REGISTRY
                            .iter()
                            .take_while(|s| s.id != entry.id)
                            .any(|s| keymap.sequences(s.id).contains(&key));
                        if !taken && !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                    Err(_) => continue,
                }
            }
            if raw.is_empty() {
                keymap.sequences.insert(entry.id.to_owned(), Vec::new());
            } else if !keys.is_empty() {
                keymap.sequences.insert(entry.id.to_owned(), keys);
            }
        }
        // Overrides may collide with defaults on actions that appear later in the registry.
        // Keep the first claimant and drop duplicate sequences from later actions.
        let mut claimed = Vec::new();
        for entry in REGISTRY {
            if let Some(keys) = keymap.sequences.get_mut(entry.id) {
                keys.retain(|key| {
                    if claimed.contains(key) {
                        false
                    } else {
                        claimed.push(key.clone());
                        true
                    }
                });
            }
        }
        keymap
    }

    /// Writes the customized entries to `dir` atomically (`.part` then rename), so a crash never
    /// destroys the previous file.
    pub fn store(&self, dir: &Path) -> Result<()> {
        let file = KeymapFile {
            version: VERSION,
            bindings: self
                .custom()
                .into_iter()
                .map(|(id, keys)| (id.to_owned(), KeymapValue::Many(keys)))
                .collect(),
        };
        let json =
            serde_json::to_string_pretty(&file).map_err(|e| AppError::invalid(e.to_string()))?;
        fs::create_dir_all(dir).map_err(|e| AppError::io(dir.display().to_string(), e))?;
        let target = dir.join(KEYMAP_FILE);
        let part = dir.join(format!("{KEYMAP_FILE}.part"));
        fs::write(&part, json).map_err(|e| AppError::io(part.display().to_string(), e))?;
        fs::rename(&part, &target).map_err(|e| AppError::io(target.display().to_string(), e))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct KeymapFile {
    version: u32,
    #[serde(default)]
    bindings: BTreeMap<String, KeymapValue>,
}

/// A hand-edited file may bind one sequence as a plain string; the app always writes lists.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum KeymapValue {
    One(String),
    Many(Vec<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_is_sane() {
        let mut ids = REGISTRY.iter().map(|s| s.id).collect::<Vec<_>>();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "ids are unique");
        for entry in REGISTRY {
            assert!(!entry.label.is_empty());
            assert!(
                ["Playback", "Editing", "Timeline", "Canvas", "Project"].contains(&entry.group)
            );
            assert!(!entry.keys.is_empty(), "{} has no default", entry.id);
            for key in entry.keys {
                assert_eq!(&normalize(key).unwrap(), key, "{} is canonical", key);
            }
        }
        // No sequence is bound to two actions.
        let mut all = REGISTRY
            .iter()
            .flat_map(|s| s.keys.iter().map(|k| k.to_string()))
            .collect::<Vec<_>>();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count, "the defaults are conflict-free");
    }

    #[test]
    fn sequences_normalize_to_one_form() {
        for (raw, want) in [
            ("Ctrl+Shift+Z", "Ctrl+Shift+Z"),
            ("z+shift+ctrl", "Ctrl+Shift+Z"),
            ("Shift+Slash", "Question"),
            ("Shift+Minus", "Minus"),
            (" ctrl + b ", "Ctrl+B"),
            ("Cmd+S", "Ctrl+S"),
            ("Meta+O", "Ctrl+O"),
            ("S", "S"),
            ("Alt+Shift+Left", "Alt+Shift+Left"),
            ("ctrl+plus", "Ctrl+Plus"),
            ("Shift+Question", "Question"),
            ("?", "Question"),
        ] {
            assert_eq!(normalize(raw).unwrap(), want, "{raw:?}");
        }
        for bad in [
            "",
            "  ",
            "+",
            "Ctrl+",
            "Ctrl++",
            "Ctrl+A+B",
            "Ctrl+Ctrl+A",
            "Not+A",
            "Ctrl",
            "Shift",
            "delete+x",
            "Ctrl+Delete+Backspace",
        ] {
            assert!(normalize(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn rebind_looks_up_and_steals() {
        let mut keymap = Keymap::defaults();
        // A fresh sequence: no conflict.
        assert_eq!(
            keymap.rebind("split", &["Ctrl+G".to_owned()]).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(keymap.action_for("Ctrl+G"), Some("split"));
        assert_eq!(keymap.action_for("Ctrl+B"), None, "the old key is unbound");
        assert_eq!(keymap.sequences("split"), ["Ctrl+G"]);
        // Stealing: undo loses Ctrl+Z.
        let cleared = keymap.rebind("marker", &["Ctrl+Z".to_owned()]).unwrap();
        assert_eq!(cleared, ["undo"]);
        assert!(keymap.sequences("undo").is_empty(), "undo is unbound now");
        assert_eq!(keymap.action_for("Ctrl+Z"), Some("marker"));
        // Refusals leave the keymap alone.
        let before = keymap.clone();
        assert!(keymap.rebind("bogus", &["Ctrl+G".to_owned()]).is_err());
        assert!(
            keymap
                .rebind("split", &["Ctrl+G".to_owned(), "Ctrl+G".to_owned()])
                .is_err()
        );
        assert!(keymap.rebind("split", &[]).is_err());
        assert!(keymap.rebind("split", &["Nope+Key".to_owned()]).is_err());
        assert_eq!(keymap, before);
    }

    #[test]
    fn a_keymap_round_trips_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut keymap = Keymap::defaults();
        keymap.rebind("split", &["Ctrl+G".to_owned()]).unwrap();
        keymap.rebind("marker", &["Ctrl+Z".to_owned()]).unwrap();
        keymap.store(dir.path()).unwrap();
        assert_eq!(
            Keymap::load(dir.path()),
            keymap,
            "the loaded keymap matches"
        );
        assert!(
            !dir.path().join(format!("{KEYMAP_FILE}.part")).exists(),
            "no partial left"
        );
        // Resetting writes the empty customization and reads back as defaults.
        keymap.reset();
        keymap.store(dir.path()).unwrap();
        assert_eq!(Keymap::load(dir.path()), Keymap::defaults());
    }

    #[test]
    fn hostile_files_fall_back_to_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "",
            "{",
            "[1]",
            "null",
            "{\"version\":1}",
            "{\"version\":2,\"bindings\":{}}",
            "{\"version\":1,\"bindings\":{\"split\":\"Ctrl+G\"",
            "garbage",
            "{\"version\":\"1\",\"bindings\":{\"split\":[\"Ctrl+G\"]}}",
            "{\"version\":1,\"bindings\":\"nope\"}",
        ] {
            fs::write(dir.path().join(KEYMAP_FILE), bad).unwrap();
            assert_eq!(Keymap::load(dir.path()), Keymap::defaults(), "{bad:?}");
        }
        fs::write(
            dir.path().join(KEYMAP_FILE),
            vec![b' '; MAX_FILE_BYTES as usize + 1],
        )
        .unwrap();
        assert_eq!(Keymap::load(dir.path()), Keymap::defaults());
        // A missing or unreadable file is the same as none.
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(Keymap::load(empty.path()), Keymap::defaults());
    }

    #[test]
    fn partial_damage_and_duplicates_read_sanely() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(KEYMAP_FILE),
            r#"{"version":1,"bindings":{
                "split":"Ctrl+G",
                "marker":["Ctrl+Z","Not+A+Key"],
                "bogus":["Ctrl+Q"],
                "zoom_out":[],
                "trim_start":["BracketLeft"],
                "undo":["BracketLeft","Ctrl+X"]}}"#,
        )
        .unwrap();
        let keymap = Keymap::load(dir.path());
        assert_eq!(
            keymap.sequences("split"),
            ["Ctrl+G"],
            "a plain string binds"
        );
        assert_eq!(
            keymap.sequences("marker"),
            ["Ctrl+Z"],
            "invalid sequences are dropped, the rest kept"
        );
        assert_eq!(
            keymap.sequences("bogus"),
            Vec::<String>::new(),
            "unknown ids are ignored"
        );
        assert!(
            keymap.sequences("zoom_out").is_empty(),
            "an empty list explicitly unbinds"
        );
        // trim_start comes before undo in the registry, so it keeps the shared key.
        assert_eq!(keymap.action_for("BracketLeft"), Some("trim_start"));
        assert_eq!(keymap.sequences("undo"), ["Ctrl+X"]);
    }

    #[test]
    fn loading_a_custom_key_drops_a_later_default_conflict() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(KEYMAP_FILE),
            r#"{"version":1,"bindings":{"play":["Ctrl+Z"]}}"#,
        )
        .unwrap();
        let keymap = Keymap::load(dir.path());
        assert_eq!(keymap.action_for("Ctrl+Z"), Some("play"));
        assert!(keymap.sequences("undo").is_empty());
    }

    #[test]
    fn storing_to_an_unwritable_place_is_a_typed_error_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        fs::write(&blocker, "x").unwrap();
        let error = Keymap::defaults().store(&blocker.join("sub")).unwrap_err();
        assert!(matches!(error, AppError::Io { .. }));
        assert!(!blocker.join("sub").exists(), "no directory was created");
        assert!(
            !dir.path().join(KEYMAP_FILE).exists()
                && !dir.path().join(format!("{KEYMAP_FILE}.part")).exists(),
            "no keymap or partial was written"
        );
    }

    #[test]
    fn a_failed_overwrite_leaves_the_previous_keymap() {
        let dir = tempfile::tempdir().unwrap();
        let mut keymap = Keymap::defaults();
        keymap.rebind("play", &["Ctrl+P".to_owned()]).unwrap();
        keymap.store(dir.path()).unwrap();
        let previous = fs::read(dir.path().join(KEYMAP_FILE)).unwrap();
        let mut moved = keymap.clone();
        moved.rebind("marker", &["Ctrl+X".to_owned()]).unwrap();
        // A `.part` directory makes the same-directory overwrite fail before rename.
        let part = dir.path().join(format!("{KEYMAP_FILE}.part"));
        fs::create_dir(&part).unwrap();
        assert!(moved.store(dir.path()).is_err());
        assert_eq!(fs::read(dir.path().join(KEYMAP_FILE)).unwrap(), previous);
        fs::remove_dir(&part).unwrap();
        // The good write replaces the complete file and leaves no partial.
        moved.store(dir.path()).unwrap();
        assert_eq!(Keymap::load(dir.path()), moved);
        assert!(!part.exists());
    }

    #[test]
    fn paths_are_plain() {
        let dir = tempfile::tempdir().unwrap();
        Keymap::defaults().store(dir.path()).unwrap();
        let text = fs::read_to_string(dir.path().join(KEYMAP_FILE)).unwrap();
        let file: KeymapFile = serde_json::from_str(&text).unwrap();
        assert_eq!(file.version, VERSION);
        assert!(
            file.bindings.is_empty(),
            "an uncustomized keymap stores nothing"
        );
        assert!(text.contains("version"), "the file is human-readable");
    }
}
