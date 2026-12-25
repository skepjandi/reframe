//! `reframe template`: graphics from templates, on the same session as the app.

use std::path::{Path, PathBuf};

use clap::Subcommand;
use reframe_core::Id;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::control::ControlKind;
use reframe_core::template::{template, template_ids};
use reframe_session::audio_engine::silent_factory;
use reframe_session::batch::table_for;
use reframe_session::state::EditorState;
use reframe_session::templates::{named_template, shown_controls};
use serde_json::{Map, Value};

use super::render_cmd::{TimeArg, at, parse_time};

#[derive(Subcommand)]
pub enum TemplateCommand {
    /// The templates that come with reframe, with their controls.
    List,
    /// Add a graphic from a template. Prints the id of the clip.
    Add {
        folder: PathBuf,
        /// A template of `reframe template list`, or a template file (.json).
        template: String,
        /// Where it begins: seconds (`1.5`) or a frame number (`45f`).
        #[arg(long, default_value = "0", value_parser = parse_time)]
        at: TimeArg,
        /// How long it is, instead of what the template says.
        #[arg(long, value_parser = parse_time)]
        duration: Option<TimeArg>,
        /// A control and its value, as NAME=VALUE. The points of a list stand between `|`.
        #[arg(long, value_name = "NAME=VALUE", value_parser = parse_set)]
        set: Vec<(String, String)>,
    },
    /// Change controls of a graphic. Without --set it prints them.
    Set {
        folder: PathBuf,
        #[arg(long)]
        clip: u64,
        #[arg(long, value_name = "NAME=VALUE", value_parser = parse_set)]
        set: Vec<(String, String)>,
    },
    /// Write a graphic of the project as a template file.
    Save {
        folder: PathBuf,
        #[arg(long)]
        clip: u64,
        #[arg(long)]
        out: PathBuf,
    },
    /// Print a table with everything that can differ between videos, to fill in for
    /// `reframe export --batch`.
    Table { folder: PathBuf },
}

fn parse_set(text: &str) -> Result<(String, String), String> {
    let (name, value) = text.split_once('=').ok_or("write it as NAME=VALUE")?;
    Ok((name.trim().to_owned(), value.to_owned()))
}

fn open(folder: &Path) -> Result<EditorState, String> {
    let mut state = EditorState::with_audio(silent_factory());
    let opened = state.open_project(folder, false);
    if opened.map_err(|e| e.to_string())?.recoverable_ops > 0 {
        return Err("project has pending recovery; run `reframe recover` first".to_owned());
    }
    Ok(state)
}

fn set(state: &mut EditorState, clip: Id, values: &[(String, String)]) -> Result<(), String> {
    for (name, text) in values {
        let found = state.project().timeline.clip(clip);
        let control = found.and_then(|clip| match &clip.kind {
            ClipKind::Graphic(graphic) => graphic.control(name),
            _ => None,
        });
        let control = control.ok_or_else(|| format!("clip {clip} has no control {name:?}"))?;
        let value = reframe_session::batch::value_of(state.project(), control, text)
            .map_err(|why| format!("{name}: {why}"))?;
        let done = state.set_control(Some(clip), name, value);
        done.map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn run(command: TemplateCommand) -> Result<(), String> {
    match command {
        TemplateCommand::List => {
            for id in template_ids() {
                let Some(template) = template(id) else {
                    continue;
                };
                println!("{id}: {}", template.description);
                for control in &template.graphic.controls {
                    let more = match &control.kind {
                        ControlKind::Choice { options } => {
                            let names: Vec<&str> =
                                options.iter().map(|o| o.name.as_str()).collect();
                            format!(" ({})", names.join(", "))
                        }
                        ControlKind::Number { min, max } => format!(" ({min} to {max})"),
                        _ => String::new(),
                    };
                    println!("    {}{more}", control.name);
                }
            }
            Ok(())
        }
        TemplateCommand::Add {
            folder,
            template,
            at: start,
            duration,
            set: values,
        } => {
            let template = named_template(&template).map_err(|e| e.to_string())?;
            let mut state = open(&folder)?;
            let start = at(state.project(), start)?;
            let duration = duration.map(|d| at(state.project(), d)).transpose()?;
            let made = state.put_template(template, &Map::new(), None, Some(start), duration);
            made.map_err(|e| e.to_string())?;
            let clip = state.selection().primary().ok_or("nothing was added")?;
            set(&mut state, clip, &values)?;
            state.save_project().map_err(|e| e.to_string())?;
            println!("added clip {clip}");
            Ok(())
        }
        TemplateCommand::Set {
            folder,
            clip,
            set: values,
        } => {
            let mut state = open(&folder)?;
            let clip = Id(clip);
            if !values.is_empty() {
                set(&mut state, clip, &values)?;
                state.save_project().map_err(|e| e.to_string())?;
            }
            let found = state.project().timeline.clip(clip);
            let Some(ClipKind::Graphic(graphic)) = found.map(|clip| &clip.kind) else {
                return Err(format!("clip {clip} is not a graphic"));
            };
            if let Value::Array(controls) = shown_controls(graphic) {
                for control in controls {
                    println!(
                        "{} = {}",
                        control["name"].as_str().unwrap_or(""),
                        control["value"]
                    );
                }
            }
            Ok(())
        }
        TemplateCommand::Save { folder, clip, out } => {
            let saved = open(&folder)?.export_template(Some(Id(clip)), &out);
            saved.map_err(|e| e.to_string())?;
            println!("wrote {}", out.display());
            Ok(())
        }
        TemplateCommand::Table { folder } => {
            let table = table_for(open(&folder)?.project()).map_err(|e| e.to_string())?;
            print!("{table}");
            Ok(())
        }
    }
}
