//! `reframe`: headless project tools. A project is a folder holding `project.json` and `media/`.
//!
//! Every command goes through the same operation layer the editor uses: nothing here writes a
//! project file by hand.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use reframe_core::camera;
use reframe_core::caption_io::{self, CaptionFormat, MAX_CAPTION_BYTES};
use reframe_core::otio;
use reframe_core::store::{ProjectStore, StoreError};
use reframe_core::{AssetKind, FrameRate, Id, Operation, ProjectKind};
#[cfg(not(feature = "render"))]
use reframe_core::{Canvas, Project};

#[cfg(feature = "agent")]
mod agent_cmd;
#[cfg(feature = "render")]
mod check_cmd;
#[cfg(feature = "agent")]
mod eval;
#[cfg(feature = "render")]
mod page_cmd;
#[cfg(feature = "render")]
mod render_cmd;
mod skill_cmd;
#[cfg(feature = "render")]
mod smart_cmd;
#[cfg(feature = "render")]
mod template_cmd;

#[derive(Parser)]
#[command(
    name = "reframe",
    version,
    about = "reframe video editor: headless tools"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The built-in editing agent, with your own key for a model provider.
    #[cfg(feature = "agent")]
    Agent {
        #[command(subcommand)]
        command: agent_cmd::AgentCommand,
    },
    /// Let an agent (Claude Code, Codex, Cursor and others) edit a project: a Model Context
    /// Protocol server over standard input and output.
    #[cfg(feature = "mcp")]
    Mcp {
        /// The project folder. It is locked while the server runs.
        #[arg(long)]
        project: PathBuf,
        /// The agent can look at everything and change nothing.
        #[arg(long)]
        read_only: bool,
        /// Folder of the on-device models, for speech and cutouts. Without it, `models` in the settings
        /// folder of the app, when REFRAME_CONFIG_DIR names that.
        #[arg(long)]
        models: Option<PathBuf>,
    },
    /// Editing know-how for agents, in the open Agent Skills format.
    Skill {
        #[command(subcommand)]
        command: skill_cmd::SkillCommand,
    },
    /// Create an empty project folder.
    New {
        folder: PathBuf,
        /// "Untitled", or the name of the photo.
        #[arg(long)]
        name: Option<String>,
        /// `video`, `photo` or `design`: what is shown first when the project is opened.
        #[arg(long, default_value = "video", value_parser = parse_kind)]
        kind: ProjectKind,
        /// Size of the video or the design as WIDTHxHEIGHT; a photo has its own.
        #[arg(long, default_value = "1080x1920", value_parser = parse_size)]
        size: (u32, u32),
        /// The picture that a photo project begins with.
        #[arg(long, required_if_eq("kind", "photo"))]
        photo: Option<PathBuf>,
        /// An SVG file that a design begins with. It gives the size.
        #[arg(long, conflicts_with = "photo")]
        drawing: Option<PathBuf>,
        /// Frame rate as an integer or NUM/DEN, e.g. 30 or 30000/1001.
        #[arg(long, default_value = "30", value_parser = parse_fps)]
        fps: FrameRate,
    },
    /// Validate a project folder and print a summary.
    Info { folder: PathBuf },
    /// Copy a media file into the project's media folder and register it as an asset.
    Import { folder: PathBuf, file: PathBuf },
    /// Apply operations from a JSON file (an array of operations) as one undo step, then save.
    Ops {
        #[command(subcommand)]
        command: OpsCommand,
    },
    /// Write the cut for another editor, as an OpenTimelineIO file (.otio), and list what it lacks.
    Timeline {
        folder: PathBuf,
        file: PathBuf,
        /// What goes along as finished, transparent clips in a folder beside the file: `graphics`
        /// (text, graphics, stickers) or `effects` (also clips with effects).
        #[cfg(feature = "render")]
        #[arg(long, value_parser = render_cmd::parse_draw)]
        draw: Option<otio::Draw>,
    },
    /// Import and export caption files (SRT, WebVTT, LRC, ASS).
    Captions {
        #[command(subcommand)]
        command: CaptionsCommand,
    },
    /// Look for mistakes that can be measured, and print numbers about pace and rhythm.
    /// Fails when it found an error. The project is not changed.
    #[cfg(feature = "render")]
    Check {
        folder: PathBuf,
        /// How long the video should be: seconds (`30`) or a frame number (`900f`).
        #[arg(long, value_parser = render_cmd::parse_time)]
        duration: Option<render_cmd::TimeArg>,
        /// The shape it should have, as WIDTHxHEIGHT or a ratio such as 9x16.
        #[arg(long, value_parser = parse_size)]
        shape: Option<(u32, u32)>,
        /// The loudness it should have in LUFS.
        #[arg(long, allow_hyphen_values = true)]
        loudness: Option<f64>,
        /// Look over the layers of this still and not the video, by its number.
        #[arg(long, conflicts_with_all = ["duration", "shape", "loudness"])]
        still: Option<u64>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Render one frame of the project to a PNG (read-only; the same frame graph as the editor).
    #[cfg(feature = "render")]
    Render {
        folder: PathBuf,
        /// Where on the timeline: seconds (`1.5`, `1.5s`) or a frame number (`42f`).
        #[arg(long, value_parser = render_cmd::parse_time)]
        time: render_cmd::TimeArg,
        /// The PNG to write.
        #[arg(long)]
        out: PathBuf,
        /// Canvas scale, 0.05 to 1 (default 1, full size).
        #[arg(long, default_value = "1", value_parser = render_cmd::parse_scale)]
        scale: f64,
    },
    /// Write the thumbnails, covers and store screenshots of a project as pictures. When one breaks a
    /// rule of who takes it, nothing is written.
    #[cfg(feature = "render")]
    Stills {
        folder: PathBuf,
        #[command(flatten)]
        args: render_cmd::StillArgs,
    },
    /// Export the project to a video, audio or GIF file (read-only on the project).
    #[cfg(feature = "render")]
    Export {
        folder: PathBuf,
        /// The file to write; its extension picks the preset unless `--preset` is given.
        #[arg(long)]
        out: PathBuf,
        /// mp4-h264, mov-h264, mp4-hevc, webm-vp9, webm-av1, mkv-ffv1, mov-prores4444, mp3, wav, flac,
        /// m4a, ogg, gif, webp (animated) or png-sequence (a folder named after the file).
        #[arg(long, value_parser = render_cmd::parse_preset)]
        preset: Option<reframe_render::Preset>,
        /// How a video file stores colours: normal (8-bit), deep (10-bit), hlg or pq. HDR (hlg, pq)
        /// needs an HDR project. H.264 has normal only.
        #[arg(long, value_parser = render_cmd::parse_colors)]
        colors: Option<reframe_media::VideoColors>,
        /// Output size as WIDTHxHEIGHT (default: the canvas).
        #[arg(long, value_parser = parse_size)]
        size: Option<(u32, u32)>,
        /// Output frame rate as an integer or NUM/DEN (default: the project's).
        #[arg(long, value_parser = parse_fps)]
        fps: Option<FrameRate>,
        /// Start of the exported range (seconds or `42f`; default 0).
        #[arg(long, value_parser = render_cmd::parse_time)]
        start: Option<render_cmd::TimeArg>,
        /// End of the exported range (default: the end of the timeline).
        #[arg(long, value_parser = render_cmd::parse_time)]
        end: Option<render_cmd::TimeArg>,
        /// Normalize the master mix to this loudness in LUFS (-70 to 0). Peaks stay under -1 dBTP,
        /// so a very dynamic mix can end up quieter than asked.
        #[arg(long, allow_hyphen_values = true)]
        loudness: Option<f64>,
        /// Constant quality, 0 (best) to 51 (worst); replaces the preset's rate control.
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=51))]
        crf: Option<u8>,
        /// Target bits per second instead of CRF (e.g. 6000000).
        #[arg(long)]
        bitrate: Option<u64>,
        /// Scale the canvas by this factor (1.0 to 4.0) with the classical upscaler
        /// (Lanczos-3 plus edge-aware sharpening). It sets the size, so it cannot be given with
        /// `--size`.
        #[arg(long, conflicts_with = "size")]
        upscale: Option<f64>,
        /// Embed an MP4 cover picture: the frame at `cover_at`, else the first frame.
        #[arg(long)]
        cover: bool,
        /// The timeline time of the cover picture (seconds or `42f`).
        #[arg(long, value_parser = render_cmd::parse_time)]
        cover_at: Option<render_cmd::TimeArg>,
        /// Leave out the canvas background. For webm-vp9, mov-prores4444, mkv-ffv1, gif, webp and
        /// png-sequence.
        #[arg(long)]
        transparent: bool,
        /// Only the clip with this id, where it lies on the canvas and as long as it is.
        #[arg(long)]
        clip: Option<u64>,
        /// Software decode and encode only (reproducible across machines).
        #[arg(long)]
        software: bool,
        /// One video per row of this CSV file, into the folder given with --out. The columns are the
        /// controls of the project's graphics (`reframe template table`), and `file` names the video.
        /// Run it again to go on where it stopped.
        #[arg(long, value_name = "TABLE.csv")]
        batch: Option<PathBuf>,
        /// Print progress to stderr.
        #[arg(long)]
        progress: bool,
    },
    /// Scenes in HTML and CSS.
    #[cfg(feature = "render")]
    Page {
        #[command(subcommand)]
        command: page_cmd::PageCommand,
    },
    /// Graphics from templates, and what of them is meant to be changed.
    #[cfg(feature = "render")]
    Template {
        #[command(subcommand)]
        command: template_cmd::TemplateCommand,
    },
    /// Analyze project media and apply undoable smart edits.
    #[cfg(feature = "render")]
    Smart {
        folder: PathBuf,
        #[command(subcommand)]
        command: SmartCommand,
    },
    /// Move the camera over a whole clip, or stop that.
    Camera {
        folder: PathBuf,
        /// Clip id.
        #[arg(long)]
        clip: u64,
        /// Preset id: push_in, pull_out, pan_left, pan_right, pan_up, pan_down, drift, ken_burns, shake.
        #[arg(long, conflicts_with = "clear")]
        preset: Option<String>,
        /// Remove the camera move instead; in a clip without one, the keyframes of its place and size.
        #[arg(long, conflicts_with = "preset")]
        clear: bool,
    },
    /// List, duplicate or delete project folders.
    Projects {
        #[command(subcommand)]
        command: ProjectsCommand,
    },
    /// Replay or discard the autosave journal of a crashed session.
    Recover {
        folder: PathBuf,
        /// Throw the journal away instead of replaying it.
        #[arg(long)]
        discard: bool,
    },
}

#[derive(Subcommand)]
enum OpsCommand {
    /// Apply an operations file. The project is only written if every operation succeeds.
    Apply {
        folder: PathBuf,
        ops: PathBuf,
        /// Check the operations and report their effect without saving.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args)]
struct FormatArg {
    /// srt, vtt, lrc or ass; inferred from the file extension when omitted.
    #[arg(long, value_parser = parse_format)]
    format: Option<CaptionFormat>,
}

#[derive(Subcommand)]
enum CaptionsCommand {
    /// Parse a caption file and add its cues to the project.
    Import {
        folder: PathBuf,
        file: PathBuf,
        #[command(flatten)]
        format: FormatArg,
        /// Replace the project's existing captions instead of adding to them.
        #[arg(long)]
        replace: bool,
    },
    /// Write the project's captions to a file.
    Export {
        folder: PathBuf,
        file: PathBuf,
        #[command(flatten)]
        format: FormatArg,
    },
}

#[derive(Subcommand)]
enum ProjectsCommand {
    /// List projects directly inside a directory.
    List { directory: PathBuf },
    /// Duplicate a project folder and its media.
    Duplicate { source: PathBuf, target: PathBuf },
    /// Delete a validated project folder.
    Delete { folder: PathBuf },
}
#[cfg(feature = "render")]
#[derive(Subcommand)]
enum SmartCommand {
    /// Add a marker on every beat of a clip's sound.
    Beats { clip: u64 },
    /// Mark the start and end of every silent stretch of a clip.
    Silence {
        clip: u64,
        /// Leave out shorter stretches.
        #[arg(long, default_value = "0.5")]
        min_seconds: f64,
    },
    /// Cut the silent stretches out of a clip.
    RemoveSilences { clip: u64 },
    /// Add a marker on every scene change of a video clip.
    Scenes { clip: u64 },
    /// Estimate stabilization and store its path on a clip.
    Stabilize { clip: u64 },
    /// Estimate and store deflicker gains on a clip.
    Deflicker { clip: u64 },
    /// Estimate crop keyframes for a target width-to-height ratio.
    Reframe {
        clip: u64,
        #[arg(long, default_value = "0.5625")]
        aspect: f64,
    },
    /// Enable optical-flow slow motion on a clip.
    Slowmo { clip: u64 },
    /// Match this clip's colour to a reference video or image asset.
    Colormatch { clip: u64, reference: u64 },
    /// Track a canvas-space region in a video clip and attach its motion to text or a sticker.
    Track {
        /// Video clip whose visible frames are analysed.
        clip: u64,
        /// Text or sticker clip that follows the subject.
        #[arg(long)]
        overlay: u64,
        /// Canvas-space `x,y,width,height` at the tracking start.
        #[arg(long)]
        region: String,
        /// Timeline start time in seconds (defaults to the first frame).
        #[arg(long, default_value_t = 0.0)]
        start: f64,
    },
    /// Transcribe an audio or video asset with the user's installed Whisper and Silero models.
    Transcribe {
        asset: u64,
        #[arg(long, default_value = "models")]
        models_dir: PathBuf,
        #[arg(long)]
        language: Option<String>,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("reframe: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        #[cfg(feature = "agent")]
        Command::Agent { command } => agent_cmd::run(command),
        #[cfg(feature = "mcp")]
        Command::Mcp {
            project,
            read_only,
            models,
        } => {
            use reframe_tools::policy::Mode;
            let mode = if read_only { Mode::Plan } else { Mode::Edit };
            let settings = std::env::var_os("REFRAME_CONFIG_DIR").map(PathBuf::from);
            let own = reframe_mcp::Folders { settings, models };
            reframe_mcp::serve_folder(&project, mode, own).map_err(|error| error.to_string())
        }
        Command::Skill { command } => skill_cmd::run(command),
        Command::New {
            folder,
            name,
            kind,
            size,
            photo,
            drawing,
            fps,
        } => new_project(&folder, name, kind, size, (photo, drawing), fps),
        Command::Info { folder } => info(&folder),
        Command::Import { folder, file } => import(&folder, &file),
        Command::Ops {
            command:
                OpsCommand::Apply {
                    folder,
                    ops,
                    dry_run,
                },
        } => ops_apply(&folder, &ops, dry_run),
        #[cfg(feature = "render")]
        Command::Timeline { folder, file, draw } => {
            render_cmd::timeline(&folder, &file, draw.unwrap_or(otio::Draw::Nothing))
        }
        #[cfg(not(feature = "render"))]
        Command::Timeline { folder, file } => timeline_export(&folder, &file),
        Command::Captions { command } => match command {
            CaptionsCommand::Import {
                folder,
                file,
                format,
                replace,
            } => captions_import(&folder, &file, format.format, replace),
            CaptionsCommand::Export {
                folder,
                file,
                format,
            } => captions_export(&folder, &file, format.format),
        },
        Command::Camera {
            folder,
            clip,
            preset,
            clear,
        } => camera_move(&folder, clip, preset.as_deref(), clear),
        #[cfg(feature = "render")]
        Command::Stills { folder, args } => render_cmd::stills(&folder, args),
        #[cfg(feature = "render")]
        Command::Render {
            folder,
            time,
            out,
            scale,
        } => render_cmd::render(&folder, time, &out, scale),
        #[cfg(feature = "render")]
        Command::Export {
            folder,
            out,
            preset,
            size,
            fps,
            start,
            end,
            loudness,
            colors,
            crf,
            bitrate,
            upscale,
            cover,
            cover_at,
            transparent,
            clip,
            software,
            batch,
            progress,
        } => render_cmd::run_export(
            &folder,
            &out,
            &render_cmd::ExportArgs {
                preset,
                colors,
                size,
                fps,
                start,
                end,
                loudness,
                crf,
                bitrate,
                upscale,
                cover,
                cover_at,
                transparent,
                clip: clip.map(reframe_core::Id),
                software,
                batch,
                progress,
            },
        ),
        #[cfg(feature = "render")]
        Command::Check {
            folder,
            duration,
            shape,
            loudness,
            still,
            json,
        } => check_cmd::run(&folder, duration, shape, loudness, still, json),
        #[cfg(feature = "render")]
        Command::Smart { folder, command } => smart_cmd::run(&folder, command),
        #[cfg(feature = "render")]
        Command::Page { command } => page_cmd::run(command),
        #[cfg(feature = "render")]
        Command::Template { command } => template_cmd::run(command),
        Command::Recover { folder, discard } => recover(&folder, discard),
        Command::Projects { command } => match command {
            ProjectsCommand::List { directory } => {
                let projects = ProjectStore::list_projects(&directory)
                    .map_err(|e| store_error(&directory, e))?;
                for project in projects {
                    println!("{}", project.display());
                }
                Ok(())
            }
            ProjectsCommand::Duplicate { source, target } => {
                ProjectStore::duplicate_project(&source, &target)
                    .map_err(|e| store_error(&source, e))?;
                println!("duplicated {} to {}", source.display(), target.display());
                Ok(())
            }
            ProjectsCommand::Delete { folder } => {
                ProjectStore::delete_project(&folder).map_err(|e| store_error(&folder, e))?;
                println!("deleted {}", folder.display());
                Ok(())
            }
        },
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

fn parse_format(text: &str) -> Result<CaptionFormat, String> {
    CaptionFormat::from_name(text).ok_or_else(|| format!("unknown caption format {text:?}"))
}

fn store_error(folder: &Path, error: StoreError) -> String {
    format!("{}: {error}", folder.display())
}

fn open(folder: &Path) -> Result<ProjectStore, String> {
    ProjectStore::open(folder)
        .map(|(store, _)| store)
        .map_err(|e| store_error(folder, e))
}

fn camera_move(
    folder: &Path,
    clip_id: u64,
    preset: Option<&str>,
    clear: bool,
) -> Result<(), String> {
    let (mut store, report) = ProjectStore::open(folder).map_err(|e| store_error(folder, e))?;
    if report.recoverable_ops > 0 {
        return Err("project has pending recovery; run `reframe recover` first".to_owned());
    }
    let id = Id(clip_id);
    let clip = store
        .project()
        .timeline
        .clip(id)
        .cloned()
        .ok_or_else(|| format!("clip {clip_id} does not exist"))?;
    let ops = if clear {
        camera::clear(&clip)
    } else {
        let preset = preset.ok_or("provide --preset or --clear")?;
        if !camera::PRESETS.contains(&preset) {
            return Err(format!("there is no camera preset {preset:?}"));
        }
        vec![camera::set(&clip, preset)]
    };
    if ops.is_empty() {
        println!("camera: clip {clip_id} has no camera move to clear");
        return Ok(());
    }
    store
        .apply(Operation::Batch { ops }, None)
        .map_err(|e| e.to_string())?;
    store.save().map_err(|e| e.to_string())?;
    if clear {
        println!("camera: cleared the move of clip {clip_id}");
    } else if let Some(preset) = preset {
        println!("camera: applied {preset} to clip {clip_id}");
    }
    Ok(())
}

fn parse_kind(text: &str) -> Result<ProjectKind, String> {
    ProjectKind::from_name(text).ok_or_else(|| "use video, photo or design".to_owned())
}

#[cfg(feature = "render")]
fn new_project(
    folder: &Path,
    name: Option<String>,
    kind: ProjectKind,
    size: (u32, u32),
    (photo, drawing): (Option<PathBuf>, Option<PathBuf>),
    fps: FrameRate,
) -> Result<(), String> {
    let wanted = reframe_session::begin::NewProject {
        name,
        kind,
        size: Some(size),
        fps,
        photo,
        drawing,
        purpose: None,
    };
    wanted.in_folder(folder, None).map_err(|e| e.to_string())?;
    println!("created {}", folder.display());
    Ok(())
}

#[cfg(not(feature = "render"))]
fn new_project(
    folder: &Path,
    name: Option<String>,
    kind: ProjectKind,
    (width, height): (u32, u32),
    _files: (Option<PathBuf>, Option<PathBuf>),
    frame_rate: FrameRate,
) -> Result<(), String> {
    if kind != ProjectKind::Video {
        return Err("this build only makes videos; build it with the feature `render`".to_owned());
    }
    let name = name.as_deref().unwrap_or("Untitled");
    let project =
        Project::new(name, Canvas::new(width, height, frame_rate)).map_err(|e| e.to_string())?;
    ProjectStore::create(folder, project).map_err(|e| store_error(folder, e))?;
    println!("created {}", folder.display());
    Ok(())
}

fn info(folder: &Path) -> Result<(), String> {
    let (store, report) = ProjectStore::open(folder).map_err(|e| store_error(folder, e))?;
    let project = store.project();
    let canvas = &project.canvas;
    let rate = canvas.frame_rate;
    println!("name:     {}", project.name);
    println!("kind:     {}", project.kind.name());
    println!("format:   v{}", project.format_version);
    println!(
        "canvas:   {}x{} @ {}/{} fps",
        canvas.width,
        canvas.height,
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
    println!("markers:  {}", project.markers.len());
    println!("captions: {}", project.placed_cues().len());
    println!(
        "magnet:   {}",
        if project.timeline.magnet { "on" } else { "off" }
    );
    if let Some(version) = report.migrated_from {
        println!("migrated: from format v{version} (saved on the next write)");
    }
    let unmeasured = reframe_core::analysis::unmeasured(project, folder);
    if !unmeasured.is_empty() {
        let clips: Vec<Id> = unmeasured.iter().map(|one| one.clip.id).collect();
        println!("measure:  at the next export: clip {}", ids(&clips));
    }
    for missing in &report.missing_media {
        println!("missing:  {} (asset {})", missing.path, missing.asset.0);
    }
    if report.recoverable_ops > 0 {
        println!(
            "recover:  {} unsaved operation(s) from a crashed session; run `reframe recover`",
            report.recoverable_ops
        );
    }
    Ok(())
}

/// What the file really holds, so that a damaged one does not get into the project.
#[cfg(feature = "render")]
fn inspect(file: &Path) -> Result<Option<AssetKind>, String> {
    reframe_session::state::inspect_media(file).map(Some)
}

/// This build has nothing that reads media. An empty file is none for sure.
#[cfg(not(feature = "render"))]
fn inspect(file: &Path) -> Result<Option<AssetKind>, String> {
    if std::fs::metadata(file).is_ok_and(|meta| meta.is_file() && meta.len() == 0) {
        return Err(format!("{} is empty", file.display()));
    }
    eprintln!(
        "reframe: this build cannot look into media; whether {} can be played was not checked",
        file.display()
    );
    Ok(None)
}

fn import(folder: &Path, file: &Path) -> Result<(), String> {
    let mut store = open(folder)?;
    let kind = inspect(file)?;
    let id = store
        .import_media_as(file, kind)
        .map_err(|e| store_error(folder, e))?;
    store.save().map_err(|e| store_error(folder, e))?;
    println!("imported {} as asset {}", file.display(), id.0);
    Ok(())
}

fn ids(created: &[reframe_core::project::Id]) -> String {
    created
        .iter()
        .map(|id| id.0.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// An operations file holds one operation, an array of them, or `{"ops": [...]}`.
fn parse_ops(text: &str) -> Result<Vec<Operation>, String> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("operations file is not valid JSON: {e}"))?;
    let list = match value {
        serde_json::Value::Array(items) => items,
        serde_json::Value::Object(mut map)
            if map.contains_key("ops") && !map.contains_key("op") =>
        {
            match map.remove("ops") {
                Some(serde_json::Value::Array(items)) => items,
                _ => return Err("`ops` must be an array of operations".into()),
            }
        }
        other => vec![other],
    };
    list.into_iter()
        .enumerate()
        .map(|(index, item)| {
            serde_json::from_value::<Operation>(item)
                .map_err(|e| format!("operation {}: {e}", index + 1))
        })
        .collect()
}

fn ops_apply(folder: &Path, ops_file: &Path, dry_run: bool) -> Result<(), String> {
    let bytes = fs::read(ops_file).map_err(|e| format!("{}: {e}", ops_file.display()))?;
    if bytes.len() > reframe_core::project::MAX_PROJECT_JSON_BYTES {
        return Err(format!("{}: file is too large", ops_file.display()));
    }
    let text = String::from_utf8(bytes).map_err(|e| format!("{}: {e}", ops_file.display()))?;
    let ops = parse_ops(&text)?;
    let count = ops.len();
    let mut store = open(folder)?;
    let batch = Operation::Batch { ops };
    let applied = if dry_run {
        // A scratch copy: nothing reaches the project or its autosave journal.
        let mut scratch = store.project().clone();
        reframe_core::apply(&mut scratch, batch)
            .map_err(|e| format!("{}: {e}", folder.display()))?
    } else {
        store
            .apply(batch, None)
            .map_err(|e| store_error(folder, e))?
    };
    let kinds = applied
        .changes
        .kinds
        .iter()
        .filter_map(|k| serde_json::to_value(k).ok())
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect::<Vec<_>>()
        .join(", ");
    if dry_run {
        println!("ok: {count} operation(s) would apply (not saved)");
    } else {
        store.save().map_err(|e| store_error(folder, e))?;
        println!("applied {count} operation(s) and saved");
    }
    if !applied.created.is_empty() {
        println!("created:  {}", ids(&applied.created));
    }
    println!(
        "changed:  {}",
        if kinds.is_empty() { "nothing" } else { &kinds }
    );
    Ok(())
}

fn format_for(file: &Path, explicit: Option<CaptionFormat>) -> Result<CaptionFormat, String> {
    explicit
        .or_else(|| {
            file.extension()
                .and_then(|e| e.to_str())
                .and_then(CaptionFormat::from_name)
        })
        .ok_or_else(|| {
            format!(
                "{}: cannot tell the caption format; pass --format srt|vtt|lrc|ass",
                file.display()
            )
        })
}

fn captions_import(
    folder: &Path,
    file: &Path,
    explicit: Option<CaptionFormat>,
    replace: bool,
) -> Result<(), String> {
    let format = format_for(file, explicit)?;
    let metadata = fs::metadata(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if metadata.len() > MAX_CAPTION_BYTES as u64 {
        return Err(format!("{}: file is too large", file.display()));
    }
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let text = String::from_utf8(bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let captions =
        caption_io::parse(format, &text).map_err(|e| format!("{}: {e}", file.display()))?;
    let count = captions.cues.len();
    let mut store = open(folder)?;
    store
        .apply(
            Operation::ImportCaptions {
                cues: captions.cues,
                replace,
            },
            None,
        )
        .map_err(|e| store_error(folder, e))?;
    store.save().map_err(|e| store_error(folder, e))?;
    println!("imported {count} cue(s)");
    Ok(())
}

fn captions_export(
    folder: &Path,
    file: &Path,
    explicit: Option<CaptionFormat>,
) -> Result<(), String> {
    let format = format_for(file, explicit)?;
    let store = open(folder)?;
    let captions = store.project().placed_captions();
    let text = caption_io::write(format, &captions);
    let part = file.with_extension(format!("{}.part", format.extension()));
    fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    fs::rename(&part, file).map_err(|e| format!("{}: {e}", file.display()))?;
    println!(
        "exported {} cue(s) to {}",
        captions.cues.len(),
        file.display()
    );
    Ok(())
}

#[cfg(not(feature = "render"))]
fn timeline_export(folder: &Path, file: &Path) -> Result<(), String> {
    let store = open(folder)?;
    // Other programs start in another folder.
    let root = std::path::absolute(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let url = |asset: &reframe_core::Asset| otio::file_url(&root.join(&asset.path));
    let written = otio::write(store.project(), &url, &Default::default());
    let part = file.with_extension("otio.part");
    fs::write(&part, format!("{:#}\n", written.timeline))
        .map_err(|e| format!("{}: {e}", part.display()))?;
    fs::rename(&part, file).map_err(|e| format!("{}: {e}", file.display()))?;
    say_lost(file, &written);
    Ok(())
}

fn say_lost(file: &Path, written: &otio::Written) {
    println!("wrote {}", file.display());
    for lost in &written.lost {
        println!(
            "not included: {} ({}, first at {:.2} s)",
            lost.what.text(),
            lost.count,
            lost.first.as_secs_f64()
        );
    }
}

fn recover(folder: &Path, discard: bool) -> Result<(), String> {
    let mut store = open(folder)?;
    if discard {
        store
            .discard_recovery()
            .map_err(|e| store_error(folder, e))?;
        println!("discarded the autosave journal");
        return Ok(());
    }
    let report = store.recover().map_err(|e| store_error(folder, e))?;
    store.save().map_err(|e| store_error(folder, e))?;
    println!(
        "recovered {} operation(s){}{}",
        report.applied,
        if report.journal_damaged {
            "; the journal's last record was damaged and skipped"
        } else {
            ""
        },
        if report.stopped_early {
            "; replay stopped at an operation that no longer applies"
        } else {
            ""
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ops_accepts_object_array_and_wrapper() {
        let one = r#"{"op":"rename_project","name":"A"}"#;
        assert_eq!(parse_ops(one).unwrap().len(), 1);
        assert_eq!(parse_ops(&format!("[{one},{one}]")).unwrap().len(), 2);
        assert_eq!(
            parse_ops(&format!(r#"{{"ops":[{one}]}}"#)).unwrap().len(),
            1
        );
        assert!(parse_ops("[]").unwrap().is_empty());
    }

    #[test]
    fn parse_ops_reports_the_failing_operation() {
        let err = parse_ops(r#"[{"op":"rename_project","name":"A"},{"op":"nope"}]"#).unwrap_err();
        assert!(err.starts_with("operation 2:"), "{err}");
        assert!(parse_ops("{").unwrap_err().contains("not valid JSON"));
        assert!(parse_ops(r#"{"ops":3}"#).unwrap_err().contains("array"));
        assert!(parse_ops("3").unwrap_err().starts_with("operation 1:"));
    }

    #[test]
    fn size_fps_and_format_parsing() {
        assert_eq!(parse_size("1080x1920").unwrap(), (1080, 1920));
        assert!(parse_size("1080").is_err());
        assert!(parse_size("ax2").is_err());
        assert_eq!(parse_fps("30").unwrap(), FrameRate::FPS_30);
        assert!(parse_fps("30000/1001").is_ok());
        assert!(parse_fps("x").is_err());
        assert!(parse_fps("11").is_err());
        assert_eq!(parse_format("SRT").unwrap(), CaptionFormat::Srt);
        assert!(parse_format("doc").is_err());
    }

    #[test]
    fn caption_format_is_inferred_from_the_extension() {
        assert_eq!(
            format_for(Path::new("a.vtt"), None).unwrap(),
            CaptionFormat::Vtt
        );
        assert_eq!(
            format_for(Path::new("a.txt"), Some(CaptionFormat::Lrc)).unwrap(),
            CaptionFormat::Lrc
        );
        assert!(format_for(Path::new("a.txt"), None).is_err());
        assert!(format_for(Path::new("noext"), None).is_err());
    }
}
