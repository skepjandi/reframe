//! The project model: a canvas, the media it uses, and a timeline of clips.
//!
//! The timeline mirrors how CapCut and OpenCut model a scene: exactly one **main** track (the
//! spine every edit hangs off), any number of **overlay** tracks above it (picture-in-picture,
//! stickers, text, effects), and any number of **audio** tracks. Every position and length is
//! integer [`Ticks`].
//!
//! A project file is untrusted input. [`Project::from_json`] bounds its size and validates every
//! rule below before returning, so the rest of the program never holds an invalid project.

use serde::{Deserialize, Serialize};

use crate::time::{FrameRate, Ticks, TimeError};

pub const FORMAT_VERSION: u32 = 1;

/// The largest project file [`Project::from_json`] will parse.
pub const MAX_PROJECT_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;
const MIN_DIMENSION: u32 = 16;
const MAX_TRACKS: usize = 64;
const MAX_NAME_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    #[error("project file is {0} bytes; the limit is {MAX_PROJECT_JSON_BYTES}")]
    TooLarge(usize),
    #[error("project file is not valid: {0}")]
    Malformed(String),
    #[error(
        "project format version {found} is newer than this build understands ({FORMAT_VERSION})"
    )]
    UnsupportedVersion { found: u32 },
    #[error("project name must be 1 to {MAX_NAME_CHARS} characters")]
    BadName,
    #[error(
        "canvas {width}x{height} is not allowed: sides are even and {MIN_DIMENSION} to {MAX_DIMENSION}"
    )]
    BadCanvas { width: u32, height: u32 },
    #[error("more than {MAX_TRACKS} tracks")]
    TooManyTracks,
    #[error("id {0} is used more than once")]
    DuplicateId(u64),
    #[error("id {0} is not below the project's next id")]
    IdBeyondCounter(u64),
    #[error("clip {clip} names asset {asset}, which does not exist")]
    MissingAsset { clip: u64, asset: u64 },
    #[error("clip {0} has a non-positive duration")]
    EmptyClip(u64),
    #[error("clip {0} starts or trims before zero")]
    NegativeTime(u64),
    #[error("clips {first} and {second} overlap on track {track}")]
    Overlap { track: u64, first: u64, second: u64 },
    #[error("clip {0} is on a track of the wrong kind for its asset")]
    WrongTrackKind(u64),
    #[error("asset path {0:?} must be a relative path under media/ without `..`")]
    BadAssetPath(String),
    #[error(transparent)]
    Time(#[from] TimeError),
}

/// A project-unique identifier. Allocated by [`Project::alloc_id`], never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub id: Id,
    pub kind: AssetKind,
    /// Relative, forward-slash path under `media/` inside the project folder.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub asset: Id,
    /// Where the clip begins on the timeline.
    pub start: Ticks,
    /// How long it occupies the timeline.
    pub duration: Ticks,
    /// Where in the source media it begins playing.
    pub trim_in: Ticks,
}

impl Clip {
    pub fn end(&self) -> Result<Ticks, TimeError> {
        self.start.checked_add(self.duration)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    /// Sorted by `start`; clips on one track never overlap.
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub overlay: Vec<Track>,
    pub main: Track,
    pub audio: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub name: String,
    pub canvas: Canvas,
    pub assets: Vec<Asset>,
    pub timeline: Timeline,
    next_id: u64,
}

impl Project {
    /// An empty 1080x1920 (vertical) project at 30 fps named "Untitled"; valid by construction.
    pub fn untitled() -> Project {
        Project::empty(
            "Untitled",
            Canvas {
                width: 1080,
                height: 1920,
                frame_rate: FrameRate::FPS_30,
            },
        )
    }

    pub fn new(name: &str, canvas: Canvas) -> Result<Project, ProjectError> {
        let project = Project::empty(name, canvas);
        project.validate()?;
        Ok(project)
    }

    fn empty(name: &str, canvas: Canvas) -> Project {
        Project {
            format_version: FORMAT_VERSION,
            name: name.to_owned(),
            canvas,
            assets: Vec::new(),
            timeline: Timeline {
                overlay: Vec::new(),
                main: Track {
                    id: Id(1),
                    clips: Vec::new(),
                },
                audio: Vec::new(),
            },
            next_id: 2,
        }
    }

    pub fn alloc_id(&mut self) -> Id {
        let id = Id(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn from_json(json: &str) -> Result<Project, ProjectError> {
        if json.len() > MAX_PROJECT_JSON_BYTES {
            return Err(ProjectError::TooLarge(json.len()));
        }
        let project: Project =
            serde_json::from_str(json).map_err(|e| ProjectError::Malformed(e.to_string()))?;
        project.validate()?;
        Ok(project)
    }

    pub fn to_json(&self) -> Result<String, ProjectError> {
        serde_json::to_string_pretty(self).map_err(|e| ProjectError::Malformed(e.to_string()))
    }

    /// The end of the last clip on any track; zero for an empty timeline.
    pub fn duration(&self) -> Ticks {
        self.tracks()
            .flat_map(|track| track.clips.iter())
            .filter_map(|clip| clip.end().ok())
            .max()
            .unwrap_or(Ticks::ZERO)
    }

    pub fn clip_count(&self) -> usize {
        self.tracks().map(|track| track.clips.len()).sum()
    }

    fn tracks(&self) -> impl Iterator<Item = &Track> {
        std::iter::once(&self.timeline.main)
            .chain(self.timeline.overlay.iter())
            .chain(self.timeline.audio.iter())
    }

    pub fn validate(&self) -> Result<(), ProjectError> {
        if self.format_version > FORMAT_VERSION {
            return Err(ProjectError::UnsupportedVersion {
                found: self.format_version,
            });
        }
        let name_chars = self.name.chars().count();
        if name_chars == 0 || name_chars > MAX_NAME_CHARS {
            return Err(ProjectError::BadName);
        }
        let Canvas { width, height, .. } = self.canvas;
        let side_ok =
            |side: u32| (MIN_DIMENSION..=MAX_DIMENSION).contains(&side) && side.is_multiple_of(2);
        if !side_ok(width) || !side_ok(height) {
            return Err(ProjectError::BadCanvas { width, height });
        }
        if self.timeline.overlay.len() + self.timeline.audio.len() + 1 > MAX_TRACKS {
            return Err(ProjectError::TooManyTracks);
        }
        self.validate_ids()?;
        for asset in &self.assets {
            validate_asset_path(&asset.path)?;
        }
        self.validate_track(&self.timeline.main, &[AssetKind::Video, AssetKind::Image])?;
        for track in &self.timeline.overlay {
            self.validate_track(track, &[AssetKind::Video, AssetKind::Image])?;
        }
        for track in &self.timeline.audio {
            self.validate_track(track, &[AssetKind::Audio])?;
        }
        Ok(())
    }

    fn validate_ids(&self) -> Result<(), ProjectError> {
        let mut seen = std::collections::HashSet::new();
        let ids = self
            .assets
            .iter()
            .map(|asset| asset.id)
            .chain(self.tracks().map(|track| track.id))
            .chain(
                self.tracks()
                    .flat_map(|track| track.clips.iter().map(|clip| clip.id)),
            );
        for id in ids {
            if id.0 >= self.next_id {
                return Err(ProjectError::IdBeyondCounter(id.0));
            }
            if !seen.insert(id) {
                return Err(ProjectError::DuplicateId(id.0));
            }
        }
        Ok(())
    }

    fn validate_track(&self, track: &Track, allowed: &[AssetKind]) -> Result<(), ProjectError> {
        let mut previous: Option<(&Clip, Ticks)> = None;
        for clip in &track.clips {
            let asset = self
                .assets
                .iter()
                .find(|asset| asset.id == clip.asset)
                .ok_or(ProjectError::MissingAsset {
                    clip: clip.id.0,
                    asset: clip.asset.0,
                })?;
            if !allowed.contains(&asset.kind) {
                return Err(ProjectError::WrongTrackKind(clip.id.0));
            }
            if clip.duration <= Ticks::ZERO {
                return Err(ProjectError::EmptyClip(clip.id.0));
            }
            if clip.start < Ticks::ZERO || clip.trim_in < Ticks::ZERO {
                return Err(ProjectError::NegativeTime(clip.id.0));
            }
            let end = clip.end()?;
            if let Some((before, before_end)) = previous
                && clip.start < before_end
            {
                return Err(ProjectError::Overlap {
                    track: track.id.0,
                    first: before.id.0,
                    second: clip.id.0,
                });
            }
            previous = Some((clip, end));
        }
        Ok(())
    }
}

fn validate_asset_path(path: &str) -> Result<(), ProjectError> {
    let bad = || ProjectError::BadAssetPath(path.to_owned());
    let rest = path.strip_prefix("media/").ok_or_else(bad)?;
    let acceptable = !rest.is_empty()
        && !path.contains('\\')
        && !path.contains('\0')
        && rest
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if acceptable { Ok(()) } else { Err(bad()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> Canvas {
        Canvas {
            width: 1080,
            height: 1920,
            frame_rate: FrameRate::FPS_30,
        }
    }

    fn project_with_two_clips() -> Project {
        let mut project = Project::new("Trip", canvas()).unwrap();
        let asset = Id(project.alloc_id().0);
        project.assets.push(Asset {
            id: asset,
            kind: AssetKind::Video,
            path: "media/beach.mp4".into(),
        });
        let (a, b) = (project.alloc_id(), project.alloc_id());
        let second = Ticks::from_secs(1).unwrap();
        project.timeline.main.clips = vec![
            Clip {
                id: a,
                asset,
                start: Ticks::ZERO,
                duration: second,
                trim_in: Ticks::ZERO,
            },
            Clip {
                id: b,
                asset,
                start: second,
                duration: second,
                trim_in: second,
            },
        ];
        project
    }

    #[test]
    fn a_new_project_is_valid_and_empty() {
        let project = Project::new("Untitled", canvas()).unwrap();
        assert_eq!(project.duration(), Ticks::ZERO);
        assert_eq!(project.clip_count(), 0);
        let untitled = Project::untitled();
        assert_eq!(untitled.validate(), Ok(()));
        assert_eq!(untitled, project);
    }

    #[test]
    fn json_round_trip_is_byte_identical() {
        let project = project_with_two_clips();
        let json = project.to_json().unwrap();
        let back = Project::from_json(&json).unwrap();
        assert_eq!(back, project);
        assert_eq!(back.to_json().unwrap(), json);
        assert_eq!(back.duration(), Ticks::from_secs(2).unwrap());
        assert_eq!(back.clip_count(), 2);
    }

    #[test]
    fn touching_clips_are_valid_and_overlapping_clips_are_not() {
        let mut project = project_with_two_clips();
        assert!(project.validate().is_ok());
        project.timeline.main.clips[1].start = Ticks(project.timeline.main.clips[1].start.0 - 1);
        assert!(matches!(
            project.validate(),
            Err(ProjectError::Overlap { .. })
        ));
    }

    #[test]
    fn clips_must_name_existing_assets_of_the_right_kind() {
        let mut project = project_with_two_clips();
        project.timeline.main.clips[0].asset = Id(999);
        assert!(matches!(
            project.validate(),
            Err(ProjectError::MissingAsset { asset: 999, .. })
        ));

        let mut project = project_with_two_clips();
        project.assets[0].kind = AssetKind::Audio;
        assert!(matches!(
            project.validate(),
            Err(ProjectError::WrongTrackKind(_))
        ));
    }

    #[test]
    fn empty_and_negative_clips_are_refused() {
        let mut project = project_with_two_clips();
        project.timeline.main.clips[0].duration = Ticks::ZERO;
        assert!(matches!(
            project.validate(),
            Err(ProjectError::EmptyClip(_))
        ));

        let mut project = project_with_two_clips();
        project.timeline.main.clips[0].trim_in = Ticks(-1);
        assert!(matches!(
            project.validate(),
            Err(ProjectError::NegativeTime(_))
        ));
    }

    #[test]
    fn ids_are_unique_and_below_the_counter() {
        let mut project = project_with_two_clips();
        let taken = project.timeline.main.clips[0].id;
        project.timeline.main.clips[1].id = taken;
        assert_eq!(project.validate(), Err(ProjectError::DuplicateId(taken.0)));

        let mut project = project_with_two_clips();
        project.timeline.main.clips[0].id = Id(10_000);
        assert_eq!(
            project.validate(),
            Err(ProjectError::IdBeyondCounter(10_000))
        );
    }

    #[test]
    fn asset_paths_cannot_leave_the_media_folder() {
        for path in [
            "/etc/passwd",
            "media/../secret.mp4",
            "../media/a.mp4",
            "media/",
            "media//a.mp4",
            "media/a\\b.mp4",
            "elsewhere/a.mp4",
            "C:/a.mp4",
        ] {
            let mut project = project_with_two_clips();
            project.assets[0].path = path.into();
            assert_eq!(
                project.validate(),
                Err(ProjectError::BadAssetPath(path.into())),
                "{path}"
            );
        }
        let mut project = project_with_two_clips();
        project.assets[0].path = "media/sub/clip one.mp4".into();
        assert!(project.validate().is_ok());
    }

    #[test]
    fn canvas_and_name_limits_hold() {
        for (w, h) in [(1081, 1920), (8, 1920), (1920, 9000), (0, 0)] {
            let bad = Canvas {
                width: w,
                height: h,
                frame_rate: FrameRate::FPS_30,
            };
            assert_eq!(
                Project::new("x", bad),
                Err(ProjectError::BadCanvas {
                    width: w,
                    height: h
                })
            );
        }
        assert_eq!(Project::new("", canvas()), Err(ProjectError::BadName));
        assert_eq!(
            Project::new(&"n".repeat(201), canvas()),
            Err(ProjectError::BadName)
        );
    }

    #[test]
    fn hostile_files_are_rejected_not_trusted() {
        assert!(matches!(
            Project::from_json("{"),
            Err(ProjectError::Malformed(_))
        ));
        assert_eq!(
            Project::from_json(&" ".repeat(MAX_PROJECT_JSON_BYTES + 1)),
            Err(ProjectError::TooLarge(MAX_PROJECT_JSON_BYTES + 1))
        );
        let mut value: serde_json::Value =
            serde_json::from_str(&project_with_two_clips().to_json().unwrap()).unwrap();
        value["format_version"] = serde_json::json!(FORMAT_VERSION + 1);
        assert_eq!(
            Project::from_json(&value.to_string()),
            Err(ProjectError::UnsupportedVersion {
                found: FORMAT_VERSION + 1
            })
        );
        let mut value: serde_json::Value =
            serde_json::from_str(&project_with_two_clips().to_json().unwrap()).unwrap();
        value["canvas"]["frame_rate"] = serde_json::json!({"num": 11, "den": 1});
        assert!(matches!(
            Project::from_json(&value.to_string()),
            Err(ProjectError::Malformed(_))
        ));
    }
}
