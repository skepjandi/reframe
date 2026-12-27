//! `reframe page`: scenes in HTML and CSS, on the same session as the app.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::Source;
use reframe_core::page::{MAX_PAGE_BYTES, Page};
use reframe_core::{Id, Project};

use super::render_cmd::{TimeArg, at, parse_time};
use super::template_cmd::{open, parse_set, print_controls, set};

#[derive(Subcommand)]
pub enum PageCommand {
    /// Put an HTML file on the timeline, for as long as it moves. Prints the id of the clip.
    Add {
        folder: PathBuf,
        /// The page, with its CSS in it. Pictures of the project are `media:<id>`.
        html: PathBuf,
        /// Where it begins: seconds (`1.5`) or a frame number (`45f`).
        #[arg(long, default_value = "0", value_parser = parse_time)]
        at: TimeArg,
        /// Keep the shape of the page instead of laying it out for the canvas.
        #[arg(long)]
        own: bool,
        /// A text or CSS variable and its value, as NAME=VALUE.
        #[arg(long, value_name = "NAME=VALUE", value_parser = parse_set)]
        set: Vec<(String, String)>,
    },
    /// Change a page. Without anything to change it prints what can be changed by name.
    Set {
        folder: PathBuf,
        #[arg(long)]
        clip: u64,
        /// Another page for this clip.
        #[arg(long)]
        html: Option<PathBuf>,
        /// The HTML for one element, as ID=FILE.
        #[arg(long, value_name = "ID=FILE", value_parser = parse_set)]
        element: Vec<(String, String)>,
        /// A text or CSS variable and its value, as NAME=VALUE.
        #[arg(long, value_name = "NAME=VALUE", value_parser = parse_set)]
        set: Vec<(String, String)>,
    },
    /// Make a graphic of a page, with every box and text a layer of its own. It no longer lays itself
    /// out.
    Layers {
        folder: PathBuf,
        #[arg(long)]
        clip: u64,
    },
    /// Print the HTML of a page.
    Show {
        folder: PathBuf,
        #[arg(long)]
        clip: u64,
    },
}

fn read(path: &Path) -> Result<String, String> {
    let told = |why: std::io::Error| format!("{}: {why}", path.display());
    let file = std::fs::File::open(path).map_err(told)?;
    let mut html = String::new();
    // One byte more than a page may have, so that it is refused and not cut off.
    let mut file = file.take(MAX_PAGE_BYTES as u64 + 1);
    file.read_to_string(&mut html).map_err(told)?;
    if html.len() > MAX_PAGE_BYTES {
        return Err(format!(
            "{} is larger than {} KB",
            path.display(),
            MAX_PAGE_BYTES / 1024
        ));
    }
    Ok(html)
}

fn page(project: &Project, clip: Id) -> Result<(&ClipKind, &Page), String> {
    let kind = project.timeline.clip(clip).map(|clip| &clip.kind);
    match kind {
        Some(kind @ ClipKind::Page(page)) => Ok((kind, page)),
        _ => Err(format!("clip {clip} is not a page")),
    }
}

pub fn run(command: PageCommand) -> Result<(), String> {
    match command {
        PageCommand::Add {
            folder,
            html,
            at: start,
            own,
            set: values,
        } => {
            let text = read(&html)?;
            let name = html.file_name().map(|name| name.to_string_lossy());
            let source = Source {
                file: name.unwrap_or_default().chars().take(200).collect(),
                credit: String::new(),
            };
            let mut state = open(&folder)?;
            let start = at(state.project(), start)?;
            let made = state.add_page(&text, Some(source), own, Some(start), None);
            made.map_err(|e| e.to_string())?;
            let clip = state.selection().primary().ok_or("nothing was added")?;
            set(&mut state, clip, &values)?;
            state.save_project().map_err(|e| e.to_string())?;
            println!("added clip {clip}");
            Ok(())
        }
        PageCommand::Set {
            folder,
            clip,
            html,
            element,
            set: values,
        } => {
            let mut state = open(&folder)?;
            let clip = Id(clip);
            page(state.project(), clip)?;
            if let Some(html) = &html {
                let done = state.set_page(Some(clip), &read(html)?);
                done.map_err(|e| e.to_string())?;
            }
            for (id, file) in &element {
                let done = state.set_page_element(Some(clip), id, &read(Path::new(file))?);
                done.map_err(|e| e.to_string())?;
            }
            set(&mut state, clip, &values)?;
            if html.is_some() || !element.is_empty() || !values.is_empty() {
                state.save_project().map_err(|e| e.to_string())?;
            }
            let (kind, page) = page(state.project(), clip)?;
            print_controls(kind);
            if let Some(why) = page.problem() {
                println!("not shown: {why}");
            }
            Ok(())
        }
        PageCommand::Layers { folder, clip } => {
            let mut state = open(&folder)?;
            let made = state.page_to_layers(Some(Id(clip)));
            let made = made.map_err(|e| e.to_string())?;
            state.save_project().map_err(|e| e.to_string())?;
            println!("made {} layers", made.data["layers"]);
            for note in made.data["notes"].as_array().into_iter().flatten() {
                println!("{}", note.as_str().unwrap_or_default());
            }
            Ok(())
        }
        PageCommand::Show { folder, clip } => {
            let state = open(&folder)?;
            print!("{}", page(state.project(), Id(clip))?.1.html());
            Ok(())
        }
    }
}
