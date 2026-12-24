//! One video per row of a table. The columns are the controls of the project's graphics; the project
//! itself never changes. A row with something wrong in it makes no video and says why.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use reframe_core::clip::ClipKind;
use reframe_core::graphic::Graphic;
use reframe_core::graphic::chart::{TableError, read_cells, read_number};
use reframe_core::graphic::control::{Control, ControlKind};
use reframe_core::{AssetKind, Id, Operation, Project, Rgba, apply};
use reframe_media::CancelToken;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::error::{AppError, Result};
use crate::files::{self, file_stem};

const MAX_ROWS: usize = 5_000;
const MAX_COLUMNS: usize = 200;
pub(crate) const MAX_TABLE_BYTES: usize = 4 * 1024 * 1024;
/// The column that names the files.
const FILE: &str = "file";
/// What was written from what, so that a batch goes on where it stopped.
const LEDGER: &str = ".reframe-batch.json";
const MAX_LEDGER_BYTES: usize = 4 * 1024 * 1024;

/// A column: a control in one clip or, when several have it, in all of them.
type Places = Vec<(Id, Control)>;

pub struct Batch {
    project: Project,
    columns: Vec<Option<Places>>,
    names: Vec<String>,
    rows: Vec<Vec<String>>,
}

/// Writes the video of a project to a file, and reports how much of it is done, from 0 to 1.
pub type Write<'w> = dyn FnMut(&Project, &Path, &mut dyn FnMut(f64)) -> Result<()> + 'w;

/// Where the videos go, and how they are written.
pub struct Target<'a> {
    /// The project folder.
    pub root: &'a Path,
    pub folder: &'a Path,
    pub extension: &'a str,
    /// Stands for the export settings: videos of other settings are written again.
    pub settings: &'a str,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub written: Vec<String>,
    /// Those that were there already, from the same values.
    pub kept: Vec<String>,
    /// The line in the table and what is wrong with it.
    pub failed: Vec<(usize, String)>,
    pub cancelled: bool,
}

impl Report {
    /// What went wrong, in a few lines; `None` when nothing did.
    pub fn problem(&self) -> Option<String> {
        const SHOWN: usize = 5;
        let first = self.failed.iter().take(SHOWN);
        let mut lines: Vec<String> = first
            .map(|(line, why)| format!("line {line}: {why}"))
            .collect();
        if self.failed.is_empty() {
            return None;
        }
        if self.failed.len() > SHOWN {
            lines.push(format!("and {} more", self.failed.len() - SHOWN));
        }
        let good = self.written.len() + self.kept.len();
        let all = good + self.failed.len();
        Some(format!(
            "{good} of {all} videos are done; {}",
            lines.join("; ")
        ))
    }
}

fn graphics(project: &Project) -> impl Iterator<Item = (Id, &Graphic)> {
    let timeline = &project.timeline;
    let tracks = std::iter::once(&timeline.main).chain(&timeline.overlay);
    let clips = tracks.flat_map(|track| &track.clips);
    clips.filter_map(|clip| match &clip.kind {
        ClipKind::Graphic(graphic) => Some((clip.id, &**graphic)),
        _ => None,
    })
}

/// Every column a table for this project can have, with what the controls stand at. A name that more
/// than one graphic has gets the number of its clip.
fn fields(project: &Project) -> Vec<(String, Id, &Graphic, &Control)> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let all = || graphics(project).flat_map(|(id, g)| g.controls.iter().map(move |c| (id, g, c)));
    for (_, _, control) in all() {
        *count.entry(&control.name).or_default() += 1;
    }
    let named = all().map(|(id, graphic, control)| {
        let name = match count.get(control.name.as_str()) {
            Some(1) => control.name.clone(),
            _ => with_clip(&control.name, id),
        };
        (name, id, graphic, control)
    });
    named.collect()
}

fn with_clip(name: &str, clip: Id) -> String {
    format!("{name} #{clip}")
}

fn cell(text: &str) -> String {
    let odd = text.contains([',', '"', '\n', '\r', '\t', ';']) || text.trim() != text;
    match odd {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text.to_owned(),
    }
}

/// A table to fill in: all columns, and one row with what the project has now.
pub fn table_for(project: &Project) -> Result<String> {
    let fields = fields(project);
    if fields.is_empty() {
        return Err(AppError::state(
            "nothing in the project can be changed by a table; add a template first",
        ));
    }
    let shown = |graphic: &Graphic, control: &Control| match graphic.control_value(control) {
        Value::String(text) => text,
        Value::Null => String::new(),
        Value::Bool(on) => if on { "yes" } else { "no" }.to_owned(),
        Value::Array(items) => {
            let lines: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
            lines.join(" | ")
        }
        Value::Number(id) if matches!(control.kind, ControlKind::Image {}) => {
            let asset = id.as_u64().and_then(|id| project.asset(Id(id)));
            let path = asset.map(|asset| asset.path.as_str()).unwrap_or_default();
            path.strip_prefix("media/").unwrap_or(path).to_owned()
        }
        other => other.to_string(),
    };
    let head = fields.iter().map(|(name, ..)| cell(name));
    let row = fields
        .iter()
        .map(|(_, _, g, control)| cell(&shown(g, control)));
    let head: Vec<String> = std::iter::once(FILE.to_owned()).chain(head).collect();
    let row: Vec<String> = std::iter::once("first".to_owned()).chain(row).collect();
    Ok(format!("{}\n{}\n", head.join(","), row.join(",")))
}

/// The value for a control from what a cell says.
pub fn value_of(
    project: &Project,
    control: &Control,
    text: &str,
) -> std::result::Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return match &control.kind {
            ControlKind::Image {} => Ok(Value::Null),
            ControlKind::Text {} if !control.fact => Ok("".into()),
            _ => Err("the cell is empty".to_owned()),
        };
    }
    match &control.kind {
        ControlKind::Text {} | ControlKind::Table {} => Ok(text.into()),
        ControlKind::List {} => Ok(text.split(['|', '\n']).map(str::trim).collect()),
        ControlKind::Number { min, max } => {
            let number = read_number(text).ok_or_else(|| format!("{text:?} is not a number"))?;
            match (*min..=*max).contains(&number) {
                true => Ok(json!(number)),
                false => Err(format!("{text} is not between {min} and {max}")),
            }
        }
        ControlKind::Color {} => {
            let color: std::result::Result<Rgba, _> = text.parse();
            let color = color.map_err(|_| format!("{text:?} is not a colour like #RRGGBB"))?;
            Ok(color.to_string().into())
        }
        ControlKind::Image {} => {
            let pictures = project.assets.iter().filter(|a| a.kind == AssetKind::Image);
            let named = |path: &str| {
                let path = path.strip_prefix("media/").unwrap_or(path);
                path == text || path.rsplit('/').next() == Some(text)
            };
            let mut found = pictures.filter(|asset| named(&asset.path));
            let picture = found.next();
            let picture =
                picture.ok_or_else(|| format!("the project has no picture named {text:?}"))?;
            Ok(picture.id.0.into())
        }
        ControlKind::Toggle {} => match text.to_lowercase().as_str() {
            "yes" | "true" | "on" | "1" => Ok(true.into()),
            "no" | "false" | "off" | "0" => Ok(false.into()),
            _ => Err(format!("{text:?} is not yes or no")),
        },
        ControlKind::Choice { options } => {
            let mut all = options.iter();
            let known = all.find(|option| option.name.to_lowercase() == text.to_lowercase());
            let known = known.ok_or_else(|| format!("{text:?} is none of the choices"))?;
            Ok(known.name.as_str().into())
        }
    }
}

impl Batch {
    /// Reads the table. A column that belongs to nothing is refused: its values would be missing in
    /// every video.
    pub fn read(project: &Project, table: &str) -> Result<Batch> {
        if table.len() > MAX_TABLE_BYTES {
            return Err(AppError::invalid("the table is too large"));
        }
        let cells = read_cells(table, [MAX_ROWS + 1, MAX_COLUMNS]).map_err(|e| match e {
            TableError::TooMany => AppError::invalid(format!(
                "a batch has at most {MAX_ROWS} rows and {MAX_COLUMNS} columns"
            )),
            other => AppError::invalid(other.to_string()),
        })?;
        let empty = |row: &Vec<String>| row.iter().all(|cell| cell.trim().is_empty());
        let mut rows = cells.into_iter();
        let names = rows.next().unwrap_or_default();
        let names: Vec<String> = names.iter().map(|name| name.trim().to_owned()).collect();
        // Empty lines keep their place, so that the numbers of lines stay right.
        let mut rows: Vec<Vec<String>> = rows.collect();
        while rows.last().is_some_and(empty) {
            rows.pop();
        }
        if rows.is_empty() {
            return Err(AppError::invalid("the table has no rows"));
        }
        let mut seen = BTreeSet::new();
        if let Some(twice) = names.iter().find(|name| !seen.insert(name.to_lowercase())) {
            return Err(AppError::invalid(format!(
                "two columns are named {twice:?}"
            )));
        }
        let fields = fields(project);
        let columns = names.iter().map(|name| {
            let same = |other: &str| other.to_lowercase() == name.to_lowercase();
            let of = fields.iter().filter(|(_, id, _, control)| {
                same(&control.name) || same(&with_clip(&control.name, *id))
            });
            let places: Places = of
                .map(|(_, id, _, control)| (*id, (*control).clone()))
                .collect();
            match places.is_empty() {
                false => Ok(Some(places)),
                true if same(FILE) => Ok(None),
                true => {
                    let known: Vec<&str> = fields.iter().map(|(name, ..)| name.as_str()).collect();
                    Err(AppError::invalid(format!(
                        "nothing in the project is named {name:?}; there is {}",
                        if known.is_empty() {
                            "no control at all".to_owned()
                        } else {
                            known.join(", ")
                        }
                    )))
                }
            }
        });
        Ok(Batch {
            columns: columns.collect::<Result<_>>()?,
            project: project.clone(),
            names,
            rows,
        })
    }

    /// How many rows there are, empty ones too.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn cell(&self, row: usize, column: usize) -> &str {
        let cell = self.rows.get(row).and_then(|row| row.get(column));
        cell.map(String::as_str).unwrap_or_default()
    }

    /// The name for the video of a row, without its extension.
    pub fn stem(&self, row: usize) -> String {
        let named = self.columns.iter().position(Option::is_none);
        let named = named.map(|column| self.cell(row, column).trim());
        match named.filter(|name| !name.is_empty()) {
            Some(name) => file_stem(name, "video"),
            None => {
                let first = file_stem(self.cell(row, 0), "video");
                format!("{:03}-{first}", row + 1)
            }
        }
    }

    /// The project with the values of a row.
    pub fn project(&self, row: usize) -> std::result::Result<Project, String> {
        let cells = self.rows.get(row).map_or(0, Vec::len);
        if cells > self.columns.len() {
            return Err(format!(
                "it has {cells} cells for {} columns",
                self.columns.len()
            ));
        }
        let mut project = self.project.clone();
        for (column, places) in self.columns.iter().enumerate() {
            let at = |why: String| format!("{}: {why}", self.names[column]);
            for (clip, control) in places.iter().flatten() {
                let value = value_of(&project, control, self.cell(row, column)).map_err(at)?;
                let (clip, name) = (*clip, control.name.clone());
                let set = Operation::SetControl { clip, name, value };
                apply(&mut project, set).map_err(|e| at(e.to_string()))?;
            }
        }
        Ok(project)
    }

    /// Writes a video per row with `write`, which gets the project, the file and something to report
    /// its progress to. A video that is there from the same values and settings is kept.
    pub fn run(
        &self,
        to: &Target<'_>,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f64),
        write: &mut Write<'_>,
    ) -> Result<Report> {
        let Target {
            root,
            folder,
            extension,
            settings,
        } = *to;
        fs::create_dir_all(folder).map_err(|e| AppError::io(folder.display().to_string(), e))?;
        let ledger = folder.join(LEDGER);
        // A ledger that cannot be read only means that everything is written again.
        let done = files::read(&ledger, MAX_LEDGER_BYTES).ok();
        let done = done.and_then(|data| serde_json::from_slice(&data).ok());
        let mut done: BTreeMap<String, String> = done.unwrap_or_default();
        let mut report = Report::default();
        let mut used = BTreeSet::new();
        let count = self.len() as f64;
        for row in 0..self.len() {
            if cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            progress(row as f64 / count);
            if self.rows[row].iter().all(|cell| cell.trim().is_empty()) {
                continue;
            }
            // The names of the columns are line 1.
            let line = row + 2;
            let file = format!("{}.{extension}", self.stem(row));
            if !used.insert(file.clone()) {
                let why = format!("another row is written to {file} already");
                report.failed.push((line, why));
                continue;
            }
            let project = match self.project(row) {
                Ok(project) => project,
                Err(why) => {
                    report.failed.push((line, why));
                    continue;
                }
            };
            let path = folder.join(&file);
            let made_from = fingerprint(&project, root, settings)?;
            if done.get(&file) == Some(&made_from) && path.is_file() {
                report.kept.push(file);
                continue;
            }
            let part = &mut |part: f64| progress((row as f64 + part.clamp(0.0, 1.0)) / count);
            match write(&project, &path, part) {
                Ok(()) => {
                    done.insert(file.clone(), made_from);
                    let text = serde_json::to_string_pretty(&done);
                    let text = text.map_err(|e| AppError::invalid(e.to_string()))?;
                    files::write(&ledger, &text)?;
                    report.written.push(file);
                }
                Err(error) if error.is_cancelled() => {
                    report.cancelled = true;
                    break;
                }
                Err(error) => report.failed.push((line, error.to_string())),
            }
        }
        if !report.cancelled {
            progress(1.0);
        }
        Ok(report)
    }
}

/// Stands for everything a video is made from: the project, the files it uses and the settings.
fn fingerprint(project: &Project, root: &Path, settings: &str) -> Result<String> {
    let mut hash = Sha256::new();
    let text = serde_json::to_vec(project).map_err(|e| AppError::invalid(e.to_string()))?;
    hash.update(text);
    hash.update(settings.as_bytes());
    for asset in &project.assets {
        if let Ok(meta) = fs::metadata(root.join(&asset.path)) {
            hash.update(meta.len().to_le_bytes());
            let changed = meta.modified().ok();
            let changed = changed.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
            hash.update(changed.unwrap_or_default().as_nanos().to_le_bytes());
        }
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
