//! Two results side by side for a person who does not know which is which. Grades say whether a video
//! is right; only people say whether it is good.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};

use clap::Args;
use reframe_core::store::ProjectStore;
use reframe_core::{ProjectKind, Ticks};
use reframe_media::encode_png;
use reframe_render::{RenderOptions, Renderer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{interval, say};
use crate::render_cmd::{ExportArgs, run_export};

const PAGE: &str = include_str!("compare.html");
/// Says which is which, for the count. Do not look before you are done.
const KEY: &str = "key.json";

#[derive(Args)]
pub struct CompareArgs {
    /// Two folders that `agent eval` wrote with the same suite.
    #[arg(required_unless_present = "answers", num_args = 2)]
    results: Vec<PathBuf>,
    /// The videos and the page go here.
    #[arg(long, default_value = "eval-compare")]
    out: PathBuf,
    /// Count the answers that the page wrote; `--out` is where the videos are.
    #[arg(long, conflicts_with = "results")]
    answers: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct Pair {
    name: String,
    /// What is shown on the left and on the right: 0 for the first folder, 1 for the second.
    shows: [usize; 2],
}

#[derive(Serialize, Deserialize)]
struct Key {
    folders: [String; 2],
    pairs: Vec<Pair>,
}

pub fn compare(args: &CompareArgs) -> Result<(), String> {
    match &args.answers {
        Some(answers) => count(&args.out, answers),
        None => make(&args.results, &args.out),
    }
}

/// What the user asked for in one attempt, when there is a project to show.
fn attempts(folder: &Path) -> Result<BTreeMap<String, String>, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut found = BTreeMap::new();
    for entry in entries.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("score.json")) else {
            continue;
        };
        let score: Value = serde_json::from_str(&text).map_err(say)?;
        let asked = score["asked"].as_array().into_iter().flatten();
        let asked: Vec<&str> = asked.filter_map(Value::as_str).collect();
        let name = entry.file_name().to_string_lossy().into_owned();
        found.insert(name, asked.join(" … "));
    }
    Ok(found)
}

/// From the randomness that hash maps begin with; nothing here needs more.
fn coin() -> usize {
    (RandomState::new().build_hasher().finish() % 2) as usize
}

/// The video of a project, or the last still of a design. Returns the ending of the file.
fn show(project: &Path, file: &Path) -> Result<&'static str, String> {
    let (store, _) = ProjectStore::open(project).map_err(say)?;
    let design = store.project();
    let still = design.stills.last();
    let still = still.filter(|_| design.kind == ProjectKind::Design);
    let Some(still) = still else {
        run_export(project, &file.with_extension("mp4"), &ExportArgs::default())?;
        return Ok("mp4");
    };
    let renderer = Renderer::new(project, RenderOptions::default()).map_err(say)?;
    let picture = renderer.render_frame(&still.as_project(design, None), Ticks::ZERO);
    let picture = encode_png(&picture.map_err(say)?).map_err(say)?;
    std::fs::write(file.with_extension("png"), picture).map_err(say)?;
    Ok("png")
}

fn make(results: &[PathBuf], out: &Path) -> Result<(), String> {
    let [first, second] = results else {
        return Err("give two folders".to_owned());
    };
    if out.exists() {
        return Err(format!(
            "{} is there already; choose another --out",
            out.display()
        ));
    }
    let (one, other) = (attempts(first)?, attempts(second)?);
    std::fs::create_dir_all(out).map_err(say)?;
    let mut pairs = Vec::new();
    let mut shown = Vec::new();
    for (name, asked) in &one {
        if !other.contains_key(name) {
            continue;
        }
        let left = coin();
        let shows = [left, 1 - left];
        let number = pairs.len() + 1;
        eprintln!("{number}: {name}");
        let made = ["left", "right"]
            .iter()
            .zip(shows)
            .try_fold("", |_, (side, which)| {
                let project = results[which].join(name).join("project");
                let file = out.join(format!("{number}-{side}"));
                show(&project, &file)
            });
        let ending = match made {
            Ok(ending) => ending,
            Err(reason) => {
                // An empty timeline, for example.
                eprintln!("  left out: {reason}");
                continue;
            }
        };
        shown.push(
            serde_json::json!({ "name": name, "asked": asked, "number": number, "ending": ending }),
        );
        pairs.push(Pair {
            name: name.clone(),
            shows,
        });
    }
    if pairs.is_empty() {
        return Err("the folders have no attempt in common that could be shown".to_owned());
    }
    // `<` would end the script when a request holds a tag.
    let list = Value::from(shown).to_string().replace('<', "\\u003c");
    let page = PAGE.replace("/*PAIRS*/[]", &list);
    std::fs::write(out.join("compare.html"), page).map_err(say)?;
    let key = Key {
        folders: [first, second].map(|folder| folder.display().to_string()),
        pairs,
    };
    let key = serde_json::to_string_pretty(&key).map_err(say)?;
    std::fs::write(out.join(KEY), key).map_err(say)?;
    println!(
        "open {}, choose, save the answers, then: reframe agent compare --out {} --answers answers.json",
        out.join("compare.html").display(),
        out.display()
    );
    Ok(())
}

/// The answers by name: `left`, `right` or `same`.
fn tally(key: &Key, answers: &BTreeMap<String, String>) -> Result<([usize; 2], usize), String> {
    let (mut liked, mut same) = ([0, 0], 0);
    for (name, answer) in answers {
        let pair = key.pairs.iter().find(|pair| pair.name == *name);
        let pair = pair.ok_or_else(|| format!("there is no pair {name:?}"))?;
        match answer.as_str() {
            "left" => liked[pair.shows[0]] += 1,
            "right" => liked[pair.shows[1]] += 1,
            "same" => same += 1,
            other => return Err(format!("{other:?} is no answer")),
        }
    }
    Ok((liked, same))
}

fn count(out: &Path, answers: &Path) -> Result<(), String> {
    let read = |file: &Path| {
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
    };
    let key: Key = serde_json::from_str(&read(&out.join(KEY))?).map_err(say)?;
    let answers: BTreeMap<String, String> = serde_json::from_str(&read(answers)?).map_err(say)?;
    let (liked, same) = tally(&key, &answers)?;
    let decided = liked[0] + liked[1];
    for (folder, liked) in key.folders.iter().zip(liked) {
        println!("{folder}: better {liked} times");
    }
    println!("no difference: {same} times");
    if decided > 0 {
        let (low, high) = interval(liked[1], decided);
        let percent = |share: f64| share * 100.0;
        println!(
            "The second is preferred in {:.0} to {:.0} percent of all such pairs (95% range). {}",
            percent(low),
            percent(high),
            if low > 0.5 || high < 0.5 {
                "That is more than chance."
            } else {
                "That can be chance."
            }
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_counts_for_the_folder_it_showed() {
        let pair = |name: &str, shows| Pair {
            name: name.to_owned(),
            shows,
        };
        let key = Key {
            folders: ["a".to_owned(), "b".to_owned()],
            pairs: vec![
                pair("x-1", [0, 1]),
                pair("y-1", [1, 0]),
                pair("z-1", [1, 0]),
            ],
        };
        let answers = |list: &[(&str, &str)]| {
            let list = list.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned()));
            list.collect::<BTreeMap<_, _>>()
        };
        let given = answers(&[("x-1", "right"), ("y-1", "left"), ("z-1", "same")]);
        assert_eq!(tally(&key, &given), Ok(([0, 2], 1)));
        assert!(tally(&key, &answers(&[("x-1", "both")])).is_err());
        assert!(tally(&key, &answers(&[("q-1", "left")])).is_err());
    }
}
