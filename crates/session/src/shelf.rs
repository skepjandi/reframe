//! The library as the editor uses it: adding what it offers in one undo step, listening to a sound
//! before that, sounds that suit the cut, favourites, and folders of the user.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::credit::Credit;
use reframe_core::import::Imported;
use reframe_core::motion::AnimationSlot;
use reframe_core::store::{ProjectStore, StoreError};
use reframe_core::{
    Asset, AssetKind, Canvas, Clip, ClipKind, FrameRate, Id, Operation, Project, Rgba,
    TICKS_PER_SECOND, Ticks, TrackKind, apply,
};
use reframe_render::{RenderOptions, Renderer, SoundCache};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::kept_folders;
use crate::state::{Doc, EditorState};
use crate::stock;

const FILE: &str = "library.json";
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_FAVOURITES: usize = 500;
const MAX_FOLDERS: usize = 8;
/// Of the user's own files, and how deep they are looked for.
const MAX_OWN: usize = 2000;
const MAX_DEPTH: usize = 3;
const GRAPHIC_TIME: Ticks = Ticks(3 * TICKS_PER_SECOND);
const BACKGROUND_TIME: Ticks = Ticks(5 * TICKS_PER_SECOND);
/// A loop is not repeated more often than this.
const MAX_ROUNDS: i64 = 200;
/// Suggested sounds stay behind the voice.
const QUIET_DB: f64 = -14.0;
const MAX_SUGGESTED: usize = 100;
/// Two suggested sounds are at least this far apart, or it rattles.
const APART: Ticks = Ticks(TICKS_PER_SECOND * 2 / 5);

/// What the user keeps of the library on this device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub favourites: Vec<String>,
    /// Folders of their own.
    pub folders: Vec<PathBuf>,
}

impl Shelf {
    /// What is in `folder`. A file that cannot be read counts as none.
    fn load(folder: &Path) -> Shelf {
        let file = folder.join(FILE);
        let small = fs::metadata(&file).is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES);
        let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
        text.and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn save(&self, folder: &Path) -> Result<()> {
        let failed = |e| AppError::io(folder.join(FILE).display().to_string(), e);
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other);
        let part = folder.join(format!("{FILE}.part"));
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&part, text?))
            .and_then(|()| fs::rename(&part, folder.join(FILE)))
            .map_err(failed)
    }
}

/// The media files in the user's folders, by name.
fn own(folders: &[PathBuf]) -> Vec<(PathBuf, AssetKind)> {
    fn walk(folder: &Path, depth: usize, found: &mut Vec<(PathBuf, AssetKind)>) {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        for entry in entries {
            if found.len() >= MAX_OWN {
                return;
            }
            // A link could lead anywhere, also back.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                walk(&path, depth + 1, found);
            } else if kind.is_file()
                && let Some(kind) = ProjectStore::media_kind(&path)
                && matches!(kind, AssetKind::Audio | AssetKind::Image | AssetKind::Video)
            {
                found.push((path, kind));
            }
        }
    }
    let mut found = Vec::new();
    for folder in folders {
        walk(folder, 1, &mut found);
    }
    found.sort_by_key(|(path, _)| path.file_name().map(|name| name.to_ascii_lowercase()));
    found
}

fn length(path: &Path) -> Option<Ticks> {
    let length = reframe_media::probe(path).ok()?.duration;
    (length > Ticks::ZERO).then_some(length)
}

/// Several operations in one step, each of which may name what an earlier one made.
struct Plan {
    project: Project,
    ops: Vec<Operation>,
}

impl Plan {
    fn new(state: &EditorState) -> Plan {
        Plan {
            project: state.project().clone(),
            ops: Vec::new(),
        }
    }

    /// The ids it makes. They are the same when the whole batch runs.
    fn add(&mut self, op: Operation) -> Result<Vec<Id>> {
        let applied = apply(&mut self.project, op.clone())?;
        self.ops.push(op);
        Ok(applied.created)
    }

    /// A track of `kind` that is free there, or a new one.
    fn track(&mut self, kind: TrackKind, start: Ticks, duration: Ticks) -> Result<Id> {
        let end = start.0.saturating_add(duration.0);
        let free = |clips: &[Clip]| {
            let apart = |c: &Clip| c.end().is_ok_and(|e| e <= start) || c.start.0 >= end;
            clips.iter().all(apart)
        };
        let timeline = &self.project.timeline;
        let tracks = match kind {
            TrackKind::Audio => &timeline.audio,
            _ => &timeline.overlay,
        };
        let known = tracks
            .iter()
            .find(|track| !track.locked && free(&track.clips));
        if let Some(track) = known {
            return Ok(track.id);
        }
        let index = (kind == TrackKind::Overlay).then_some(0);
        let made = self.add(Operation::AddTrack { kind, index })?;
        made.first().copied().ok_or_else(nothing_made)
    }

    fn place(
        &mut self,
        kind: TrackKind,
        clip: ClipKind,
        start: Ticks,
        duration: Ticks,
    ) -> Result<Id> {
        let track = self.track(kind, start, duration)?;
        self.put(track, clip, start, duration)
    }

    fn put(&mut self, track: Id, kind: ClipKind, start: Ticks, duration: Ticks) -> Result<Id> {
        let trim_in = Ticks::ZERO;
        let made = self.add(Operation::AddClip {
            track,
            kind,
            start,
            duration,
            trim_in,
        })?;
        let clip = made.into_iter().find(|id| self.project.clip(*id).is_some());
        clip.ok_or_else(nothing_made)
    }

    fn change_sound(
        &mut self,
        clip: Id,
        change: impl FnOnce(&mut reframe_core::audio::AudioProps),
    ) -> Result<()> {
        if let Some(found) = self.project.clip(clip) {
            let mut audio = found.audio.clone();
            change(&mut audio);
            self.add(Operation::SetAudioProps { clip, audio })?;
        }
        Ok(())
    }
}

fn nothing_made() -> AppError {
    AppError::state("nothing was added")
}

/// Which sound suits the way something comes in, and how long before that it begins.
fn sound_for(preset: &str) -> Option<(&'static str, f64)> {
    Some(match preset {
        "pop" | "zoom" | "grow" => ("sfx/pop", 0.0),
        "slide_left" | "slide_right" | "slide_up" | "slide_down" | "rise" | "fall" => {
            ("sfx/swoosh-up", 0.2)
        }
        "wipe_left" | "wipe_right" | "wipe_up" | "wipe_down" | "spin" => ("sfx/swish", 0.05),
        "type" => ("sfx/key-press", 0.0),
        _ => return None,
    })
}

/// Moments that a sound suits: transitions, cuts that are not too close, and entrances.
fn moments(project: &Project) -> Vec<(Ticks, &'static str)> {
    let early =
        |at: Ticks, seconds: f64| Ticks((at.0 - (seconds * TICKS_PER_SECOND as f64) as i64).max(0));
    let mut found = Vec::new();
    let main = &project.timeline.main.clips;
    for pair in main.windows(2) {
        let [before, clip] = pair else { continue };
        if before.end().ok() != Some(clip.start) {
            continue;
        }
        if clip.transition_in.is_some() || before.transition_out.is_some() {
            found.push((early(clip.start, 0.3), "sfx/whoosh"));
        } else if before.duration >= Ticks(2 * TICKS_PER_SECOND) {
            found.push((early(clip.start, 0.09), "sfx/swish"));
        }
    }
    for clip in project
        .timeline
        .overlay
        .iter()
        .flat_map(|track| &track.clips)
    {
        let entrance = clip.animations.iter().find(|a| a.slot == AnimationSlot::In);
        let sound = entrance.and_then(|entrance| Some((entrance, sound_for(&entrance.preset)?)));
        if let Some((entrance, (key, lead))) = sound {
            let at = Ticks(clip.start.0.saturating_add(entrance.delay.0.max(0)));
            found.push((early(at, lead), key));
        }
    }
    found.sort();
    let mut kept: Vec<(Ticks, &'static str)> = Vec::new();
    for moment in found {
        if kept
            .last()
            .is_none_or(|last| moment.0.0 - last.0.0 >= APART.0)
        {
            kept.push(moment);
        }
    }
    kept.truncate(MAX_SUGGESTED);
    kept
}

impl EditorState {
    fn shelf(&self) -> Shelf {
        let folder = self.config_dir.as_deref();
        folder.map(Shelf::load).unwrap_or_default()
    }

    fn change_shelf(&self, change: impl FnOnce(&mut Shelf)) -> Result<Outcome> {
        let folder = self.config_dir.as_deref();
        let folder = folder.ok_or_else(|| AppError::state("there is no place to keep this"))?;
        let mut shelf = Shelf::load(folder);
        change(&mut shelf);
        shelf.save(folder)?;
        Ok(Outcome::none())
    }

    /// Folders of the user's own may need a key after a restart.
    pub(crate) fn open_library_folders(&self) {
        if let Some(settings) = &self.config_dir {
            for folder in self.shelf().folders {
                kept_folders::open(settings, &folder);
            }
        }
    }

    pub fn set_favourite(&self, key: &str, on: bool) -> Result<Outcome> {
        self.change_shelf(|shelf| {
            shelf.favourites.retain(|known| known != key);
            if on {
                shelf.favourites.insert(0, key.to_owned());
                shelf.favourites.truncate(MAX_FAVOURITES);
            }
        })
    }

    pub fn set_library_folder(&self, folder: &Path, on: bool) -> Result<Outcome> {
        if on && !folder.is_dir() {
            return Err(AppError::missing("this folder is not there"));
        }
        if on && self.shelf().folders.len() >= MAX_FOLDERS {
            return Err(AppError::state(format!(
                "{MAX_FOLDERS} folders are the most"
            )));
        }
        if let Some(settings) = self.config_dir.as_deref().filter(|_| on) {
            kept_folders::keep(settings, folder);
        }
        self.change_shelf(|shelf| {
            shelf.folders.retain(|known| known != folder);
            if on {
                shelf.folders.push(folder.to_owned());
            }
        })
    }

    /// `kind` is that of an item, `favourite`, `own` or nothing for all.
    pub fn search_library(&self, kind: Option<&str>, query: &str) -> Outcome {
        let shelf = self.shelf();
        let mut found = match kind {
            Some("own") => {
                let query = query.trim().to_lowercase();
                let files = own(&shelf.folders).into_iter().filter_map(|(path, kind)| {
                    let name = path.file_name()?.to_str()?.to_owned();
                    let fits = query.split_whitespace().all(|w| name.to_lowercase().contains(w));
                    let kind = match kind {
                        AssetKind::Audio => "sound",
                        AssetKind::Image => "picture",
                        _ => "video",
                    };
                    fits.then(|| json!({ "key": path, "name": name, "kind": kind, "group": "Your folders", "path": null, "own": true }))
                });
                files.take(240).collect()
            }
            Some("favourite") => stock::search(None, query, Some(&shelf.favourites)),
            kind => stock::search(kind, query, None),
        };
        for item in &mut found {
            let key = item["key"].as_str().unwrap_or_default();
            item["favourite"] = shelf.favourites.iter().any(|known| known == key).into();
        }
        Outcome::data(json!({ "items": found, "folders": shelf.folders }))
    }

    /// A key of the library, or a file in one of the user's folders and nowhere else.
    fn library_file(&self, key: &str) -> Result<(PathBuf, AssetKind)> {
        let path = Path::new(key);
        if !path.is_absolute() {
            return stock::file(key);
        }
        let real = path.canonicalize().ok();
        let real = real.ok_or_else(|| AppError::missing("this file is not there any more"))?;
        let folders = self.shelf().folders;
        let folders: Vec<PathBuf> = folders
            .iter()
            .filter_map(|f| f.canonicalize().ok())
            .collect();
        let kind = ProjectStore::media_kind(&real);
        match kind.filter(|_| folders.iter().any(|folder| real.starts_with(folder))) {
            Some(kind) => Ok((real, kind)),
            None => Err(AppError::missing("this file is not in one of your folders")),
        }
    }

    /// Puts a file into the project as a part of `plan`.
    fn import_into(
        &self,
        plan: &mut Plan,
        path: &Path,
        kind: AssetKind,
        credit: Option<Credit>,
    ) -> Result<Id> {
        let Doc::Stored(store) = &self.doc else {
            return Err(AppError::state(
                "save the project to a folder before adding this",
            ));
        };
        let import = store.plan_import(path, Some(kind))?;
        let imported = import
            .run(&mut |_, _| reframe_core::import::Step::Continue)
            .map_err(StoreError::from)?;
        if let Imported::Existing(id) = imported {
            return Ok(id);
        }
        let op = ProjectStore::registration(&imported).ok_or_else(nothing_made)?;
        // The same file may have been put there by an earlier part of the plan, or before an undo.
        if let Operation::ImportAsset { path, .. } = &op
            && let Some(asset) = plan.project.assets.iter().find(|asset| asset.path == *path)
        {
            return Ok(asset.id);
        }
        let asset = *plan.add(op)?.first().ok_or_else(nothing_made)?;
        if credit.is_some() {
            plan.add(Operation::SetCredit { asset, credit })?;
        }
        Ok(asset)
    }

    fn finish_plan(&mut self, plan: Plan, made: &[Id]) -> Result<Outcome> {
        self.apply(Operation::Batch { ops: plan.ops })?;
        self.select(made, crate::selection::SelectMode::Replace);
        Ok(Outcome::created(made))
    }

    /// Adds something of the library at `at`, or at the playhead. A background goes behind everything,
    /// at the end of the main track, and music goes on until the end of the video.
    pub fn add_from_library(
        &mut self,
        key: &str,
        at: Option<Ticks>,
        colors: &[Rgba],
    ) -> Result<Outcome> {
        let at = at.unwrap_or(self.playhead());
        let mut plan = Plan::new(self);
        let canvas = &self.project().canvas;
        let size = [f64::from(canvas.width), f64::from(canvas.height)];
        let behind = stock::background(key, size, colors);
        let drawn = behind
            .clone()
            .or_else(|| stock::drawn(key, size, colors.first().copied()));
        if let Some((graphic, moves)) = drawn {
            let kind = ClipKind::Graphic(Box::new(graphic));
            let clip = if behind.is_some() {
                let main = &plan.project.timeline.main;
                let end = main.clips.last().and_then(|clip| clip.end().ok());
                let (track, end) = (main.id, end.unwrap_or(Ticks::ZERO));
                plan.put(track, kind, end, BACKGROUND_TIME)?
            } else {
                plan.place(TrackKind::Overlay, kind, at, GRAPHIC_TIME)?
            };
            let nodes: Vec<Id> = match plan.project.clip(clip).map(|clip| &clip.kind) {
                Some(ClipKind::Graphic(graphic)) => graphic.nodes.iter().map(|n| n.id).collect(),
                _ => Vec::new(),
            };
            let animations = moves.into_iter().map(|(n, mut animation)| {
                animation.node = nodes.get(n).copied();
                animation
            });
            let animations: Vec<_> = animations.collect();
            if !animations.is_empty() {
                plan.add(Operation::AddAnimations { clip, animations })?;
            }
            return self.finish_plan(plan, &[clip]);
        }

        let (path, kind) = self.library_file(key)?;
        let item = stock::items().into_iter().find(|item| item.key == key);
        let asset = self.import_into(&mut plan, &path, kind, credit(key))?;
        let long = || length(&path);
        let made = match kind {
            AssetKind::Audio => {
                let long = long().ok_or_else(|| AppError::state("this sound has no length"))?;
                let rest = Ticks(self.project().duration().0 - at.0);
                let repeats = item.is_some_and(|item| item.kind == "music") && rest > long;
                let whole = if repeats {
                    rest.min(Ticks(long.0.saturating_mul(MAX_ROUNDS)))
                } else {
                    long
                };
                let track = plan.track(TrackKind::Audio, at, whole)?;
                let mut made = Vec::new();
                let mut done = Ticks::ZERO;
                while done < whole {
                    let start = Ticks(at.0 + done.0);
                    let part = long.min(Ticks(whole.0 - done.0));
                    made.push(plan.put(track, ClipKind::Media { asset }, start, part)?);
                    done = Ticks(done.0 + long.0);
                }
                made
            }
            _ => {
                let duration = if kind == AssetKind::Video {
                    long()
                } else {
                    None
                };
                let duration = duration.unwrap_or(GRAPHIC_TIME);
                let picture = ClipKind::Sticker { asset };
                vec![plan.place(TrackKind::Overlay, picture, at, duration)?]
            }
        };
        self.finish_plan(plan, &made)
    }

    /// Puts quiet sounds on cuts, transitions and entrances, on tracks of their own and in one step.
    pub fn suggest_sounds(&mut self) -> Result<Outcome> {
        let moments = moments(self.project());
        if moments.is_empty() {
            return Err(AppError::state(
                "there are no cuts, transitions or entrances that a sound would suit",
            ));
        }
        let mut plan = Plan::new(self);
        let known: Vec<Id> = plan
            .project
            .timeline
            .audio
            .iter()
            .map(|track| track.id)
            .collect();
        let mut sounds: BTreeMap<&str, (Id, Ticks)> = BTreeMap::new();
        let mut made = Vec::new();
        for (at, key) in moments {
            let (asset, long) = match sounds.get(key) {
                Some(sound) => *sound,
                None => {
                    let (path, kind) = stock::file(key)?;
                    let asset = self.import_into(&mut plan, &path, kind, credit(key))?;
                    let long = length(&path).ok_or_else(nothing_made)?;
                    sounds.insert(key, (asset, long));
                    (asset, long)
                }
            };
            let end = at.0.saturating_add(long.0);
            // Their own tracks, so that all of them can be made quieter or removed together.
            let fits = |track: &&reframe_core::Track| {
                let apart = |c: &Clip| c.end().is_ok_and(|e| e <= at) || c.start.0 >= end;
                !known.contains(&track.id) && track.clips.iter().all(apart)
            };
            let track = plan
                .project
                .timeline
                .audio
                .iter()
                .find(fits)
                .map(|track| track.id);
            let track = match track {
                Some(track) => track,
                None => {
                    let kind = TrackKind::Audio;
                    let new = plan.add(Operation::AddTrack { kind, index: None })?;
                    *new.first().ok_or_else(nothing_made)?
                }
            };
            let clip = plan.put(track, ClipKind::Media { asset }, at, long)?;
            plan.change_sound(clip, |audio| audio.gain_db = QUIET_DB)?;
            made.push(clip);
        }
        self.finish_plan(plan, &made)
    }

    /// Plays a sound of the library once, without the project. An empty key stops it.
    pub fn listen_to_library(&mut self, key: &str) -> Result<Outcome> {
        self.pause();
        if key.is_empty() {
            return Ok(Outcome::none());
        }
        let (path, kind) = self.library_file(key)?;
        if kind != AssetKind::Audio {
            return Err(AppError::invalid("this is not a sound"));
        }
        let long = length(&path).ok_or_else(|| AppError::state("this sound has no length"))?;
        // A project that holds nothing else, in a folder that has the file as its media.
        let name = path.file_name().and_then(|name| name.to_str());
        let (root, name) = path
            .parent()
            .and_then(Path::parent)
            .zip(name)
            .filter(|(root, _)| *root == stock::sound_root())
            .ok_or_else(|| AppError::state("add this file to hear it"))?;
        let mut project = Project::new("Sound", Canvas::new(16, 16, FrameRate::FPS_30))?;
        let (asset, clip) = (project.alloc_id(), project.alloc_id());
        project
            .assets
            .push(Asset::new(asset, kind, format!("media/{name}")));
        let mut track = reframe_core::Track::new(project.alloc_id());
        track
            .clips
            .push(Clip::media(clip, asset, Ticks::ZERO, long, Ticks::ZERO));
        project.timeline.audio.push(track);
        let renderer = Renderer::new(root, RenderOptions::default())?;
        let mixer = renderer.live_audio(&project, &SoundCache::live())?;
        // No revision of the project, so that playing the project makes its own mix again.
        self.audio.build(u64::MAX, mixer, Ticks::ZERO, None)?;
        self.audio.play()?;
        Ok(Outcome::none())
    }
}

fn credit(key: &str) -> Option<Credit> {
    let item = stock::items().into_iter().find(|item| item.key == key)?;
    Some(Credit {
        title: item.name.to_owned(),
        author: "Reframe".to_owned(),
        licence: "Free to use in your videos".to_owned(),
        source: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_the_user_is_read_without_following_links() {
        let folder = tempfile::tempdir().unwrap();
        let deep = folder.path().join("a/b/c");
        fs::create_dir_all(&deep).unwrap();
        for name in [
            "Zug.WAV",
            "bild.png",
            "notes.txt",
            "a/clip.mp4",
            "a/b/c/far.wav",
        ] {
            fs::write(folder.path().join(name), "x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(folder.path(), folder.path().join("again")).unwrap();
        let found = own(&[folder.path().to_owned(), folder.path().join("gone")]);
        let names: Vec<_> = found
            .iter()
            .map(|(path, _)| path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["bild.png", "clip.mp4", "Zug.WAV"]);
    }
}
