//! `reframe`: headless project tools. A project is a folder holding `project.json` and `media/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use reframe_core::{Canvas, FrameRate, Project};

const PROJECT_FILE: &str = "project.json";

#[derive(Parser)]
#[command(
    name = "reframe",
    version,
    about = "Reframe video editor: headless tools"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create an empty project folder.
    New {
        folder: PathBuf,
        #[arg(long, default_value = "Untitled")]
        name: String,
        /// Canvas size as WIDTHxHEIGHT.
        #[arg(long, default_value = "1080x1920", value_parser = parse_size)]
        size: (u32, u32),
        /// Frame rate as an integer or NUM/DEN, e.g. 30 or 30000/1001.
        #[arg(long, default_value = "30", value_parser = parse_fps)]
        fps: FrameRate,
    },
    /// Validate a project folder and print a summary.
    Info { folder: PathBuf },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::New {
            folder,
            name,
            size,
            fps,
        } => new_project(&folder, &name, size, fps),
        Command::Info { folder } => info(&folder),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("reframe: {message}");
            ExitCode::from(2)
        }
    }
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let (w, h) = text
        .split_once('x')
        .ok_or("size must be WIDTHxHEIGHT, e.g. 1080x1920")?;
    let parse = |s: &str| {
        s.parse::<u32>()
            .map_err(|e| format!("bad size {text:?}: {e}"))
    };
    Ok((parse(w)?, parse(h)?))
}

fn parse_fps(text: &str) -> Result<FrameRate, String> {
    let parse = |s: &str| {
        s.parse::<u32>()
            .map_err(|e| format!("bad frame rate {text:?}: {e}"))
    };
    let (num, den) = match text.split_once('/') {
        Some((n, d)) => (parse(n)?, parse(d)?),
        None => (parse(text)?, 1),
    };
    FrameRate::new(num, den).map_err(|e| e.to_string())
}

fn new_project(
    folder: &Path,
    name: &str,
    (width, height): (u32, u32),
    frame_rate: FrameRate,
) -> Result<(), String> {
    let project = Project::new(
        name,
        Canvas {
            width,
            height,
            frame_rate,
        },
    )
    .map_err(|e| e.to_string())?;
    let file = folder.join(PROJECT_FILE);
    if file.exists() {
        return Err(format!("{} already exists", file.display()));
    }
    fs::create_dir_all(folder.join("media")).map_err(|e| format!("{}: {e}", folder.display()))?;
    let json = project.to_json().map_err(|e| e.to_string())?;
    let partial = folder.join(format!("{PROJECT_FILE}.part"));
    fs::write(&partial, json).map_err(|e| format!("{}: {e}", partial.display()))?;
    fs::rename(&partial, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("created {}", folder.display());
    Ok(())
}

fn info(folder: &Path) -> Result<(), String> {
    let file = folder.join(PROJECT_FILE);
    let json = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let project = Project::from_json(&json).map_err(|e| format!("{}: {e}", file.display()))?;
    let rate = project.canvas.frame_rate;
    println!("name:     {}", project.name);
    println!(
        "canvas:   {}x{} @ {}/{} fps",
        project.canvas.width,
        project.canvas.height,
        rate.num(),
        rate.den()
    );
    println!("duration: {:.3} s", project.duration().as_secs_f64());
    println!(
        "tracks:   1 main, {} overlay, {} audio",
        project.timeline.overlay.len(),
        project.timeline.audio.len()
    );
    println!("clips:    {}", project.clip_count());
    println!("assets:   {}", project.assets.len());
    Ok(())
}
