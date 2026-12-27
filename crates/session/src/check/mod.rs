//! Looking over an edit: mistakes that can be measured ([`Finding`]), and numbers about its craft
//! ([`Measures`]) that are no verdict. It works on this device, costs nothing and changes nothing.
//!
//! The limits are cautious. A finding should be worth a look every time, because a list full of
//! false alarms is not read.

mod brand;
mod design;
mod job;
mod measure;
mod motion;
mod picture;
mod sound;
mod text;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use reframe_core::canvas::AspectPreset;
use reframe_core::caption::Word;
use reframe_core::{AssetKind, Id, Project, TICKS_PER_SECOND, Ticks};
use reframe_media::{CancelToken, MediaError};
use reframe_render::CutoutResolver;
use serde::Serialize;

pub use design::StillCheck;
pub(crate) use job::CheckJob;
pub use measure::Measures;

use crate::error::{AppError, Result};
use crate::footage::{Ask, FootageIndex, Known, Part};
use crate::media::AssetInfo;
use crate::page::layers::as_graphics;
use crate::state::EditorState;

/// More findings of one kind than this say nothing new.
const MOST_OF_A_KIND: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Everybody would call it a mistake.
    Error,
    /// Most likely a mistake.
    Warning,
    /// It may be wanted.
    Note,
}

/// Stable names; the words of a finding may change, these may not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    MissingMedia,
    Gap,
    BlackPicture,
    FrozenPicture,
    DarkPicture,
    BlurredPicture,
    FlashFrame,
    RepeatedFootage,
    CutWord,
    ClippedAudio,
    LoudnessOffTarget,
    MusicOverSpeech,
    TextCutOff,
    TextOutsideSafeArea,
    TextTooSmall,
    TextTooBrief,
    TextOverlap,
    TextLowContrast,
    OutsideBrand,
    CaptionsOverlap,
    LeavesPicture,
    PartsCollide,
    EndsElsewhere,
    TooMuchAtOnce,
    AlmostTogether,
    StopsDead,
    WrongLength,
    WrongShape,
    WrongFrameRate,
    TextOnBusyPart,
    LayerUnseen,
    PictureEnlarged,
    CutoutFringe,
    NearlyAligned,
    UnevenMargins,
    TooManyFonts,
}

impl Code {
    /// In the order they are told when they weigh the same.
    pub const ALL: [Code; 36] = [
        Code::MissingMedia,
        Code::Gap,
        Code::BlackPicture,
        Code::FrozenPicture,
        Code::DarkPicture,
        Code::BlurredPicture,
        Code::FlashFrame,
        Code::RepeatedFootage,
        Code::CutWord,
        Code::ClippedAudio,
        Code::LoudnessOffTarget,
        Code::MusicOverSpeech,
        Code::TextCutOff,
        Code::TextOutsideSafeArea,
        Code::TextTooSmall,
        Code::TextTooBrief,
        Code::TextOverlap,
        Code::TextLowContrast,
        Code::OutsideBrand,
        Code::CaptionsOverlap,
        Code::LeavesPicture,
        Code::PartsCollide,
        Code::EndsElsewhere,
        Code::TooMuchAtOnce,
        Code::AlmostTogether,
        Code::StopsDead,
        Code::WrongLength,
        Code::WrongShape,
        Code::WrongFrameRate,
        Code::TextOnBusyPart,
        Code::LayerUnseen,
        Code::PictureEnlarged,
        Code::CutoutFringe,
        Code::NearlyAligned,
        Code::UnevenMargins,
        Code::TooManyFonts,
    ];

    pub fn severity(self) -> Severity {
        match self {
            Code::MissingMedia | Code::TextCutOff | Code::ClippedAudio | Code::Gap => {
                Severity::Error
            }
            Code::DarkPicture
            | Code::BlurredPicture
            | Code::RepeatedFootage
            | Code::OutsideBrand
            | Code::EndsElsewhere
            | Code::AlmostTogether
            | Code::StopsDead
            | Code::NearlyAligned
            | Code::UnevenMargins
            | Code::TooManyFonts => Severity::Note,
            _ => Severity::Warning,
        }
    }

    /// What usually helps.
    pub fn fix(self) -> &'static str {
        match self {
            Code::MissingMedia => "put the file back, or use another one",
            Code::Gap => "close the gap, lengthen a neighbour, or put a picture there",
            Code::BlackPicture => "cut this part out, or choose another part of the file",
            Code::FrozenPicture => "cut it shorter, or choose another part of the file",
            Code::DarkPicture => "raise the exposure, or choose another shot",
            Code::BlurredPicture => "choose another shot",
            Code::FlashFrame => "trim it away, or make the shot longer",
            Code::RepeatedFootage => {
                "use another shot the second time, unless the repeat is wanted"
            }
            Code::CutWord => "move the cut to before or after the word",
            Code::ClippedAudio => "lower the volume of the loudest clips",
            Code::LoudnessOffTarget => "change the volume, or export with a loudness",
            Code::MusicOverSpeech => "lower the music or switch on ducking for it",
            Code::TextCutOff | Code::TextOutsideSafeArea => {
                "move it towards the middle, make it smaller or break the line"
            }
            Code::TextTooSmall => "make it larger",
            Code::TextTooBrief => "show it longer, or say it in fewer words",
            Code::TextOverlap => "move one of them, or show them one after the other",
            Code::TextLowContrast => "give it an outline or a background, or another colour",
            Code::OutsideBrand => {
                "take the colour or font from the brand kit, unless it is meant to differ"
            }
            Code::CaptionsOverlap => "end the first one where the second one begins",
            Code::LeavesPicture => "move it less, or place it further in",
            Code::PartsCollide => "let one arrive after the other, or from another side",
            Code::EndsElsewhere => "end the movement where the part was placed, or place it there",
            Code::TooMuchAtOnce => "let them come one after the other, the most important first",
            Code::AlmostTogether => "start them on the same frame, or clearly apart",
            Code::StopsDead => "choose an ease that slows down at the end",
            Code::WrongLength => "cut or add material",
            Code::WrongShape => "change the canvas, then look at the framing of every shot",
            Code::WrongFrameRate => "change the frame rate of the canvas",
            Code::TextOnBusyPart => {
                "move it to a calm part, or put a shape, a shade or a blur behind it"
            }
            Code::LayerUnseen => "bring it to the front, move it in, or delete it",
            Code::PictureEnlarged => "show it smaller, or use a larger picture",
            Code::CutoutFringe => {
                "correct the cutout with the brush, or put it on a ground like the old one"
            }
            Code::NearlyAligned => "put them in one line, or clearly apart",
            Code::UnevenMargins => "leave the same room on both sides",
            Code::TooManyFonts => "use one or two fonts, and few sizes",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub code: Code,
    pub severity: Severity,
    /// The part of the timeline it is about; all of it for a finding about the whole.
    pub from: Ticks,
    pub to: Ticks,
    pub clips: Vec<Id>,
    /// Layers of a graphic.
    pub nodes: Vec<Id>,
    pub message: String,
}

/// What the video should be, as far as it is known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub duration: Option<Ticks>,
    /// Width and height as a ratio.
    pub shape: Option<(u32, u32)>,
    pub frame_rate: Option<f64>,
    pub loudness_lufs: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// Of the project, as it was checked.
    pub revision: u64,
    /// The clip of the still that was looked over, and not the timeline.
    pub still: Option<Id>,
    pub findings: Vec<Finding>,
    /// Findings left out because there were too many of a kind.
    pub left_out: usize,
    pub measures: Measures,
    /// The same numbers for the video to compare with.
    pub reference: Option<Measures>,
    /// What could not be looked at, and why.
    pub unchecked: Vec<String>,
}

/// An edit that is ready to be looked over, away from the session.
pub struct Check {
    project: Arc<Project>,
    revision: u64,
    root: PathBuf,
    infos: HashMap<Id, AssetInfo>,
    index: FootageIndex,
    cutout: Option<Arc<dyn CutoutResolver>>,
    target: Target,
    reference: Option<Id>,
}

/// What the parts of the check share.
pub(crate) use text::of_still as still_flaws;

struct Bench<'a> {
    project: &'a Project,
    infos: &'a HashMap<Id, AssetInfo>,
    known: HashMap<Id, Known>,
    words: HashMap<Id, Vec<Word>>,
    findings: Vec<Finding>,
    unchecked: Vec<String>,
    /// Clips that are pages, and graphics only here.
    pages: HashSet<Id>,
}

impl Bench<'_> {
    fn add(&mut self, code: Code, span: (Ticks, Ticks), clips: &[Id], message: String) {
        self.findings.push(Finding {
            code,
            severity: code.severity(),
            from: span.0,
            to: span.1,
            clips: clips.to_vec(),
            nodes: Vec::new(),
            message,
        });
    }

    /// The layers of a page are nothing that anybody can choose.
    fn forget_layers(&mut self) {
        for finding in &mut self.findings {
            if finding.clips.iter().any(|clip| self.pages.contains(clip)) {
                finding.nodes.clear();
                finding.message = without_parts(&finding.message);
            }
        }
    }

    /// Something about layers of a still.
    fn about(&mut self, code: Code, nodes: &[Id], message: String) {
        self.add(code, self.whole(), &[], message);
        if let Some(finding) = self.findings.last_mut() {
            finding.nodes = nodes.to_vec();
        }
    }

    fn whole(&self) -> (Ticks, Ticks) {
        (Ticks::ZERO, self.project.duration())
    }

    /// What a file is called.
    fn name(&self, media: Id) -> String {
        let info = self.infos.get(&media);
        info.map_or_else(|| format!("file {}", media.0), |info| info.name.clone())
    }

    fn said(&self, media: Id) -> Option<&[Word]> {
        self.words.get(&media).map(Vec::as_slice)
    }
}

/// A message without the numbers of layers: `"Price" (part 12)`.
fn without_parts(message: &str) -> String {
    const PART: &str = " (part ";
    let mut parts = message.split(PART);
    let mut made = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let after = part.split_once(')').map_or(part, |(_, after)| after);
        made.push_str(after);
    }
    made
}

fn stop(cancel: &CancelToken) -> Result<()> {
    match cancel.is_cancelled() {
        true => Err(MediaError::Cancelled.into()),
        false => Ok(()),
    }
}

fn seconds(time: Ticks) -> String {
    let text = format!("{:.2}", time.as_secs_f64());
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn from_seconds(seconds: f64) -> Ticks {
    Ticks((seconds * TICKS_PER_SECOND as f64).round() as i64)
}

impl EditorState {
    /// Whether `id` can be an example to compare with.
    pub(crate) fn is_video(&self, id: Id) -> Result<()> {
        let info = self.asset_info(id);
        let video = info.is_some_and(|info| info.kind == AssetKind::Video && !info.missing);
        video
            .then_some(())
            .ok_or_else(|| AppError::missing("the reference is no video of this project"))
    }

    /// Gets the open project ready to be looked over. What `target` leaves open comes from the
    /// project's brief, also the video to compare the numbers with when `reference` names none.
    pub fn check(&self, target: Target, reference: Option<Id>) -> Result<Check> {
        let project = self.project();
        if project.duration() <= Ticks::ZERO {
            return Err(AppError::state("the timeline is empty"));
        }
        if let Some(id) = reference {
            self.is_video(id)?;
        }
        let brief = &project.brief;
        // The file of the brief may be gone meanwhile, which is no mistake of this check.
        let usual = brief.reference.filter(|id| self.is_video(*id).is_ok());
        let reference = reference.or(usual);
        let target = Target {
            duration: target.duration.or(brief.length),
            shape: target.shape.or(brief.aspect.map(AspectPreset::ratio)),
            ..target
        };
        Ok(Check {
            project: Arc::new(project.clone()),
            revision: self.revision(),
            root: self.root(),
            infos: self.assets.all().clone(),
            index: self.footage(),
            cutout: self.cutout_for(project),
            target,
            reference,
        })
    }
}

impl Check {
    /// Looks it over. The first time this reads all footage that is used, which takes a while.
    pub fn run(&self, cancel: &CancelToken) -> Result<Report> {
        let pages = as_graphics(&self.project, &self.root, cancel)?;
        let mut bench = self.gather(cancel)?;
        picture::look(&mut bench);
        let mix = sound::listen(&mut bench, &self.root, self.target.loudness_lufs, cancel)?;
        // From here on it is about where things are, which a graphic can tell.
        if let Some((shown, pages)) = &pages {
            bench.project = shown;
            bench.pages.clone_from(pages);
        }
        text::read(&mut bench, &self.root, self.cutout.as_ref(), cancel)?;
        motion::watch(&mut bench, cancel)?;
        bench.project = &self.project;
        bench.forget_layers();
        brand::compare(&mut bench);
        self.deliver(&mut bench);
        let measures = measure::of_timeline(&bench, mix.as_ref());
        let reference = self.reference.map(|id| {
            let known = bench.known.get(&id).cloned().unwrap_or_default();
            measure::of_file(&known, bench.said(id))
        });
        let (findings, left_out) = sorted(bench.findings);
        Ok(Report {
            revision: self.revision,
            still: None,
            findings,
            left_out,
            measures,
            reference,
            unchecked: bench.unchecked,
        })
    }

    /// Waits for everything that is known about the files in use.
    fn gather(&self, cancel: &CancelToken) -> Result<Bench<'_>> {
        self.index.read_all(cancel)?;
        let project = &*self.project;
        let heard = project.heard_media();
        let mut seen = picture::media(project);
        seen.extend(self.reference);
        let mut asks: Vec<(Id, Part, Result<Ask>)> = Vec::new();
        let mut want = |id: Id, part: Part| {
            let info = self.infos.get(&id);
            let has = info.is_some_and(|info| match part {
                Part::Picture => info.kind == AssetKind::Video && info.has_video,
                Part::Sound | Part::Speech => info.has_audio,
            });
            if has && info.is_some_and(|info| !info.missing && info.error.is_none()) {
                asks.push((id, part, self.index.ask(id, part, None)));
            }
        };
        seen.iter().for_each(|id| want(*id, Part::Picture));
        let listened = || heard.iter().chain(&self.reference);
        listened().for_each(|id| want(*id, Part::Sound));
        let speaks = self.index.speech_missing().is_none();
        if speaks {
            listened().for_each(|id| want(*id, Part::Speech));
        }
        let mut bench = Bench {
            project,
            infos: &self.infos,
            known: HashMap::new(),
            words: HashMap::new(),
            findings: Vec::new(),
            unchecked: Vec::new(),
            pages: HashSet::new(),
        };
        for (id, part, ask) in asks {
            match ask.and_then(|ask| ask.wait(cancel, |_, _| ())) {
                Ok(_) => {}
                Err(error) if error.is_cancelled() => return Err(error),
                Err(error) => {
                    let what = match part {
                        Part::Picture => "the picture",
                        Part::Sound => "the sound",
                        Part::Speech => "the speech",
                    };
                    let name = bench.name(id);
                    bench.unchecked.push(format!("{what} of {name}: {error}"));
                }
            }
        }
        for id in seen.into_iter().chain(heard.iter().copied()) {
            let known = self.index.known(id);
            if let Some(speech) = &known.speech {
                bench.words.insert(id, speech.words());
            }
            bench.known.insert(id, known);
        }
        if !speaks && heard.iter().any(|id| !bench.words.contains_key(id)) {
            let reason = "words that a cut goes through: the speech model is not installed";
            bench.unchecked.push(reason.to_owned());
        }
        if project.timeline.tracks().any(|(track, _)| {
            let mut clips = track.clips.iter();
            clips.any(|clip| matches!(clip.kind, reframe_core::ClipKind::Compound { .. }))
        }) {
            let inside = "what is inside of compound clips, except for missing files and words";
            bench.unchecked.push(inside.to_owned());
        }
        Ok(bench)
    }

    /// Compares the project with what was asked for.
    fn deliver(&self, bench: &mut Bench) {
        let whole = bench.whole();
        let duration = whole.1;
        if let Some(wanted) = self.target.duration {
            let spare = (wanted.0 / 50).max(TICKS_PER_SECOND / 2);
            if (duration.0 - wanted.0).abs() > spare {
                let (is, should) = (seconds(duration), seconds(wanted));
                let message = format!("it is {is} s long and should be {should} s");
                bench.add(Code::WrongLength, whole, &[], message);
            }
        }
        let canvas = &self.project.canvas;
        if let Some((width, height)) = self.target.shape {
            let is = f64::from(canvas.width) / f64::from(canvas.height);
            let should = f64::from(width) / f64::from(height);
            if (is / should - 1.0).abs() > 0.01 {
                let size = format!("{}x{}", canvas.width, canvas.height);
                let message = format!("the canvas is {size}, which is not {width}:{height}");
                bench.add(Code::WrongShape, whole, &[], message);
            }
        }
        let rate = canvas.frame_rate.as_f64();
        if let Some(wanted) = self.target.frame_rate.filter(|w| (rate - w).abs() > 0.01) {
            let message = format!("it has {rate:.3} pictures a second and should have {wanted}");
            bench.add(Code::WrongFrameRate, whole, &[], message);
        }
    }
}

/// The worst first, then by time, with the limit for each kind.
fn sorted(mut findings: Vec<Finding>) -> (Vec<Finding>, usize) {
    findings.sort_by_key(|finding| (finding.severity, finding.from, finding.code));
    let all = findings.len();
    let mut counts: HashMap<Code, usize> = HashMap::new();
    findings.retain(|finding| {
        let count = counts.entry(finding.code).or_default();
        *count += 1;
        *count <= MOST_OF_A_KIND
    });
    let left_out = all - findings.len();
    (findings, left_out)
}
