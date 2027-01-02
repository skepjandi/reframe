//! The project model: a canvas, the media it uses, and a timeline of clips.
//!
//! The timeline is a spine with overlays: exactly one **main** track (the
//! spine every edit hangs off), any number of **overlay** tracks above it (picture-in-picture,
//! stickers, text, effects), and any number of **audio** tracks. Every position and length is
//! integer [`Ticks`].
//!
//! A project file is untrusted input. [`Project::from_json`] bounds its size, upgrades older
//! format versions, and validates every rule below before returning, so the rest of the program
//! never holds an invalid project.

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::analysis::{AnalysisKey, Method};
use crate::brand::Brand;
use crate::brief::Brief;
use crate::canvas::Canvas;
use crate::caption::Captions;
use crate::clip::{Clip, ClipKind};
use crate::color::Rgba;
use crate::credit::Credit;
use crate::effects::{EffectRegistry, SyntaxOnly};
use crate::extensions::{Extensions, MAX_EXTENSION_BYTES};
use crate::facts::AssetFacts;
use crate::graphic::brush::{Stroke, validate_strokes};
use crate::keyframe::KeyframeError;
use crate::pin::{MAX_PINS, Pin};
use crate::speed::SpeedError;
use crate::still::{MAX_STILLS, Still};
use crate::teleprompter::Teleprompter;
use crate::time::{FrameRate, Ticks, TimeError};
use crate::visual::{FieldResult, check, is_default};

pub const FORMAT_VERSION: u32 = 8;
/// The oldest format whose readers understand a file that uses nothing newer.
const LEAST_VERSION: u32 = 7;

/// The largest project file [`Project::from_json`] will parse.
pub const MAX_PROJECT_JSON_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_TRACKS: usize = 64;
pub const MAX_NAME_CHARS: usize = 200;
pub const MAX_NESTING: usize = 4;
pub const MAX_MARKERS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    #[error("project file is {0} bytes; the limit is {MAX_PROJECT_JSON_BYTES}")]
    TooLarge(usize),
    #[error("project file is not valid: {0}")]
    Malformed(String),
    #[error(
        "this project needs a newer version of reframe: it has format {found} and can be opened from format {needs} on; this version reads up to {FORMAT_VERSION}"
    )]
    UnsupportedVersion { found: u32, needs: u32 },
    #[error("project name must be 1 to {MAX_NAME_CHARS} characters")]
    BadName,
    #[error("canvas {width}x{height} is not allowed: sides are even and 16 to 8192")]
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
    #[error("clip {0} is on a track of the wrong kind for its content")]
    WrongTrackKind(u64),
    #[error("asset path {0:?} must be a relative path under media/ without `..`")]
    BadAssetPath(String),
    #[error("{owner}: invalid {field}")]
    InvalidField { owner: u64, field: &'static str },
    #[error("clip {clip}: speed: {source}")]
    Speed { clip: u64, source: SpeedError },
    #[error("clip {clip}: keyframes for {path}: {source}")]
    Keyframes {
        clip: u64,
        path: String,
        source: KeyframeError,
    },
    #[error("clip {clip}: keyframe path {path} does not apply to this clip")]
    BadKeyframePath { clip: u64, path: String },
    #[error("clip {0} has too many effects")]
    TooManyEffects(u64),
    #[error("compound clips nest more than {MAX_NESTING} deep")]
    NestingTooDeep,
    #[error("asset {asset} is the wrong kind for {owner}")]
    WrongAssetKind { owner: u64, asset: u64 },
    #[error(transparent)]
    Time(#[from] TimeError),
}

pub(crate) fn field(owner: Id, result: FieldResult) -> Result<(), ProjectError> {
    result.map_err(|field| ProjectError::InvalidField {
        owner: owner.0,
        field,
    })
}

/// A project-unique identifier. Allocated by [`Project::alloc_id`], never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Id(pub u64);

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Video,
    Audio,
    Image,
    /// A `.cube` or Hald LUT used by color-grade clips.
    Lut,
    /// A font of the user, kept in the project so that it looks the same elsewhere.
    Font,
}

/// That a file was generated, and by whom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Made {
    /// The service.
    pub by: String,
    pub model: String,
    /// What was asked for.
    pub prompt: String,
    /// Seconds since 1970.
    pub at: u64,
    /// The address of the terms it was made under.
    pub terms: String,
    /// What else is needed to ask for the same again (v8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<Box<How>>,
}

/// What a picture was made from, beside the words.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct How {
    /// `new`, `cutout`, `change`, `fill`, `extend`, `split` or `enlarge`.
    pub task: String,
    /// The size that was asked for, in pixels.
    pub width: u32,
    pub height: u32,
    /// Where the maker says which one of many answers it gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// The pictures of the project that went in, the one that was changed first. They may be gone by now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<Id>,
    /// What was marked to be filled, in parts of the first picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub area: Vec<Stroke>,
    /// What was added to it left, top, right and bottom, in its pixels.
    #[serde(default, skip_serializing_if = "is_default")]
    pub grown: [u32; 4],
    /// The same for all answers to one wish. The user chooses among them.
    #[serde(default, skip_serializing_if = "is_default")]
    pub group: u64,
}

/// The most pictures that go into one.
pub const MAX_MADE_FROM: usize = 16;

/// The most letters of one text in [`Made`].
pub const MAX_MADE_CHARS: usize = 8_000;

impl Made {
    fn validate(&self) -> FieldResult {
        let texts = [&self.by, &self.model, &self.prompt, &self.terms];
        let fits = |text: &&String| text.chars().count() <= MAX_MADE_CHARS;
        check(texts.iter().all(fits), "asset.made")?;
        let how = self.how.as_deref();
        let fits = |how: &How| how.task.len() <= 40 && how.from.len() <= MAX_MADE_FROM;
        check(how.is_none_or(fits), "asset.made.how")?;
        how.map_or(Ok(()), |how| validate_strokes(&how.area))
    }
}

/// How the numbers in a LUT are meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TableColors {
    /// The values of a normal video file. Log footage counts as one: a camera's LUT gets the log
    /// values the camera recorded.
    #[default]
    Normal,
    Hlg,
    Pq,
}

/// What a LUT expects and what it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, default)]
pub struct LutColors {
    pub input: TableColors,
    pub output: TableColors,
}

impl LutColors {
    fn is_default(&self) -> bool {
        *self == LutColors::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub id: Id,
    pub kind: AssetKind,
    /// Relative, forward-slash path under `media/` inside the project folder.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<AssetFacts>,
    /// Whose work it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<Credit>,
    /// Set when a service generated it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Made>,
    /// Only LUTs have colours of their own to state.
    #[serde(default, skip_serializing_if = "LutColors::is_default")]
    pub lut_colors: LutColors,
    /// Kept and written back unchanged ([`Extensions`]).
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

impl Asset {
    pub fn new(id: Id, kind: AssetKind, path: String) -> Asset {
        Asset {
            id,
            kind,
            path,
            facts: None,
            credit: None,
            made: None,
            lut_colors: LutColors::default(),
            extensions: Extensions::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Main,
    Overlay,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: Id,
    /// Sorted by `start`; clips on one track never overlap.
    pub clips: Vec<Clip>,
    /// Editing is refused (move, trim, split, delete, duplicate, placing new clips).
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// The track's clips make no sound in preview and export.
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    /// The track's clips are not drawn (picture tracks only).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// While any audio track is solo, only soloed audio tracks make sound.
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
}

impl Track {
    /// A track with no clips and every switch off.
    pub fn new(id: Id) -> Track {
        Track {
            id,
            clips: Vec::new(),
            locked: false,
            muted: false,
            hidden: false,
            solo: false,
        }
    }
}

/// Where a clip lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipLoc {
    pub track: Id,
    pub kind: TrackKind,
    pub index: usize,
}

fn yes() -> bool {
    true
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_true(v: &bool) -> bool {
    *v
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    pub overlay: Vec<Track>,
    pub main: Track,
    pub audio: Vec<Track>,
    /// Main-track magnet: operations that touch the main track close its gaps afterwards.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub magnet: bool,
}

/// Every clip, those inside of compound clips too.
pub(crate) fn visit_clips(timeline: &mut Timeline, f: &mut dyn FnMut(&mut Clip)) {
    let tracks = std::iter::once(&mut timeline.main)
        .chain(timeline.overlay.iter_mut())
        .chain(timeline.audio.iter_mut());
    for track in tracks {
        for clip in &mut track.clips {
            f(clip);
            if let ClipKind::Compound { timeline } = &mut clip.kind {
                visit_clips(timeline, f);
            }
        }
    }
}

impl Timeline {
    pub fn new(main_id: Id) -> Timeline {
        Timeline {
            overlay: Vec::new(),
            main: Track::new(main_id),
            audio: Vec::new(),
            magnet: true,
        }
    }

    /// Every track, main first, then overlays top to bottom, then audio.
    pub fn tracks(&self) -> impl Iterator<Item = (&Track, TrackKind)> {
        std::iter::once((&self.main, TrackKind::Main))
            .chain(self.overlay.iter().map(|t| (t, TrackKind::Overlay)))
            .chain(self.audio.iter().map(|t| (t, TrackKind::Audio)))
    }

    pub fn track(&self, id: Id) -> Option<(&Track, TrackKind)> {
        self.tracks().find(|(track, _)| track.id == id)
    }

    pub fn track_mut(&mut self, id: Id) -> Option<(&mut Track, TrackKind)> {
        if self.main.id == id {
            return Some((&mut self.main, TrackKind::Main));
        }
        if let Some(t) = self.overlay.iter_mut().find(|t| t.id == id) {
            return Some((t, TrackKind::Overlay));
        }
        self.audio
            .iter_mut()
            .find(|t| t.id == id)
            .map(|t| (t, TrackKind::Audio))
    }

    pub fn find_clip(&self, id: Id) -> Option<ClipLoc> {
        self.tracks().find_map(|(track, kind)| {
            track
                .clips
                .iter()
                .position(|c| c.id == id)
                .map(|index| ClipLoc {
                    track: track.id,
                    kind,
                    index,
                })
        })
    }

    pub fn clip(&self, id: Id) -> Option<&Clip> {
        let loc = self.find_clip(id)?;
        self.track(loc.track)?.0.clips.get(loc.index)
    }

    pub fn clip_count(&self) -> usize {
        self.tracks().map(|(track, _)| track.clips.len()).sum()
    }

    /// The end of the last clip on any track; zero for an empty timeline.
    pub fn duration(&self) -> Ticks {
        self.tracks()
            .flat_map(|(track, _)| track.clips.iter())
            .filter_map(|clip| clip.end().ok())
            .max()
            .unwrap_or(Ticks::ZERO)
    }

    pub fn collect_ids(&self, out: &mut Vec<Id>) {
        for (track, _) in self.tracks() {
            out.push(track.id);
            for clip in &track.clips {
                clip.collect_ids(out);
            }
        }
    }

    pub fn refresh_ids(&mut self, alloc: &mut dyn FnMut() -> Id) {
        self.main.id = alloc();
        for clip in &mut self.main.clips {
            clip.refresh_ids(alloc);
        }
        for track in self.overlay.iter_mut().chain(self.audio.iter_mut()) {
            track.id = alloc();
            for clip in &mut track.clips {
                clip.refresh_ids(alloc);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub id: Id,
    pub time: Ticks,
    pub label: String,
    pub color: Rgba,
    /// Keeps its place on the main-track clip under it when that one moves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
}

/// Clips that are selected and moved together. The clips name their group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The group this one is inside of. That one has no parent itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
}

impl Marker {
    pub fn validate(&self) -> FieldResult {
        check(self.time >= Ticks::ZERO, "marker.time")?;
        check(self.label.chars().count() <= MAX_NAME_CHARS, "marker.label")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProjectKind {
    #[default]
    Video,
    /// Begins with a photo.
    Photo,
    /// Begins with an empty picture of a chosen size.
    Design,
}

impl ProjectKind {
    pub const ALL: [ProjectKind; 3] = [ProjectKind::Video, ProjectKind::Photo, ProjectKind::Design];

    /// The name in the file, in actions and on the command line.
    pub fn name(self) -> &'static str {
        match self {
            ProjectKind::Video => "video",
            ProjectKind::Photo => "photo",
            ProjectKind::Design => "design",
        }
    }

    pub fn from_name(name: &str) -> Option<ProjectKind> {
        ProjectKind::ALL
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// The format of the version that wrote the file; a newer one is kept when this build saves.
    pub format_version: u32,
    /// The oldest format whose readers understand the file; absent means `format_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<u32>,
    pub name: String,
    /// What it was started as (v8). It decides what is shown first, never what is possible.
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: ProjectKind,
    pub canvas: Canvas,
    pub assets: Vec<Asset>,
    pub timeline: Timeline,
    /// Sorted by `(time, id)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Notes on the picture, in the order they were written (v7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<Pin>,
    #[serde(default, skip_serializing_if = "Captions::is_empty")]
    pub captions: Captions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// The presenter's script and scroll settings; skipped when all settings are the defaults (v4).
    #[serde(default, skip_serializing_if = "Teleprompter::is_default")]
    pub teleprompter: Teleprompter,
    /// What the video is for; left out while nothing is known (v7).
    #[serde(default, skip_serializing_if = "Brief::is_empty")]
    pub brief: Brief,
    /// Colours, type and motion that the project holds on to (v7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<Box<Brand>>,
    /// Thumbnails, covers and other pictures that go with the video (v7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stills: Vec<Still>,
    /// Kept and written back unchanged ([`Extensions`]).
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
    pub(crate) next_id: u64,
}

/// Whether this build may open a file with these versions.
pub(crate) fn check_version(format: u32, min: Option<u32>) -> Result<(), ProjectError> {
    let needs = min.unwrap_or(format);
    if needs == 0 || needs > format {
        return Err(ProjectError::Malformed(
            "min_version is not between 1 and format_version".into(),
        ));
    }
    if needs > FORMAT_VERSION {
        return Err(ProjectError::UnsupportedVersion {
            found: format,
            needs,
        });
    }
    Ok(())
}

impl Project {
    /// An empty 1080x1920 (vertical) project at 30 fps named "Untitled"; valid by construction.
    pub fn untitled() -> Project {
        Project::empty("Untitled", Canvas::new(1080, 1920, FrameRate::FPS_30))
    }

    pub fn new(name: &str, canvas: Canvas) -> Result<Project, ProjectError> {
        let project = Project::empty(name, canvas);
        project.validate()?;
        Ok(project)
    }

    /// An empty project to try something out in.
    pub(crate) fn scratch() -> Project {
        Project::empty("Scratch", Canvas::new(1920, 1080, FrameRate::FPS_30))
    }

    fn empty(name: &str, canvas: Canvas) -> Project {
        Project {
            format_version: FORMAT_VERSION,
            min_version: Some(LEAST_VERSION),
            name: name.to_owned(),
            kind: ProjectKind::Video,
            canvas,
            assets: Vec::new(),
            timeline: Timeline::new(Id(1)),
            markers: Vec::new(),
            pins: Vec::new(),
            captions: Captions::default(),
            groups: Vec::new(),
            teleprompter: Teleprompter::default(),
            brief: Brief::default(),
            brand: None,
            stills: Vec::new(),
            extensions: Extensions::default(),
            next_id: 2,
        }
    }

    /// Says which older versions can still open the file. A file that a newer version wrote keeps what
    /// that one said.
    pub(crate) fn stamp(&mut self) {
        if self.format_version != FORMAT_VERSION {
            return;
        }
        let guided = self.stills.iter().any(|still| !still.guides.is_empty());
        fn newer(timeline: &Timeline) -> bool {
            timeline.tracks().any(|(track, _)| {
                track.clips.iter().any(|clip| match &clip.kind {
                    ClipKind::Graphic(graphic) => graphic.needs_v8(),
                    ClipKind::Page(_) => true,
                    ClipKind::Text(content) => content.needs_v8(),
                    ClipKind::Compound { timeline } => newer(timeline),
                    _ => false,
                })
            })
        }
        let stills = self.stills.iter().filter_map(|still| still.graphic());
        let drawn = stills.clone().any(|graphic| graphic.needs_v8());
        let mut made = self.assets.iter().filter_map(|asset| asset.made.as_ref());
        let made = made.any(|made| made.how.is_some());
        let video = self.kind == ProjectKind::Video;
        let needs_v8 = !video || guided || drawn || made || newer(&self.timeline);
        self.min_version = (!needs_v8).then_some(LEAST_VERSION);
    }

    pub fn alloc_id(&mut self) -> Id {
        let id = Id(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    pub fn asset(&self, id: Id) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.id == id)
    }

    pub fn from_json(json: &str) -> Result<Project, ProjectError> {
        if json.len() > MAX_PROJECT_JSON_BYTES {
            return Err(ProjectError::TooLarge(json.len()));
        }
        let mut value: serde_json::Value =
            serde_json::from_str(json).map_err(|e| ProjectError::Malformed(e.to_string()))?;
        crate::migrate::upgrade(&mut value)?;
        let mut project: Project =
            serde_json::from_value(value).map_err(|e| ProjectError::Malformed(e.to_string()))?;
        project.validate()?;
        project.stamp();
        Ok(project)
    }

    pub fn to_json(&self) -> Result<String, ProjectError> {
        serde_json::to_string_pretty(self).map_err(|e| ProjectError::Malformed(e.to_string()))
    }

    pub fn duration(&self) -> Ticks {
        self.timeline.duration()
    }

    /// The time of the picture that stands at `time`: from the end on, where no clip is any more,
    /// that of the last frame.
    pub fn picture_time(&self, time: Ticks) -> Ticks {
        let end = self.duration();
        if time < end || end == Ticks::ZERO {
            return time;
        }
        let last = end.0 - 1;
        Ticks(last - last % self.canvas.frame_rate.ticks_per_frame().0)
    }

    pub fn clip_count(&self) -> usize {
        self.timeline.clip_count()
    }

    /// A clip of the timeline, or the picture of a still.
    pub fn clip(&self, id: Id) -> Option<&Clip> {
        let still = || self.still_of(id).map(|still| &still.clip);
        self.timeline.clip(id).or_else(still)
    }

    /// The operation that turns this project into `other`, another version of it.
    pub fn change_into(&self, other: &Project) -> crate::op::Operation {
        crate::diff::change_into(self, other)
    }

    /// What differs between this project and `other`, another version of it.
    pub fn changes_to(&self, other: &Project) -> crate::op::ChangeSet {
        crate::diff::diff(self, other).1
    }

    /// The operation that turns `later`, this project after some edits, back into it.
    pub fn way_back_from(&self, later: &Project) -> crate::op::Operation {
        crate::op::Operation::Restore {
            patch: Box::new(crate::diff::diff(self, later).0),
        }
    }

    /// Points a clip's setting, also inside a compound clip, at its measurement.
    pub fn record_analysis(&mut self, clip: Id, key: AnalysisKey) {
        visit_clips(&mut self.timeline, &mut |c| {
            if c.id != clip {
                return;
            }
            match key.method {
                Method::Stabilize => {
                    if let Some(setting) = &mut c.stabilization {
                        setting.analysis = Some(key);
                    }
                }
                Method::Deflicker => {
                    if let Some(setting) = &mut c.deflicker {
                        setting.analysis = Some(key);
                    }
                }
            }
        });
    }

    /// Marker positions, for snapping.
    pub fn marker_times(&self) -> Vec<Ticks> {
        self.markers.iter().map(|m| m.time).collect()
    }

    pub fn validate(&self) -> Result<(), ProjectError> {
        self.validate_with(&SyntaxOnly)
    }

    /// Validate, additionally checking effect ids and parameters against `registry`.
    pub fn validate_with(&self, registry: &dyn EffectRegistry) -> Result<(), ProjectError> {
        check_version(self.format_version, self.min_version)?;
        let name_chars = self.name.chars().count();
        if name_chars == 0 || name_chars > MAX_NAME_CHARS {
            return Err(ProjectError::BadName);
        }
        self.canvas.validate_size()?;
        if let crate::canvas::Background::Image { asset } = self.canvas.background {
            self.check_asset_kind(Id(0), asset, &[AssetKind::Image])?;
        }
        if !self.canvas.background.validate_value() {
            return Err(ProjectError::InvalidField {
                owner: 0,
                field: "background",
            });
        }
        for asset in &self.assets {
            validate_asset_path(&asset.path)?;
            field(asset.id, asset.extensions.validate())?;
            if let Some(facts) = &asset.facts {
                field(asset.id, facts.validate())?;
            }
            if let Some(credit) = &asset.credit {
                field(asset.id, credit.validate())?;
            }
            if let Some(made) = &asset.made {
                field(asset.id, made.validate())?;
            }
        }
        field(Id(0), self.extensions.validate())?;
        self.check_extension_size()?;
        self.validate_ids()?;
        let ctx = Ctx {
            assets: &self.assets,
            captions: &self.captions,
            registry,
        };
        validate_timeline(&ctx, &self.timeline, 0)?;
        field(Id(0), check(self.stills.len() <= MAX_STILLS, "stills"))?;
        for still in &self.stills {
            field(still.id, still.validate())?;
            validate_clip(&ctx, &still.clip, TrackKind::Overlay, 0)?;
        }
        self.check_relations()?;
        check_markers(&self.markers)?;
        field(Id(0), check(self.pins.len() <= MAX_PINS, "pins"))?;
        for pin in &self.pins {
            field(pin.id, pin.validate())?;
        }
        field(Id(0), self.captions.validate())?;
        field(Id(0), self.teleprompter.validate())?;
        field(Id(0), self.brief.validate())?;
        self.check_brand()
    }

    fn check_brand(&self) -> Result<(), ProjectError> {
        let Some(brand) = &self.brand else {
            return Ok(());
        };
        field(Id(0), brand.validate())?;
        let picture = |id| {
            let mut assets = self.assets.iter();
            assets.any(|asset| asset.id == id && asset.kind == AssetKind::Image)
        };
        let there = brand.logos.iter().all(|logo| picture(logo.asset));
        field(Id(0), check(there, "brand.logos"))
    }

    /// Extensions count together, those inside compound clips included, so that many small ones
    /// cannot fill a file either.
    fn check_extension_size(&self) -> Result<(), ProjectError> {
        fn of_timeline(timeline: &Timeline) -> usize {
            timeline
                .tracks()
                .flat_map(|(track, _)| &track.clips)
                .map(|clip| {
                    let nested = match &clip.kind {
                        ClipKind::Compound { timeline } => of_timeline(timeline),
                        _ => 0,
                    };
                    clip.extensions.bytes().saturating_add(nested)
                })
                .fold(0, usize::saturating_add)
        }
        let assets = self.assets.iter().map(|asset| asset.extensions.bytes());
        let total = assets
            .fold(self.extensions.bytes(), usize::saturating_add)
            .saturating_add(of_timeline(&self.timeline));
        if total > MAX_EXTENSION_BYTES {
            return Err(ProjectError::InvalidField {
                owner: 0,
                field: "extensions.size",
            });
        }
        Ok(())
    }

    fn check_asset_kind(
        &self,
        owner: Id,
        asset: Id,
        allowed: &[AssetKind],
    ) -> Result<(), ProjectError> {
        let found = self.asset(asset).ok_or(ProjectError::MissingAsset {
            clip: owner.0,
            asset: asset.0,
        })?;
        if allowed.contains(&found.kind) {
            Ok(())
        } else {
            Err(ProjectError::WrongAssetKind {
                owner: owner.0,
                asset: asset.0,
            })
        }
    }

    pub(crate) fn all_ids(&self) -> Vec<Id> {
        let mut ids: Vec<Id> = self.assets.iter().map(|a| a.id).collect();
        self.timeline.collect_ids(&mut ids);
        ids.extend(self.markers.iter().map(|m| m.id));
        ids.extend(self.pins.iter().map(|pin| pin.id));
        self.stills
            .iter()
            .for_each(|still| still.collect_ids(&mut ids));
        ids.extend(self.captions.cues.iter().map(|c| c.id));
        for set in &self.captions.sets {
            ids.push(set.id);
            ids.extend(set.cues.iter().map(|c| c.id));
        }
        ids.extend(self.groups.iter().map(|group| group.id));
        let links = self.timeline.tracks().flat_map(|(track, _)| &track.clips);
        ids.extend(BTreeSet::from_iter(
            links.filter_map(|clip| Some(clip.link?.id)),
        ));
        ids
    }

    /// Links and groups name things that exist, and only clips of the timeline itself have them.
    fn check_relations(&self) -> Result<(), ProjectError> {
        for group in &self.groups {
            let parent = group
                .parent
                .map(|id| self.groups.iter().find(|g| g.id == id));
            let nests_once = match parent {
                Some(Some(parent)) => parent.parent.is_none() && parent.id != group.id,
                Some(None) => false,
                None => true,
            };
            field(group.id, check(nests_once, "group.parent"))?;
            let name = group.name.as_deref().unwrap_or_default();
            field(
                group.id,
                check(name.chars().count() <= MAX_NAME_CHARS, "group.name"),
            )?;
        }
        for (track, kind) in self.timeline.tracks() {
            let mut linked = HashSet::new();
            for clip in &track.clips {
                let timed = matches!(
                    clip.kind,
                    ClipKind::Media { .. } | ClipKind::Compound { .. }
                );
                let mut once = |id| kind != TrackKind::Main || linked.insert(id);
                field(
                    clip.id,
                    check(clip.link.is_none_or(|l| timed && once(l.id)), "link"),
                )?;
                let known = |id| self.groups.iter().any(|group| group.id == id);
                field(clip.id, check(clip.group.is_none_or(known), "group"))?;
            }
        }
        Ok(())
    }

    fn validate_ids(&self) -> Result<(), ProjectError> {
        let mut seen = HashSet::new();
        for id in self.all_ids() {
            if id.0 >= self.next_id {
                return Err(ProjectError::IdBeyondCounter(id.0));
            }
            if !seen.insert(id) {
                return Err(ProjectError::DuplicateId(id.0));
            }
        }
        Ok(())
    }
}

fn check_markers(markers: &[Marker]) -> Result<(), ProjectError> {
    if markers.len() > MAX_MARKERS {
        return Err(ProjectError::InvalidField {
            owner: 0,
            field: "markers",
        });
    }
    for marker in markers {
        field(marker.id, marker.validate())?;
    }
    if markers
        .windows(2)
        .any(|w| (w[0].time, w[0].id) > (w[1].time, w[1].id))
    {
        return Err(ProjectError::InvalidField {
            owner: 0,
            field: "markers.order",
        });
    }
    Ok(())
}

pub(crate) struct Ctx<'a> {
    pub assets: &'a [Asset],
    pub captions: &'a Captions,
    pub registry: &'a dyn EffectRegistry,
}

impl Ctx<'_> {
    fn asset(&self, id: Id) -> Option<&Asset> {
        self.assets.iter().find(|a| a.id == id)
    }

    fn asset_of(&self, clip: Id, asset: Id) -> Result<&Asset, ProjectError> {
        self.asset(asset).ok_or(ProjectError::MissingAsset {
            clip: clip.0,
            asset: asset.0,
        })
    }
}

fn validate_timeline(ctx: &Ctx<'_>, timeline: &Timeline, depth: usize) -> Result<(), ProjectError> {
    if depth > MAX_NESTING {
        return Err(ProjectError::NestingTooDeep);
    }
    if timeline.overlay.len() + timeline.audio.len() + 1 > MAX_TRACKS {
        return Err(ProjectError::TooManyTracks);
    }
    for (track, kind) in timeline.tracks() {
        validate_track(ctx, track, kind, depth)?;
    }
    Ok(())
}

pub(crate) fn validate_track(
    ctx: &Ctx<'_>,
    track: &Track,
    kind: TrackKind,
    depth: usize,
) -> Result<(), ProjectError> {
    let mut previous: Option<(&Clip, Ticks)> = None;
    for clip in &track.clips {
        validate_clip(ctx, clip, kind, depth)?;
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

fn allowed_on_track(ctx: &Ctx<'_>, clip: &Clip, kind: TrackKind) -> Result<bool, ProjectError> {
    let visual = |asset: Id| -> Result<bool, ProjectError> {
        Ok(matches!(
            ctx.asset_of(clip.id, asset)?.kind,
            AssetKind::Video | AssetKind::Image
        ))
    };
    Ok(match (&clip.kind, kind) {
        (ClipKind::Media { asset }, TrackKind::Main | TrackKind::Overlay) => visual(*asset)?,
        (ClipKind::Media { asset }, TrackKind::Audio) => {
            match ctx.asset_of(clip.id, *asset)?.kind {
                AssetKind::Audio => true,
                AssetKind::Video => clip.audio.extracted_from.is_some(),
                AssetKind::Image | AssetKind::Lut | AssetKind::Font => false,
            }
        }
        (ClipKind::Freeze { asset, .. }, TrackKind::Main | TrackKind::Overlay) => visual(*asset)?,
        (
            ClipKind::Compound { .. } | ClipKind::Graphic(_) | ClipKind::Page(_),
            TrackKind::Main | TrackKind::Overlay,
        ) => true,
        (ClipKind::Sticker { asset }, TrackKind::Overlay) => visual(*asset)?,
        (ClipKind::Text(_) | ClipKind::Effect, TrackKind::Overlay) => true,
        _ => false,
    })
}

fn validate_clip(
    ctx: &Ctx<'_>,
    clip: &Clip,
    kind: TrackKind,
    depth: usize,
) -> Result<(), ProjectError> {
    let id = clip.id;
    if clip.duration <= Ticks::ZERO {
        return Err(ProjectError::EmptyClip(id.0));
    }
    if clip.start < Ticks::ZERO || clip.trim_in < Ticks::ZERO {
        return Err(ProjectError::NegativeTime(id.0));
    }
    clip.end()?;
    if !allowed_on_track(ctx, clip, kind)? {
        return Err(ProjectError::WrongTrackKind(id.0));
    }
    match &clip.kind {
        ClipKind::Text(text) => field(id, text.validate())?,
        ClipKind::Freeze { source_time, .. } => {
            field(id, check(*source_time >= Ticks::ZERO, "source_time"))?;
        }
        ClipKind::Compound { timeline } => validate_timeline(ctx, timeline, depth + 1)?,
        ClipKind::Page(page) => {
            field(id, page.validate())?;
            // What a page that is not shown mentions may be anything.
            let shown = page.problem().is_none();
            for asset in page.assets().into_iter().filter(|_| shown) {
                if ctx.asset_of(id, asset)?.kind != AssetKind::Image {
                    return Err(ProjectError::WrongAssetKind {
                        owner: id.0,
                        asset: asset.0,
                    });
                }
            }
        }
        ClipKind::Graphic(graphic) => {
            graphic.validate().map_err(|(node, field)| {
                let owner = if node.0 == 0 { id.0 } else { node.0 };
                ProjectError::InvalidField { owner, field }
            })?;
            let screens = graphic.on_screens();
            for asset in graphic.assets() {
                let kind = ctx.asset_of(id, asset)?.kind;
                let plays = kind == AssetKind::Video && screens.contains(&asset);
                if kind != AssetKind::Image && !plays {
                    return Err(ProjectError::WrongAssetKind {
                        owner: id.0,
                        asset: asset.0,
                    });
                }
            }
            for lut in graphic.luts() {
                validate_lut(ctx, id, lut)?;
            }
        }
        ClipKind::Media { .. } | ClipKind::Sticker { .. } | ClipKind::Effect => {}
    }
    let related = clip.link.is_some() || clip.group.is_some() || clip.follow;
    field(id, check(depth == 0 || !related, "nested relations"))?;
    if let Some(set) = clip.captions {
        let media = matches!(clip.kind, ClipKind::Media { .. });
        field(
            id,
            check(media && ctx.captions.set(set).is_some(), "captions"),
        )?;
    }
    validate_timing_props(clip)?;
    validate_visual_props(ctx, clip)?;
    validate_smart_props(clip)?;
    validate_effects(ctx, clip)?;
    validate_keyframes(clip)
}

fn validate_timing_props(clip: &Clip) -> Result<(), ProjectError> {
    let id = clip.id;
    let speed_applies = matches!(
        clip.kind,
        ClipKind::Media { .. }
            | ClipKind::Sticker { .. }
            | ClipKind::Compound { .. }
            | ClipKind::Page(_)
    );
    if !speed_applies && !clip.speed.is_default() {
        return Err(ProjectError::InvalidField {
            owner: id.0,
            field: "speed",
        });
    }
    clip.time_map()
        .map_err(|source| ProjectError::Speed { clip: id.0, source })?;
    let d = clip.duration;
    let sum = |a: Option<Ticks>, b: Option<Ticks>| {
        a.unwrap_or(Ticks::ZERO)
            .0
            .saturating_add(b.unwrap_or(Ticks::ZERO).0)
    };
    let (ti, to) = (
        clip.transition_in.as_ref().map(|t| t.duration),
        clip.transition_out.as_ref().map(|t| t.duration),
    );
    field(id, check(sum(ti, to) <= d.0, "transition"))?;
    field(id, clip.audio.validate(d))
}

fn validate_smart_props(clip: &Clip) -> Result<(), ProjectError> {
    field(clip.id, clip.extensions.validate())?;
    let media = matches!(&clip.kind, ClipKind::Media { .. });
    field(
        clip.id,
        check(
            clip.stabilization.is_none_or(|s| {
                let key = s.analysis.is_none_or(|key| key.method == Method::Stabilize);
                media && key && (0.0..=1.0).contains(&s.strength)
            }),
            "stabilization",
        ),
    )?;
    field(
        clip.id,
        check(
            clip.deflicker.is_none_or(|d| {
                media && d.analysis.is_none_or(|key| key.method == Method::Deflicker)
            }),
            "deflicker",
        ),
    )?;
    field(
        clip.id,
        check((!clip.slowmo && !clip.cutout) || media, "smart_processing"),
    )
}

fn validate_visual_props(ctx: &Ctx<'_>, clip: &Clip) -> Result<(), ProjectError> {
    let id = clip.id;
    field(id, clip.transform.validate())?;
    field(
        id,
        check(crate::visual::in_range(clip.opacity, 0.0, 1.0), "opacity"),
    )?;
    field(
        id,
        check(
            crate::visual::in_range(clip.motion_blur, 0.0, 1.0),
            "motion_blur",
        ),
    )?;
    if let Some(mask) = &clip.mask {
        field(id, mask.validate())?;
    }
    if let Some(key) = &clip.chroma_key {
        field(id, key.validate())?;
    }
    field(id, clip.adjustments.validate())?;
    if let Some(filter) = &clip.filter {
        field(id, filter.validate())?;
    }
    for transition in [&clip.transition_in, &clip.transition_out]
        .into_iter()
        .flatten()
    {
        field(id, transition.validate())?;
    }
    field(id, crate::motion::validate(clip))?;
    match clip.lut {
        Some(lut) => validate_lut(ctx, id, lut),
        None => Ok(()),
    }
}

fn validate_lut(ctx: &Ctx<'_>, owner: Id, lut: Id) -> Result<(), ProjectError> {
    match ctx.asset_of(owner, lut)?.kind {
        AssetKind::Lut => Ok(()),
        _ => Err(ProjectError::WrongAssetKind {
            owner: owner.0,
            asset: lut.0,
        }),
    }
}

fn validate_effects(ctx: &Ctx<'_>, clip: &Clip) -> Result<(), ProjectError> {
    if clip.effects.len() > crate::effects::MAX_EFFECTS_PER_CLIP {
        return Err(ProjectError::TooManyEffects(clip.id.0));
    }
    for effect in &clip.effects {
        field(clip.id, effect.validate())?;
        field(clip.id, effect.check_against(ctx.registry))?;
    }
    Ok(())
}

fn validate_keyframes(clip: &Clip) -> Result<(), ProjectError> {
    for (path, track) in &clip.keyframes {
        if !clip.has_property(path) || track.is_empty() {
            return Err(ProjectError::BadKeyframePath {
                clip: clip.id.0,
                path: path.to_string(),
            });
        }
        let (min, max) = path.range();
        track
            .validate(path.kind(), min, max)
            .map_err(|source| ProjectError::Keyframes {
                clip: clip.id.0,
                path: path.to_string(),
                source,
            })?;
    }
    Ok(())
}

pub(crate) fn validate_asset_path(path: &str) -> Result<(), ProjectError> {
    let bad = || ProjectError::BadAssetPath(path.to_owned());
    let rest = path.strip_prefix("media/").ok_or_else(bad)?;
    let acceptable = !rest.is_empty()
        && !path.contains('\\')
        && !path.contains('\0')
        && path.chars().all(|c| !c.is_control())
        && rest
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if acceptable { Ok(()) } else { Err(bad()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{Animation, AnimationSlot};
    use crate::visual::Transition;

    fn canvas() -> Canvas {
        Canvas::new(1080, 1920, FrameRate::FPS_30)
    }

    pub(crate) fn project_with_two_clips() -> Project {
        let mut project = Project::new("Trip", canvas()).unwrap();
        let asset = project.alloc_id();
        project.assets.push(Asset::new(
            asset,
            AssetKind::Video,
            "media/beach.mp4".into(),
        ));
        let (a, b) = (project.alloc_id(), project.alloc_id());
        let second = Ticks::from_secs(1).unwrap();
        project.timeline.main.clips = vec![
            Clip::media(a, asset, Ticks::ZERO, second, Ticks::ZERO),
            Clip::media(b, asset, second, second, second),
        ];
        project
    }

    fn rejects(f: impl Fn(&mut Project)) -> ProjectError {
        let mut project = project_with_two_clips();
        project.next_id = 10_000;
        f(&mut project);
        project.validate().unwrap_err()
    }

    #[test]
    fn a_new_project_is_valid_and_empty() {
        let project = Project::new("Untitled", canvas()).unwrap();
        assert_eq!(project.duration(), Ticks::ZERO);
        assert_eq!(project.clip_count(), 0);
        let untitled = Project::untitled();
        assert_eq!(untitled.validate(), Ok(()));
        assert_eq!(untitled, project);
        assert_eq!(untitled.next_id(), 2);
    }

    #[test]
    fn the_last_frame_stands_at_the_end() {
        let mut project = project_with_two_clips();
        let frame = FrameRate::FPS_30.ticks_per_frame().0;
        let end = project.duration();
        for time in [Ticks::ZERO, Ticks(5), Ticks(end.0 - 1)] {
            assert_eq!(project.picture_time(time), time);
        }
        assert_eq!(project.picture_time(end), Ticks(end.0 - frame));
        let later = Ticks(end.0 + 7 * frame);
        assert_eq!(project.picture_time(later), Ticks(end.0 - frame));
        // A clip that ends within a frame is in an export until that frame.
        project.timeline.main.clips[1].duration.0 += 1;
        assert_eq!(project.picture_time(project.duration()), end);
        assert_eq!(Project::untitled().picture_time(later), later);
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
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].kind = ClipKind::Media { asset: Id(999) }),
            ProjectError::MissingAsset { asset: 999, .. }
        ));
        assert!(matches!(
            rejects(|p| p.assets[0].kind = AssetKind::Audio),
            ProjectError::WrongTrackKind(_)
        ));
        assert!(matches!(
            rejects(|p| p.assets[0].kind = AssetKind::Lut),
            ProjectError::WrongTrackKind(_)
        ));
    }

    #[test]
    fn empty_and_negative_clips_are_refused() {
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].duration = Ticks::ZERO),
            ProjectError::EmptyClip(_)
        ));
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].trim_in = Ticks(-1)),
            ProjectError::NegativeTime(_)
        ));
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[1].start = Ticks(i64::MAX)),
            ProjectError::Time(_)
        ));
    }

    #[test]
    fn ids_are_unique_and_below_the_counter() {
        let taken = project_with_two_clips().timeline.main.clips[0].id;
        assert_eq!(
            rejects(|p| p.timeline.main.clips[1].id = taken),
            ProjectError::DuplicateId(taken.0)
        );
        assert_eq!(
            rejects(|p| p.timeline.main.clips[0].id = Id(10_000)),
            ProjectError::IdBeyondCounter(10_000)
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
            "media/a\nb.mp4",
            "media/a\0b.mp4",
            "media/./a.mp4",
        ] {
            let bad = path.to_owned();
            assert_eq!(
                rejects(|p| p.assets[0].path = bad.clone()),
                ProjectError::BadAssetPath(path.into()),
                "{path:?}"
            );
        }
        let mut project = project_with_two_clips();
        project.assets[0].path = "media/sub/clip one.mp4".into();
        assert!(project.validate().is_ok());
    }

    #[test]
    fn canvas_and_name_limits_hold() {
        for (w, h) in [(1081, 1920), (8, 1920), (1920, 9000), (0, 0)] {
            let bad = Canvas::new(w, h, FrameRate::FPS_30);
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
        assert!(matches!(
            rejects(|p| p.canvas.background = crate::canvas::Background::BlurMain { radius: 900.0 }),
            ProjectError::InvalidField {
                field: "background",
                ..
            }
        ));
        assert!(matches!(
            rejects(|p| p.canvas.background = crate::canvas::Background::Image { asset: Id(1) }),
            ProjectError::MissingAsset { .. }
        ));
        assert!(matches!(
            rejects(|p| p.canvas.background = crate::canvas::Background::Image {
                asset: p.assets[0].id
            }),
            ProjectError::WrongAssetKind { .. }
        ));
        let mut ok = project_with_two_clips();
        let image = ok.alloc_id();
        ok.assets
            .push(Asset::new(image, AssetKind::Image, "media/bg.png".into()));
        ok.canvas.background = crate::canvas::Background::Image { asset: image };
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn hostile_files_are_rejected_not_trusted() {
        assert!(matches!(
            Project::from_json("{"),
            Err(ProjectError::Malformed(_))
        ));
        assert!(matches!(
            Project::from_json("[]"),
            Err(ProjectError::Malformed(_))
        ));
        assert!(matches!(
            Project::from_json("null"),
            Err(ProjectError::Malformed(_))
        ));
        assert_eq!(
            Project::from_json(&" ".repeat(MAX_PROJECT_JSON_BYTES + 1)),
            Err(ProjectError::TooLarge(MAX_PROJECT_JSON_BYTES + 1))
        );
        let base: serde_json::Value =
            serde_json::from_str(&project_with_two_clips().to_json().unwrap()).unwrap();
        let mut value = base.clone();
        value["format_version"] = serde_json::json!(FORMAT_VERSION + 1);
        value["min_version"] = serde_json::Value::Null;
        assert_eq!(
            Project::from_json(&value.to_string()),
            Err(ProjectError::UnsupportedVersion {
                found: FORMAT_VERSION + 1,
                needs: FORMAT_VERSION + 1,
            })
        );
        let mut value = base.clone();
        value["canvas"]["frame_rate"] = serde_json::json!({"num": 11, "den": 1});
        assert!(matches!(
            Project::from_json(&value.to_string()),
            Err(ProjectError::Malformed(_))
        ));
        let mut value = base;
        value["surprise"] = serde_json::json!(1);
        assert!(matches!(
            Project::from_json(&value.to_string()),
            Err(ProjectError::Malformed(_))
        ));
        let deep = format!("{}1{}", "[".repeat(500), "]".repeat(500));
        assert!(matches!(
            Project::from_json(&deep),
            Err(ProjectError::Malformed(_))
        ));
    }

    #[test]
    fn clip_kinds_belong_on_the_right_tracks() {
        let mut project = project_with_two_clips();
        let text = project.alloc_id();
        let clip = Clip::new(
            text,
            ClipKind::Text(Box::new(crate::text::TextContent::new("hi"))),
            Ticks::ZERO,
            Ticks(100),
            Ticks::ZERO,
        );
        let mut on_main = project.clone();
        on_main.timeline.main.clips = vec![clip.clone()];
        assert_eq!(
            on_main.validate(),
            Err(ProjectError::WrongTrackKind(text.0))
        );
        let track = project.alloc_id();
        project.timeline.overlay.push(Track {
            id: track,
            clips: vec![clip.clone()],
            ..Track::new(track)
        });
        assert_eq!(project.validate(), Ok(()));
        let mut on_audio = project.clone();
        on_audio.timeline.overlay.clear();
        on_audio.timeline.audio.push(Track {
            id: track,
            clips: vec![clip],
            ..Track::new(track)
        });
        assert_eq!(
            on_audio.validate(),
            Err(ProjectError::WrongTrackKind(text.0))
        );
    }

    #[test]
    fn extracted_video_audio_may_sit_on_audio_tracks() {
        let mut project = project_with_two_clips();
        let (track, clip) = (project.alloc_id(), project.alloc_id());
        let asset = project.assets[0].id;
        let mut audio = Clip::media(clip, asset, Ticks::ZERO, Ticks(100), Ticks::ZERO);
        project.timeline.audio.push(Track {
            id: track,
            clips: vec![audio.clone()],
            ..Track::new(track)
        });
        assert_eq!(
            project.validate(),
            Err(ProjectError::WrongTrackKind(clip.0))
        );
        audio.audio.extracted_from = Some(project.timeline.main.clips[0].id);
        project.timeline.audio[0].clips = vec![audio];
        assert_eq!(project.validate(), Ok(()));
    }

    #[test]
    fn property_validation_surfaces_field_names() {
        let field_of = |f: &dyn Fn(&mut Clip)| match rejects(|p| f(&mut p.timeline.main.clips[0])) {
            ProjectError::InvalidField { field, .. } => field,
            other => panic!("{other:?}"),
        };
        assert_eq!(field_of(&|c| c.opacity = 2.0), "opacity");
        assert_eq!(field_of(&|c| c.opacity = f64::NAN), "opacity");
        assert_eq!(field_of(&|c| c.transform.scale_x = 0.0), "scale_x");
        assert_eq!(field_of(&|c| c.adjustments.contrast = 500.0), "contrast");
        assert_eq!(
            field_of(&|c| c.mask = Some(crate::visual::Mask {
                feather: 500.0,
                ..crate::visual::Mask::new(crate::visual::MaskShape::Circle)
            })),
            "mask.feather"
        );
        assert_eq!(
            field_of(&|c| c.chroma_key = Some(crate::visual::ChromaKey {
                color: Rgba::GREEN,
                intensity: 500.0,
                shadow: 0.0
            })),
            "chroma_key.intensity"
        );
        assert_eq!(
            field_of(&|c| c.filter = Some(crate::visual::Filter {
                id: "bad id".into(),
                intensity: 1.0
            })),
            "filter.id"
        );
        assert_eq!(field_of(&|c| c.audio.pan = 9.0), "audio.pan");
        let tr = |d| {
            Some(Transition {
                kind: "fade".into(),
                duration: Ticks(d),
                ease: crate::keyframe::Interpolation::Linear,
            })
        };
        assert_eq!(
            field_of(&|c| {
                c.transition_in = tr(c.duration.0);
                c.transition_out = tr(1);
            }),
            "transition"
        );
        assert_eq!(
            field_of(&|c| c.transition_in = tr(0)),
            "transition.duration"
        );
        let fade = |d| Animation::new("fade", AnimationSlot::In, Ticks(d));
        let mut waits = fade(1);
        waits.delay = Ticks(-1);
        let mut lost = fade(1);
        lost.node = Some(Id(99));
        for (animation, field) in [
            (fade(0), "animation.duration"),
            (waits, "animation.delay"),
            (lost, "animation.node"),
        ] {
            assert_eq!(field_of(&|c| c.animations = vec![animation.clone()]), field);
        }
    }

    #[test]
    fn speed_lut_effects_and_keyframes_are_validated() {
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].speed.rate = crate::rational::Rational::ZERO),
            ProjectError::Speed { .. }
        ));
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].lut = Some(Id(777))),
            ProjectError::MissingAsset { .. }
        ));
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].lut = Some(p.assets[0].id)),
            ProjectError::WrongAssetKind { .. }
        ));
        let mut ok = project_with_two_clips();
        let lut = ok.alloc_id();
        ok.assets
            .push(Asset::new(lut, AssetKind::Lut, "media/warm.cube".into()));
        ok.timeline.main.clips[0].lut = Some(lut);
        assert_eq!(ok.validate(), Ok(()));

        let effect = |uid, id: &str| crate::effects::EffectInstance {
            uid: Id(uid),
            version: 1,
            id: id.into(),
            params: Default::default(),
            enabled: true,
        };
        assert!(matches!(
            rejects(|p| p.timeline.main.clips[0].effects = vec![effect(9000, "bad id")]),
            ProjectError::InvalidField {
                field: "effect.id",
                ..
            }
        ));
        assert_eq!(
            rejects(|p| p.timeline.main.clips[0].effects =
                (0..33).map(|i| effect(i + 100, "e")).collect()),
            ProjectError::TooManyEffects(project_with_two_clips().timeline.main.clips[0].id.0)
        );
        let registry = crate::effects::StaticRegistry::new();
        let mut with_effect = project_with_two_clips();
        with_effect.next_id = 6000;
        with_effect.timeline.main.clips[0].effects = vec![effect(5000, "blur")];
        assert_eq!(with_effect.validate(), Ok(()));
        assert!(matches!(
            with_effect.validate_with(&registry),
            Err(ProjectError::InvalidField {
                field: "effect.unknown",
                ..
            })
        ));

        let track = |pairs: &[(i64, f64)]| {
            crate::keyframe::KeyframeTrack::new(
                pairs
                    .iter()
                    .map(|(t, v)| crate::keyframe::Keyframe {
                        time: Ticks(*t),
                        value: (*v).into(),
                        interpolation: crate::keyframe::Interpolation::Linear,
                    })
                    .collect(),
            )
            .unwrap()
        };
        let mut good = project_with_two_clips();
        good.timeline.main.clips[0].keyframes.insert(
            crate::property::PropertyPath::Opacity,
            track(&[(0, 0.0), (10, 1.0)]),
        );
        assert_eq!(good.validate(), Ok(()));
        let bad_value = rejects(|p| {
            p.timeline.main.clips[0]
                .keyframes
                .insert(crate::property::PropertyPath::Opacity, track(&[(0, 5.0)]));
        });
        assert!(matches!(
            bad_value,
            ProjectError::Keyframes {
                source: KeyframeError::BadValue,
                ..
            }
        ));
        let empty = rejects(|p| {
            p.timeline.main.clips[0]
                .keyframes
                .insert(crate::property::PropertyPath::Opacity, track(&[]));
        });
        assert!(matches!(empty, ProjectError::BadKeyframePath { .. }));
        let no_mask = rejects(|p| {
            p.timeline.main.clips[0].keyframes.insert(
                crate::property::PropertyPath::Mask(crate::property::MaskParam::Feather),
                track(&[(0, 1.0)]),
            );
        });
        assert!(matches!(no_mask, ProjectError::BadKeyframePath { .. }));
        let ghost = rejects(|p| {
            p.timeline.main.clips[0].keyframes.insert(
                crate::property::PropertyPath::Effect {
                    uid: Id(5),
                    param: "x".into(),
                },
                track(&[(0, 1.0)]),
            );
        });
        assert!(matches!(ghost, ProjectError::BadKeyframePath { .. }));
    }

    #[test]
    fn text_and_freeze_rules() {
        let mut project = project_with_two_clips();
        let overlay = project.alloc_id();
        let (freeze, text) = (project.alloc_id(), project.alloc_id());
        let asset = project.assets[0].id;
        let freeze_clip = Clip::new(
            freeze,
            ClipKind::Freeze {
                asset,
                source_time: Ticks(5),
            },
            Ticks::ZERO,
            Ticks(10),
            Ticks::ZERO,
        );
        let mut text_clip = Clip::new(
            text,
            ClipKind::Text(Box::new(crate::text::TextContent::new("x"))),
            Ticks(10),
            Ticks(10),
            Ticks::ZERO,
        );
        project.timeline.overlay.push(Track {
            id: overlay,
            clips: vec![freeze_clip, text_clip.clone()],
            ..Track::new(overlay)
        });
        assert_eq!(project.validate(), Ok(()));
        let mut negative = project.clone();
        negative.timeline.overlay[0].clips[0].kind = ClipKind::Freeze {
            asset,
            source_time: Ticks(-1),
        };
        assert!(matches!(
            negative.validate(),
            Err(ProjectError::InvalidField {
                field: "source_time",
                ..
            })
        ));
        text_clip.speed.rate = crate::rational::Rational::from_int(2);
        project.timeline.overlay[0].clips[1] = text_clip;
        assert!(matches!(
            project.validate(),
            Err(ProjectError::InvalidField { field: "speed", .. })
        ));
    }

    #[test]
    fn compound_clips_nest_and_are_depth_limited() {
        let mut project = project_with_two_clips();
        let asset = project.assets[0].id;
        let mut inner = Timeline::new(project.alloc_id());
        inner.main.clips = vec![Clip::media(
            project.alloc_id(),
            asset,
            Ticks::ZERO,
            Ticks(50),
            Ticks::ZERO,
        )];
        let id = project.alloc_id();
        let compound = Clip::new(
            id,
            ClipKind::Compound {
                timeline: Box::new(inner.clone()),
            },
            Ticks::from_secs(5).unwrap(),
            Ticks(50),
            Ticks::ZERO,
        );
        project.timeline.main.clips.push(compound);
        assert_eq!(project.validate(), Ok(()));
        let mut dup = project.clone();
        if let ClipKind::Compound { timeline } = &mut dup.timeline.main.clips[2].kind {
            timeline.main.clips[0].id = id;
        }
        assert_eq!(dup.validate(), Err(ProjectError::DuplicateId(id.0)));
        let mut deep = Timeline::new(project.alloc_id());
        for _ in 0..=MAX_NESTING {
            let mut wrapper = Timeline::new(project.alloc_id());
            wrapper.main.clips = vec![Clip::new(
                project.alloc_id(),
                ClipKind::Compound {
                    timeline: Box::new(deep),
                },
                Ticks::ZERO,
                Ticks(5),
                Ticks::ZERO,
            )];
            deep = wrapper;
        }
        project.timeline.main.clips[2].kind = ClipKind::Compound {
            timeline: Box::new(deep),
        };
        assert_eq!(project.validate(), Err(ProjectError::NestingTooDeep));
    }

    #[test]
    fn too_many_tracks_and_marker_rules() {
        assert_eq!(
            rejects(|p| {
                for _ in 0..MAX_TRACKS {
                    let id = p.alloc_id();
                    p.timeline.overlay.push(Track::new(id));
                }
            }),
            ProjectError::TooManyTracks
        );
        let mut project = project_with_two_clips();
        let (a, b) = (project.alloc_id(), project.alloc_id());
        project.markers = vec![
            Marker {
                id: a,
                time: Ticks(5),
                label: "a".into(),
                color: Rgba::WHITE,
                follow: false,
            },
            Marker {
                id: b,
                time: Ticks(9),
                label: "b".into(),
                color: Rgba::WHITE,
                follow: false,
            },
        ];
        assert_eq!(project.validate(), Ok(()));
        project.markers.reverse();
        assert!(matches!(
            project.validate(),
            Err(ProjectError::InvalidField {
                field: "markers.order",
                ..
            })
        ));
        project.markers.reverse();
        project.markers[0].time = Ticks(-1);
        assert!(matches!(
            project.validate(),
            Err(ProjectError::InvalidField {
                field: "marker.time",
                ..
            })
        ));
        project.markers[0].time = Ticks(1);
        project.markers[0].label = "x".repeat(201);
        assert!(matches!(
            project.validate(),
            Err(ProjectError::InvalidField {
                field: "marker.label",
                ..
            })
        ));
        project.markers = (0..=MAX_MARKERS as u64)
            .map(|i| Marker {
                id: Id(100 + i),
                time: Ticks(0),
                label: String::new(),
                color: Rgba::WHITE,
                follow: false,
            })
            .collect();
        project.next_id = 100_000;
        assert!(matches!(
            project.validate(),
            Err(ProjectError::InvalidField {
                field: "markers",
                ..
            })
        ));
    }

    #[test]
    fn captions_are_validated_and_counted_in_ids() {
        let mut project = project_with_two_clips();
        let id = project.alloc_id();
        let mut cue = crate::caption::Cue::new(Ticks(0), Ticks(10), "hello");
        cue.id = id;
        project.captions.cues.push(cue.clone());
        assert_eq!(project.validate(), Ok(()));
        project.captions.cues.push(cue);
        assert_eq!(project.validate(), Err(ProjectError::DuplicateId(id.0)));
        project.captions.cues.pop();
        project.captions.cues[0].end = Ticks(0);
        assert!(matches!(
            project.validate(),
            Err(ProjectError::InvalidField {
                field: "cue.time",
                ..
            })
        ));
    }

    #[test]
    fn timeline_helpers() {
        let project = project_with_two_clips();
        let tl = &project.timeline;
        let first = tl.main.clips[0].id;
        let loc = tl.find_clip(first).unwrap();
        assert_eq!((loc.kind, loc.index), (TrackKind::Main, 0));
        assert!(tl.find_clip(Id(9999)).is_none());
        assert_eq!(tl.clip(first).map(|c| c.id), Some(first));
        assert!(tl.track(Id(9999)).is_none());
        assert_eq!(tl.track(tl.main.id).map(|t| t.1), Some(TrackKind::Main));
        let mut project = project;
        let (overlay, audio) = (project.alloc_id(), project.alloc_id());
        project.timeline.overlay.push(Track {
            id: overlay,
            clips: vec![],
            ..Track::new(overlay)
        });
        project.timeline.audio.push(Track {
            id: audio,
            clips: vec![],
            ..Track::new(audio)
        });
        let main_id = project.timeline.main.id;
        assert_eq!(
            project.timeline.track_mut(main_id).map(|t| t.1),
            Some(TrackKind::Main)
        );
        assert_eq!(
            project.timeline.track_mut(overlay).map(|t| t.1),
            Some(TrackKind::Overlay)
        );
        assert_eq!(
            project.timeline.track_mut(audio).map(|t| t.1),
            Some(TrackKind::Audio)
        );
        assert!(project.timeline.track_mut(Id(9999)).is_none());
        let kinds: Vec<_> = project.timeline.tracks().map(|(_, k)| k).collect();
        assert_eq!(
            kinds,
            [TrackKind::Main, TrackKind::Overlay, TrackKind::Audio]
        );
        assert_eq!(project.marker_times(), Vec::<Ticks>::new());
        assert!(project.clip(first).is_some());
    }

    #[test]
    fn refresh_ids_renames_everything_and_keyframe_paths() {
        let mut clip = Clip::media(Id(5), Id(1), Ticks::ZERO, Ticks(10), Ticks::ZERO);
        clip.effects = vec![crate::effects::EffectInstance {
            uid: Id(6),
            version: 1,
            id: "blur".into(),
            params: [("radius".to_owned(), crate::effects::ParamValue::Float(1.0))].into(),
            enabled: true,
        }];
        clip.keyframes.insert(
            crate::property::PropertyPath::Effect {
                uid: Id(6),
                param: "radius".into(),
            },
            crate::keyframe::KeyframeTrack::default(),
        );
        clip.keyframes.insert(
            crate::property::PropertyPath::Opacity,
            crate::keyframe::KeyframeTrack::default(),
        );
        let mut next = 100;
        clip.refresh_ids(&mut || {
            next += 1;
            Id(next)
        });
        assert_eq!(clip.id, Id(101));
        assert_eq!(clip.effects[0].uid, Id(102));
        assert!(
            clip.keyframes
                .contains_key(&crate::property::PropertyPath::Effect {
                    uid: Id(102),
                    param: "radius".into()
                })
        );
        assert!(
            clip.keyframes
                .contains_key(&crate::property::PropertyPath::Opacity)
        );
        let mut ids = Vec::new();
        clip.collect_ids(&mut ids);
        assert_eq!(ids, vec![Id(101), Id(102)]);
        assert_eq!(clip.asset(), Some(Id(1)));
        assert_eq!(
            clip.base_value(&crate::property::PropertyPath::Effect {
                uid: Id(102),
                param: "radius".into()
            }),
            Some(1.0)
        );
    }
}
