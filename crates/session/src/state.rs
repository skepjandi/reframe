//! The editor session, without Qt. `EditorState` owns the open project (a `ProjectStore` with its
//! lock and autosave journal, or an in-memory scratch project), the selection, the playhead and
//! the audio clock, the preview and background workers and the export job. The `Editor` QObject
//! forwards QML calls here and publishes the JSON snapshots; nothing in this crate's QML-facing
//! layer touches a project any other way.
//!
//! Every project change goes through [`EditorState::apply`], which runs the operation through
//! the history (so it is undoable and journaled), prunes the selection, refreshes the cached
//! facts and asks the preview for a new picture.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reframe_core::history::{GestureId, History, HistoryLimits, Step};
use reframe_core::import::Imported;
use reframe_core::origin::{Entered, Origin};
use reframe_core::store::{ProjectStore, RecoveryReport, StoreError};
use reframe_core::{
    Applied, Asset, AssetKind, ClipKind, ColorSettings, FrameRate, Id, Made, Operation, Project,
    ProjectKind, TICKS_PER_SECOND, Ticks, Timeline,
};
use reframe_media::{CancelToken, ImageSource, MediaError};
use reframe_render::{CutoutResolver, ExportRequest, RenderOptions, Renderer, SoundCache};

use crate::audio_engine::{AudioEngine, BackendFactory, default_factory};
use crate::batch::{Batch, Target};
use crate::begin::NewProject;
use crate::check::CheckJob;
use crate::dictation::Dictation;
use crate::downloads::Downloads;
use crate::drafts::Drafts;
use crate::drawing::{Drawing, Tried};
use crate::error::{AppError, Result};
use crate::events::{Event, Events};
use crate::export_job::{
    ExportJob, ExportSettings, ExportState, ExportStatus, requests, write_all,
};
use crate::footage::{Footage, FootageIndex, InstalledModels, Part, Source, SpeechEngine};
use crate::import_job::Imports;
use crate::kept_folders;
use crate::library;
use crate::measure::Measuring;
use crate::media::{AssetCache, AssetInfo, MediaWorker, probe_asset};
use crate::preview::{self, FrameProvider, MediaContext, PreviewLoad, ProviderHub};
use crate::proxy_job::{ProxyJob, ProxyState, ProxyStatus};
use crate::recent::{self, RecentProject};
use crate::selection::{SelectMode, Selection};
use crate::shortcuts::{self, Keymap};
use crate::smart::{SmartContext, SmartPlan, SmartRequest};
use crate::smart_job::{SmartJob, SmartState, SmartStatus, progress_events};
use crate::snapshots::TimelineBase;
use crate::stills::Written;
use crate::strain::Strain;
use crate::timeline_file::TimelineFile;
use crate::transcribe::{TranscribeJob, TranscribeState, TranscribeStatus};
use crate::turns::{ActiveTurn, ChangeLog};
use crate::versions::Versions;
use crate::voiceover::{InputFactory, default_input_factory};

/// Zoom limits in pixels per second.
pub const MIN_PPS: f64 = 1.0;
pub const MAX_PPS: f64 = 4000.0;
pub const DEFAULT_PPS: f64 = 80.0;
/// Heavy jobs at the same time. A phone has the memory and the cooling for one.
const JOB_LIMIT: usize = if cfg!(any(target_os = "ios", target_os = "android")) {
    1
} else {
    4
};
/// A drag snaps to an edge this many screen pixels away.
pub const SNAP_PIXELS: f64 = 8.0;
pub const DEFAULT_PREVIEW_SCALE: f64 = 0.5;

/// The project the session edits: a folder on disk, or scratch memory until the user picks one.
pub(crate) struct Scratch {
    project: Project,
    history: History,
    dirty: bool,
}

pub(crate) enum Doc {
    Memory(Box<Scratch>),
    Stored(Box<ProjectStore>),
}

impl Doc {
    pub(crate) fn scratch(project: Project) -> Doc {
        Doc::Memory(Box::new(Scratch {
            project,
            history: History::new(HistoryLimits::default()),
            dirty: false,
        }))
    }

    pub(crate) fn project(&self) -> &Project {
        match self {
            Doc::Memory(s) => &s.project,
            Doc::Stored(store) => store.project(),
        }
    }

    fn history(&self) -> &History {
        match self {
            Doc::Memory(s) => &s.history,
            Doc::Stored(store) => store.history(),
        }
    }

    pub(crate) fn folder(&self) -> Option<&Path> {
        match self {
            Doc::Memory(_) => None,
            Doc::Stored(store) => Some(store.folder()),
        }
    }

    fn is_dirty(&self) -> bool {
        match self {
            Doc::Memory(s) => s.dirty,
            Doc::Stored(store) => store.is_dirty(),
        }
    }

    fn apply(&mut self, op: Operation, entered: Entered) -> Result<Applied> {
        match self {
            Doc::Memory(s) => {
                let applied = s.history.apply(&mut s.project, op, entered)?;
                if !applied.changes.is_empty() {
                    s.dirty = true;
                }
                Ok(applied)
            }
            Doc::Stored(store) => Ok(store.apply(op, entered)?),
        }
    }

    fn discard_changes(&mut self) -> Result<()> {
        match self {
            Doc::Memory(s) => {
                s.dirty = false;
                Ok(())
            }
            Doc::Stored(store) if store.is_dirty() => Ok(store.discard_recovery()?),
            Doc::Stored(_) => Ok(()),
        }
    }

    fn undo(&mut self) -> Result<Option<Step>> {
        match self {
            Doc::Memory(s) => {
                let step = s.history.undo(&mut s.project)?;
                s.dirty |= step.is_some();
                Ok(step)
            }
            Doc::Stored(store) => Ok(store.undo()?),
        }
    }

    fn redo(&mut self) -> Result<Option<Step>> {
        match self {
            Doc::Memory(s) => {
                let step = s.history.redo(&mut s.project)?;
                s.dirty |= step.is_some();
                Ok(step)
            }
            Doc::Stored(store) => Ok(store.redo()?),
        }
    }
}

/// Which published snapshots changed since the last [`EditorState::take_changed`]; the QObject
/// republishes exactly those.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    pub project: bool,
    pub timeline: bool,
    pub inspector: bool,
    pub assets: bool,
    pub history: bool,
    pub preview: bool,
    pub export: bool,
    /// Only the playhead moved (playback); the timeline structure is unchanged.
    pub playhead: bool,
    /// The selection changed (which clips and track are selected).
    pub selection: bool,
    /// The zoom changed.
    pub zoom: bool,
    /// The keyboard-shortcut keymap changed (a rebind or a reset).
    pub shortcuts: bool,
    /// Proxy-generation status changed.
    pub proxy: bool,
    /// What is being imported changed.
    pub import: bool,
    /// Transcription status changed.
    pub transcribe: bool,
    /// Models were installed or deleted, or are on their way.
    pub models: bool,
    /// The check of the edit began or ended.
    pub check: bool,
    /// Dictating began, ended or was written down.
    pub dictation: bool,
    /// The running smart tool's status changed.
    pub smart: bool,
    /// A voice-over take started or stopped.
    pub recording: bool,
    /// The teleprompter moved, started or stopped.
    pub teleprompter: bool,
}

/// The teleprompter's own clock. A script is read before there is footage and may be longer than
/// the timeline, so it does not follow the playhead. `lines` is how many lines the script takes on
/// the screen it is shown on.
#[derive(Debug, Default)]
pub(crate) struct PrompterClock {
    base: Ticks,
    since: Option<Instant>,
    lines: Option<u32>,
}

impl Changed {
    pub fn any(self) -> bool {
        self != Changed::default()
    }

    fn all() -> Changed {
        Changed {
            project: true,
            timeline: true,
            inspector: true,
            assets: true,
            history: true,
            preview: true,
            export: true,
            playhead: true,
            selection: true,
            zoom: true,
            shortcuts: true,
            proxy: true,
            import: true,
            transcribe: true,
            models: true,
            check: true,
            dictation: true,
            smart: true,
            recording: true,
            teleprompter: true,
        }
    }
}

/// What `open_project` found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenSummary {
    /// Assets whose file is not in `media/`.
    pub missing_media: Vec<(Id, String)>,
    /// The format version the file had, if it was older and was upgraded in memory.
    pub migrated_from: Option<u32>,
    /// Effects, transitions and the like that this build does not have; rendering skips them.
    pub unavailable: Vec<reframe_render::Unavailable>,
    /// Journal operations from a crashed session waiting for `recover_project`.
    pub recoverable_ops: usize,
    pub journal_damaged: bool,
}

/// What a rebind did besides moving the keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RebindReport {
    /// The actions that lost their sequence to the new binding, as `(id, label)` pairs for the
    /// sheet's conflict warning.
    pub cleared: Vec<(String, String)>,
}

/// The same slider moved again after this long is a new undo step.
const KEYED_PAUSE: Duration = Duration::from_secs(1);

/// Whether a keyed edit joins the one before it with the same key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Joins {
    WithoutPause,
    Always,
}

struct Keyed {
    key: String,
    gesture: u64,
    at: Instant,
}

/// How a run of keyed edits coalesces into one undo step.
#[derive(Default)]
struct Gestures {
    next: u64,
    /// Explicitly begun gesture (a slider being dragged).
    active: Option<u64>,
    /// The last keyed edit.
    keyed: Option<Keyed>,
}

impl Gestures {
    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

/// What the player adds for an HDR project.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HdrView {
    /// The picture's light is kept, for a window on a screen that shows HDR.
    pub window: bool,
    /// Stripes over everything brighter than a normal screen shows.
    pub marks: bool,
}

pub struct EditorState {
    pub(crate) doc: Doc,
    /// The folder of the project that this is a draft of.
    pub(crate) media_root: Option<PathBuf>,
    pub(crate) drafts: Drafts,
    pub(crate) config_dir: Option<PathBuf>,
    pub(crate) models_dir: Option<PathBuf>,
    /// The folder that holds every project (phones), with what was found in it.
    library: Option<(PathBuf, Vec<RecentProject>)>,
    shortcuts: Keymap,
    pub(crate) selection: Selection,
    pub(crate) pps: f64,
    pub(crate) snapping: bool,
    pub(crate) playhead: Ticks,
    pub(crate) playing: bool,
    pub(crate) loop_enabled: bool,
    pub(crate) loop_range: Option<(Ticks, Ticks)>,
    preview_scale: f64,
    /// Render through `cache/proxies/<id>.mp4` when a proxy exists.
    use_proxies: bool,
    /// The U²-Net-P cutout resolver, loaded once the model is installed.
    pub(crate) cutout: Option<Arc<dyn CutoutResolver>>,
    /// What finds the thing at a place in a picture, opened when it is first needed.
    pub(crate) finder: Option<Arc<dyn crate::pick::Finder>>,
    /// What reads the text in a picture, opened when it is first needed.
    pub(crate) reader: Option<Arc<dyn crate::pick::Reader>>,
    pub(crate) revision: u64,
    opened: u64,
    pub(crate) log: ChangeLog,
    pub(crate) turns: Vec<ActiveTurn>,
    pub(crate) turns_begun: u64,
    /// The open document, while `doc` is a copy of it for the moment: nothing is shown or recorded.
    pub(crate) original: Option<Doc>,
    /// Files the copy brought into the project folder.
    pub(crate) brought_in: Vec<Imported>,
    /// The turn, and its label, that asked for the running tool.
    pub(crate) job_turn: Option<(String, String)>,
    gestures: Gestures,
    pub(crate) assets: AssetCache,
    pub(crate) worker: MediaWorker,
    pub(crate) events: Events,
    preview: FrameProvider,
    pub(crate) audio: AudioEngine,
    export: Option<ExportJob>,
    /// Waits for the clips that `export` draws.
    timeline_file: Option<TimelineFile>,
    /// Written beside the video when the export is done.
    pub(crate) credits_beside: Option<String>,
    pub(crate) export_status: ExportStatus,
    proxy: Option<ProxyJob>,
    pub(crate) proxy_status: ProxyStatus,
    smart: Option<SmartJob>,
    pub(crate) measuring: Measuring,
    /// The sound of the clips that play, made ahead on its threads.
    sound: Option<SoundCache>,
    pub(crate) sound_pending: bool,
    pub(crate) imports: Imports,
    job_limit: usize,
    pub(crate) smart_status: SmartStatus,
    /// The last worker job number given out; a late event of an older job is ignored.
    pub(crate) jobs: u64,
    transcribe: Option<TranscribeJob>,
    pub(crate) transcribe_status: TranscribeStatus,
    pub(crate) footage: Footage,
    pub(crate) downloads: Downloads,
    pub(crate) check_job: CheckJob,
    pub(crate) stills: crate::stills::Shown,
    pub(crate) dictation: Dictation,
    /// Speech is written down by this instead of the installed models.
    speech_engine: Option<Arc<dyn SpeechEngine>>,
    /// Media files are looked through ahead of time.
    index_ahead: bool,
    strain: Strain,
    /// See [`EditorState::alone`].
    pub(crate) alone: bool,
    pub(crate) input_factory: InputFactory,
    pub(crate) recorder: Option<reframe_audio::playback::Recorder>,
    /// Where the take being recorded goes on the timeline.
    pub(crate) recording_from: Ticks,
    prompter: PrompterClock,
    /// The clip the player shows in its own colours while the one to key out is being picked.
    unkeyed: Option<Id>,
    /// Colours that the player shows instead of the project's, to see what would change.
    tried_color: Option<ColorSettings>,
    /// An animation that the player shows without it being in the project.
    pub(crate) tried_motion: Option<Tried>,
    /// The graphic that is being worked in.
    pub(crate) drawing: Drawing,
    /// The preview is measured.
    scopes: bool,
    /// What an HDR picture gets besides: its light for a window that shows HDR, and marks.
    hdr_view: HdrView,
    /// An earlier version that the player shows in place of the project.
    shown_instead: Option<Arc<Project>>,
    context: Arc<Mutex<MediaContext>>,
    pub(crate) versions: Versions,
    snapshot: Option<(u64, Arc<Project>)>,
    recovery_pending: usize,
    missing_media: Vec<(Id, String)>,
    pub(crate) changed: Changed,
    /// What the last timeline publish sent, so the next one sends only what changed.
    pub(crate) timeline_base: Option<TimelineBase>,
    last_preview_frame: Option<(i64, u64)>,
    pub(crate) load: PreviewLoad,
    last_error: Option<String>,
    error_count: u64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState::new()
    }
}

/// Leaves only `clip` in the picture, without the key and everything the renderer does after it.
fn show_as_the_key_sees_it(project: &mut Project, clip: Id) {
    use reframe_core::property::PropertyPath as P;
    let timeline = &mut project.timeline;
    for track in timeline.overlay.iter_mut().chain([&mut timeline.main]) {
        track.clips.retain(|c| c.id == clip);
        for clip in &mut track.clips {
            clip.chroma_key = None;
            clip.filter = None;
            clip.adjustments = Default::default();
            clip.lut = None;
            clip.effects.clear();
            clip.mask = None;
            clip.opacity = 1.0;
            clip.blend = Default::default();
            clip.animations.clear();
            (clip.transition_in, clip.transition_out) = (None, None);
            clip.keyframes.retain(|path, _| {
                !matches!(
                    path,
                    P::Opacity | P::Adjustment(_) | P::Effect { .. } | P::Mask(_)
                )
            });
        }
    }
    project.captions = Default::default();
}

impl EditorState {
    /// A scratch 1080x1920 (vertical) 30 fps project in memory. Playback uses the real audio
    /// device when one opens.
    pub fn new() -> EditorState {
        EditorState::with_audio(default_factory())
    }

    /// Like [`EditorState::new`] with a chosen audio output (tests pass a `NullBackend`).
    pub fn with_audio(factory: BackendFactory) -> EditorState {
        let events = Events::new();
        let worker = MediaWorker::start(events.sink());
        let preview = FrameProvider::start(events.sink());
        let context = Arc::new(Mutex::new(MediaContext::default()));
        let mut state = EditorState {
            doc: Doc::scratch(Project::untitled()),
            media_root: None,
            drafts: Drafts::default(),
            config_dir: None,
            models_dir: None,
            library: None,
            shortcuts: Keymap::defaults(),
            selection: Selection::default(),
            pps: DEFAULT_PPS,
            snapping: true,
            playhead: Ticks::ZERO,
            playing: false,
            loop_enabled: false,
            loop_range: None,
            preview_scale: DEFAULT_PREVIEW_SCALE,
            use_proxies: false,
            cutout: None,
            finder: None,
            reader: None,
            revision: 0,
            opened: 0,
            log: ChangeLog::default(),
            turns: Vec::new(),
            turns_begun: 0,
            original: None,
            brought_in: Vec::new(),
            job_turn: None,
            gestures: Gestures::default(),
            assets: AssetCache::default(),
            worker,
            events,
            preview,
            audio: AudioEngine::new(factory),
            export: None,
            timeline_file: None,
            credits_beside: None,
            export_status: ExportStatus::idle(),
            proxy: None,
            proxy_status: ProxyStatus::idle(),
            smart: None,
            measuring: Measuring::default(),
            sound: None,
            sound_pending: false,
            imports: Imports::default(),
            job_limit: JOB_LIMIT,
            smart_status: SmartStatus::default(),
            jobs: 0,
            transcribe: None,
            transcribe_status: TranscribeStatus::idle(),
            footage: Footage::new(),
            downloads: Downloads::default(),
            check_job: CheckJob::default(),
            stills: Default::default(),
            dictation: Dictation::default(),
            speech_engine: None,
            index_ahead: false,
            strain: Strain::Calm,
            alone: false,
            input_factory: default_input_factory(),
            recorder: None,
            recording_from: Ticks::ZERO,
            prompter: PrompterClock::default(),
            unkeyed: None,
            tried_color: None,
            tried_motion: None,
            drawing: Drawing::default(),
            scopes: false,
            hdr_view: HdrView::default(),
            shown_instead: None,
            context,
            versions: Versions::default(),
            snapshot: None,
            recovery_pending: 0,
            missing_media: Vec::new(),
            timeline_base: None,
            changed: Changed::all(),
            last_preview_frame: None,
            load: PreviewLoad::default(),
            last_error: None,
            error_count: 0,
        };
        state.use_speech_engine();
        state.sync_context();
        state
    }

    pub fn set_audio_backend(&mut self, factory: BackendFactory) {
        self.audio.set_factory(factory);
        self.playing = false;
    }

    /// Where the per-user settings live (the app's config directory): the recent-projects list
    /// and the keyboard keymap. Without one both are defaults and nothing is written.
    pub fn set_config_dir(&mut self, dir: Option<PathBuf>) {
        self.config_dir = dir;
        self.shortcuts = self
            .config_dir
            .as_deref()
            .map(shortcuts::Keymap::load)
            .unwrap_or_default();
        self.use_speech_engine();
        self.open_library_folders();
        self.changed.shortcuts = true;
        self.changed.models = true;
        // the recent list is published with the project snapshot and now has a place to be read from
        self.changed.project = true;
    }

    // ------------------------------------------------------------ read access

    pub fn project(&self) -> &Project {
        self.doc.project()
    }

    pub fn history(&self) -> &History {
        self.doc.history()
    }

    pub fn folder(&self) -> Option<&Path> {
        self.store().map(ProjectStore::folder)
    }

    /// Where the project is kept, also while a copy of it is edited.
    pub(crate) fn store(&self) -> Option<&ProjectStore> {
        match self.original.as_ref().unwrap_or(&self.doc) {
            Doc::Memory(_) => None,
            Doc::Stored(store) => Some(store),
        }
    }

    /// The folder media is resolved against (`.` for a scratch project, which has no media).
    pub fn root(&self) -> PathBuf {
        let own = self.folder().or(self.media_root.as_deref());
        own.map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    }

    pub fn is_dirty(&self) -> bool {
        self.doc.is_dirty()
    }

    /// Counts the projects opened so far, so that others notice when it is another one.
    pub fn opened(&self) -> u64 {
        self.opened
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn recovery_pending(&self) -> usize {
        self.recovery_pending
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn playhead(&self) -> Ticks {
        self.playhead
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn pps(&self) -> f64 {
        self.pps
    }

    pub fn snapping(&self) -> bool {
        self.snapping
    }

    pub fn asset_info(&self, id: Id) -> Option<&AssetInfo> {
        self.assets.get(id)
    }

    pub fn missing_media(&self) -> &[(Id, String)] {
        &self.missing_media
    }

    pub fn duration(&self) -> Ticks {
        self.project().duration()
    }

    /// The message of the last failed action, cleared by the next successful one.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// How many failures have been recorded; the window uses it to announce a failure whose text
    /// equals the previous one.
    pub fn error_count(&self) -> u64 {
        self.error_count
    }

    pub fn set_error(&mut self, error: Option<String>) {
        if error.is_some() {
            self.error_count += 1;
        }
        self.last_error = error;
    }

    pub fn preview(&self) -> &FrameProvider {
        &self.preview
    }

    /// The image-provider hub QML's `image://` URLs resolve through.
    pub fn provider_hub(&self) -> ProviderHub {
        ProviderHub::new(self.preview.reader(), Arc::clone(&self.context))
    }

    /// Worker threads call this whenever an event is queued; the QObject uses it to schedule a
    /// `poll` on the GUI thread.
    pub fn set_notifier(&self, notifier: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.events.set_notifier(notifier);
    }

    /// An `Arc` of the current project, cached per revision (handed to workers).
    pub fn project_arc(&mut self) -> Arc<Project> {
        if let Some((revision, project)) = &self.snapshot
            && *revision == self.revision
        {
            return Arc::clone(project);
        }
        let project = Arc::new(self.project().clone());
        self.snapshot = Some((self.revision, Arc::clone(&project)));
        project
    }

    pub(crate) fn forget_snapshot(&mut self) {
        self.snapshot = None;
    }

    fn sync_context(&mut self) {
        let project = self.project_arc();
        let root = self.root();
        let mut ctx = lock(&self.context);
        ctx.root = root;
        ctx.project = Some(project);
        ctx.analyses = self.worker.results();
        ctx.versions = self.versions.loops.clone();
        drop(ctx);
        self.follow_footage();
        self.find_unmeasured();
    }

    pub fn take_changed(&mut self) -> Changed {
        std::mem::take(&mut self.changed)
    }

    // ------------------------------------------------------------ project lifecycle

    /// Installs `doc` as the open document. `discard` drops the journal of the one it replaces:
    /// the user gave those edits up, so reopening that project must not offer them again.
    fn replace_doc(&mut self, doc: Doc, discard: bool) {
        let mut old = std::mem::replace(&mut self.doc, doc);
        if discard && let Err(error) = old.discard_changes() {
            self.set_error(Some(error.to_string()));
        }
        drop(old);
        self.reset_session();
    }

    /// Abandons the unsaved edits for good; the window calls it right before it closes.
    pub fn discard_changes(&mut self) -> Result<()> {
        self.doc.discard_changes()
    }

    fn refuse_while_recording(&self) -> Result<()> {
        if self.is_recording() {
            return Err(AppError::state(
                "stop or cancel the voice-over before switching projects",
            ));
        }
        Ok(())
    }

    /// Ends the workers that read or edit the document that is going away. Their late events are
    /// dropped here; an export keeps running, it works on its own copy.
    fn stop_document_jobs(&mut self) {
        self.preview.cancel_pending();
        self.unkeyed = None;
        self.tried_color = None;
        self.tried_motion = None;
        self.close_graphic();
        self.shown_instead = None;
        self.versions = Versions::default();
        self.stills = Default::default();
        self.prompter = PrompterClock::default();
        self.changed.teleprompter = true;
        self.smart = None;
        self.stop_measuring();
        self.sound = None;
        self.stop_importing();
        self.smart_status = SmartStatus::default();
        self.close_check();
        self.transcribe = None;
        self.transcribe_status = TranscribeStatus::idle();
        self.proxy = None;
        self.proxy_status = ProxyStatus {
            use_proxies: self.use_proxies,
            ..ProxyStatus::idle()
        };
        for event in self.events.drain() {
            if matches!(
                event,
                Event::ExportProgress { .. } | Event::ExportFinished { .. }
            ) {
                self.handle(event);
            }
        }
    }

    fn reset_session(&mut self) {
        self.pause_playback();
        self.stop_document_jobs();
        self.audio.invalidate();
        self.selection.reset();
        self.forget_timeline_base();
        self.playhead = Ticks::ZERO;
        self.loop_enabled = false;
        self.loop_range = None;
        self.assets.clear();
        self.worker.clear();
        self.gestures = Gestures {
            next: self.gestures.next,
            ..Gestures::default()
        };
        self.recovery_pending = 0;
        self.missing_media.clear();
        self.last_preview_frame = None;
        self.revision += 1;
        self.opened += 1;
        self.log.restart(self.revision);
        self.turns.clear();
        self.drafts = Drafts::default();
        self.changed = Changed::all();
    }

    fn remember(&mut self) {
        if self.library.is_some() {
            self.refresh_library();
        } else if let (Some(dir), Some(folder)) = (&self.config_dir, self.doc.folder()) {
            let name = self.doc.project().name.clone();
            kept_folders::keep(dir, folder);
            if let Err(error) = recent::touch(dir, folder, &name, self.doc.project().kind) {
                self.set_error(Some(error.to_string()));
            }
        }
    }

    /// Starts a new empty project. With a `folder` it is created there (a `project.json`, a
    /// `media/` folder, the lock); without one it is a scratch project in memory. On failure the
    /// current project stays open.
    pub fn new_project(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        fps: FrameRate,
        folder: Option<&Path>,
        discard: bool,
    ) -> Result<()> {
        let wanted = NewProject {
            name: Some(name.to_owned()),
            size: Some((width, height)),
            fps,
            ..NewProject::default()
        };
        self.start_project(wanted, folder, discard)
    }

    /// [`EditorState::new_project`] for a video, a photo or a design. The first picture of the other two is
    /// open afterwards.
    pub fn start_project(
        &mut self,
        mut wanted: NewProject,
        folder: Option<&Path>,
        discard: bool,
    ) -> Result<()> {
        self.refuse_while_recording()?;
        let name = wanted.name();
        let own = self.library.as_ref();
        let own = own.map(|(library, _)| library::free_folder(library, &name));
        // Named as its folder, "Untitled 2" is not one more "Untitled" in the list.
        let own_name = own.as_ref().and_then(|f| f.file_name()?.to_str());
        let own_name = own_name.filter(|_| folder.is_none());
        wanted.name = Some(own_name.map_or(name, str::to_owned));
        let brand = self.first_brand();
        let doc = match folder.or(own.as_deref()) {
            Some(folder) => Doc::Stored(Box::new(wanted.in_folder(folder, brand)?)),
            None => Doc::scratch(wanted.in_memory(brand)?),
        };
        self.replace_doc(doc, discard);
        self.refresh_assets();
        self.sync_context();
        self.show_first_picture();
        self.save_poster();
        self.remember();
        self.request_preview();
        Ok(())
    }

    /// Opens the first picture of a project that is no video, unless it became one.
    pub(crate) fn show_first_picture(&mut self) {
        let project = self.project();
        let first = project.stills.first().map(|still| still.id);
        if project.kind != ProjectKind::Video && project.clip_count() == 0 {
            let opened = first.map_or(Ok(()), |still| self.open_still(Some(still), None));
            if let Err(error) = opened {
                self.set_error(Some(error.to_string()));
            }
        }
    }

    /// Opens the project in `folder`. Missing media is reported, never dropped; edits from a
    /// crashed session are reported and wait for [`EditorState::recover_project`].
    pub fn open_project(&mut self, folder: &Path, discard: bool) -> Result<OpenSummary> {
        self.refuse_while_recording()?;
        if let Some(current) = self.doc.folder()
            && same_folder(current, folder)
        {
            return Err(AppError::state("that project is already open"));
        }
        if let Some(settings) = &self.config_dir {
            kept_folders::open(settings, folder);
        }
        let (store, report) = ProjectStore::open(folder)?;
        self.replace_doc(Doc::Stored(Box::new(store)), discard);
        self.load_drafts();
        self.recovery_pending = report.recoverable_ops;
        self.missing_media = report
            .missing_media
            .iter()
            .map(|m| (m.asset, m.path.clone()))
            .collect();
        self.refresh_assets();
        self.sync_context();
        self.show_first_picture();
        self.remember();
        self.request_preview();
        self.load_fonts();
        Ok(OpenSummary {
            missing_media: self.missing_media.clone(),
            migrated_from: report.migrated_from,
            unavailable: reframe_render::unavailable(self.project()),
            recoverable_ops: report.recoverable_ops,
            journal_damaged: report.journal_damaged,
        })
    }

    /// Makes the fonts in the project folder known, so that they can be listed and measured.
    pub(crate) fn load_fonts(&self) {
        if let Some(folder) = self.folder() {
            reframe_render::text::load_fonts(folder, self.project());
        }
    }

    /// Writes `project.json` atomically and starts a fresh autosave journal.
    pub fn save_project(&mut self) -> Result<()> {
        match &mut self.doc {
            Doc::Stored(store) => {
                store.save()?;
                self.save_poster();
                self.changed.project = true;
                self.remember();
                Ok(())
            }
            Doc::Memory(_) => Err(AppError::state(
                "this project has no folder yet; use save_project_as",
            )),
        }
    }

    /// Gives a scratch project a folder and saves it there. A project that has one is copied with
    /// its media, and editing goes on in the copy; the original keeps what was last saved in it.
    /// Without a `folder` it goes to a free one in the project library.
    pub fn save_project_as(&mut self, folder: Option<&Path>) -> Result<()> {
        self.refuse_while_recording()?;
        self.refuse_in_draft()?;
        self.drafts.save_again();
        let own = self.library.as_ref();
        let own = own.map(|(library, _)| library::free_folder(library, &self.doc.project().name));
        let folder = folder
            .or(own.as_deref())
            .ok_or_else(|| AppError::invalid("choose a folder to save the project in"))?;
        let scratch = match &mut self.doc {
            Doc::Memory(scratch) => scratch,
            Doc::Stored(store) => {
                let copy = store.copy_to(folder)?;
                self.stop_document_jobs();
                let mut old = std::mem::replace(&mut self.doc, Doc::Stored(Box::new(copy)));
                if let Err(error) = old.discard_changes() {
                    self.set_error(Some(error.to_string()));
                }
                self.after_project_replaced();
                self.save_poster();
                self.remember();
                return Ok(());
            }
        };
        let project = scratch.project.clone();
        // The document continues under a folder; what the user can still undo stays undoable.
        let history = std::mem::take(&mut scratch.history);
        let mut store = ProjectStore::create(folder, project)?;
        store.adopt_history(history);
        self.doc = Doc::Stored(Box::new(store));
        self.sync_context();
        self.save_poster();
        self.remember();
        self.changed.project = true;
        Ok(())
    }
    /// Puts the first picture of the media beside the saved project, for the start page. A project
    /// without one keeps its icon, so a failure is not worth an error.
    fn save_poster(&self) {
        let Some(folder) = self.folder() else { return };
        let file = folder.join(reframe_core::store::PROJECT_POSTER);
        let project = self.project();
        let mut visual = project.assets.iter();
        let visual = visual.find(|a| matches!(a.kind, AssetKind::Video | AssetKind::Image));
        let first = project.stills.first().filter(|_| project.clip_count() == 0);
        let poster = match (first, visual) {
            (Some(still), _) => {
                let id = format!("thumbs/still/{}/{}", still.id, crate::media::POSTER_HEIGHT);
                self.provider_hub().image(&id).ok()
            }
            (None, Some(asset)) => self.worker.analysis(asset.id).and_then(|a| a.poster),
            (None, None) => {
                let _ = std::fs::remove_file(file);
                return;
            }
        };
        if let Some(bytes) = poster.and_then(|p| reframe_media::encode_jpeg(&p, 80).ok())
            && let Some(cache) = file.parent()
            && std::fs::create_dir_all(cache).is_ok()
            // nothing is written through a link out of the project
            && std::fs::symlink_metadata(cache).is_ok_and(|m| m.is_dir())
        {
            let _ = std::fs::remove_file(&file);
            let _ = std::fs::write(file, bytes);
        }
    }

    /// Replays the journal of a crashed session.
    pub fn recover_project(&mut self) -> Result<RecoveryReport> {
        let Doc::Stored(store) = &mut self.doc else {
            return Err(AppError::state("there is nothing to recover"));
        };
        let report = store.recover()?;
        self.recovery_pending = 0;
        self.after_project_replaced();
        self.log.restart(self.revision);
        Ok(report)
    }

    /// Throws the journal of a crashed session away.
    pub fn discard_recovery(&mut self) -> Result<()> {
        let Doc::Stored(store) = &mut self.doc else {
            return Err(AppError::state("there is nothing to discard"));
        };
        store.discard_recovery()?;
        self.recovery_pending = 0;
        self.changed.project = true;
        Ok(())
    }

    /// Keeps every project in `folder` from now on: new projects get a folder in it by themselves,
    /// and the recent projects are the ones found there. For devices where the user cannot point
    /// at folders.
    pub fn set_project_library(&mut self, folder: &Path) -> Result<()> {
        std::fs::create_dir_all(folder)
            .map_err(|e| AppError::io(folder.display().to_string(), e))?;
        self.library = Some((folder.to_path_buf(), library::list(folder)?));
        self.changed.project = true;
        Ok(())
    }

    fn refresh_library(&mut self) {
        let Some((folder, projects)) = &mut self.library else {
            return;
        };
        match library::list(folder) {
            Ok(found) => *projects = found,
            Err(error) => self.set_error(Some(error.to_string())),
        }
        self.changed.project = true;
    }

    /// Deletes a project of the library with its media. The open project cannot be deleted.
    pub fn delete_project(&mut self, folder: &Path) -> Result<()> {
        let listed = self
            .library
            .as_ref()
            .is_some_and(|(_, projects)| projects.iter().any(|p| p.path == folder));
        if !listed {
            return Err(AppError::invalid(
                "only a project kept in the app's own storage can be deleted here",
            ));
        }
        if self
            .doc
            .folder()
            .is_some_and(|open| same_folder(open, folder))
        {
            return Err(AppError::state(
                "this project is open; start or open another one before deleting it",
            ));
        }
        ProjectStore::delete_project(folder)?;
        self.refresh_library();
        Ok(())
    }

    /// The recent projects, most recent first (empty without a config directory).
    pub fn recent_projects(&self) -> Vec<RecentProject> {
        if let Some((_, projects)) = &self.library {
            return projects.clone();
        }
        self.config_dir
            .as_deref()
            .map(recent::load)
            .unwrap_or_default()
    }

    pub fn forget_recent(&mut self, folder: &Path) -> Result<Vec<RecentProject>> {
        match &self.config_dir {
            Some(dir) => {
                let left = recent::forget(dir, folder)?;
                // the list is published with the project
                self.changed.project = true;
                Ok(left)
            }
            None => Ok(Vec::new()),
        }
    }

    /// The merged keymap (defaults without a config directory).
    pub fn shortcuts(&self) -> &Keymap {
        &self.shortcuts
    }

    /// Rebinds `action` to `keys` and persists the customization. Conflicts are stolen from the
    /// action that holds the sequence; the report names the losers. Nothing changes when the
    /// binding is refused or the file cannot be written.
    pub fn rebind_shortcut(&mut self, action: &str, keys: &[String]) -> Result<RebindReport> {
        let mut keymap = self.shortcuts.clone();
        let cleared = keymap.rebind(action, keys)?;
        if let Some(dir) = &self.config_dir {
            keymap.store(dir)?;
        }
        self.shortcuts = keymap;
        self.changed.shortcuts = true;
        Ok(RebindReport {
            cleared: cleared
                .iter()
                .filter_map(|id| {
                    shortcuts::shortcut(id).map(|s| (s.id.to_owned(), s.label.to_owned()))
                })
                .collect(),
        })
    }

    /// Restores the default sequences and clears the stored customization.
    pub fn reset_shortcuts(&mut self) -> Result<()> {
        let mut keymap = self.shortcuts.clone();
        keymap.reset();
        if let Some(dir) = &self.config_dir {
            keymap.store(dir)?;
        }
        self.shortcuts = keymap;
        self.changed.shortcuts = true;
        Ok(())
    }

    // ------------------------------------------------------------ editing

    /// Starts a gesture: every edit until [`EditorState::end_gesture`] merges into one undo step.
    pub fn begin_gesture(&mut self) -> u64 {
        let id = self.gestures.fresh();
        self.gestures.active = Some(id);
        self.gestures.keyed = None;
        id
    }

    pub(crate) fn gesture_active(&self) -> bool {
        self.gestures.active.is_some()
    }

    pub fn end_gesture(&mut self) {
        self.gestures.active = None;
        self.gestures.keyed = None;
    }

    fn gesture_for(&mut self, key: Option<(&str, Joins)>) -> Option<GestureId> {
        if let Some(id) = self.gestures.active {
            return Some(id);
        }
        let Some((key, joins)) = key else {
            self.gestures.keyed = None;
            return None;
        };
        let now = Instant::now();
        if let Some(last) = &mut self.gestures.keyed
            && last.key == key
            && (joins == Joins::Always || now.duration_since(last.at) < KEYED_PAUSE)
        {
            last.at = now;
            return Some(last.gesture);
        }
        let gesture = self.gestures.fresh();
        self.gestures.keyed = Some(Keyed {
            key: key.to_owned(),
            gesture,
            at: now,
        });
        Some(gesture)
    }

    /// Applies one operation as its own undo step.
    pub fn apply(&mut self, op: Operation) -> Result<Applied> {
        self.apply_with(op, None)
    }

    /// Applies an operation that merges with the previous edit when both carry the same `key`
    /// (e.g. `"text:12"` while typing) and follow each other without a pause: a slider dragged
    /// twice is two undo steps. Inside an explicit gesture the gesture wins.
    pub fn apply_keyed(&mut self, op: Operation, key: &str) -> Result<Applied> {
        self.apply_with(op, Some((key, Joins::WithoutPause)))
    }

    /// Like [`EditorState::apply_keyed`], however long the pause: for a `key` that ends by itself,
    /// such as one stroke of a brush or one opened crop.
    pub(crate) fn apply_joined(&mut self, op: Operation, key: &str) -> Result<Applied> {
        self.apply_with(op, Some((key, Joins::Always)))
    }

    fn apply_with(&mut self, op: Operation, key: Option<(&str, Joins)>) -> Result<Applied> {
        let gesture = self.gesture_for(key);
        self.record(op, gesture.into())
    }

    /// Applies an operation as an edit of its own that says who made it.
    pub(crate) fn apply_from(&mut self, op: Operation, origin: Origin) -> Result<Applied> {
        self.record(op, origin.into())
    }

    fn record(&mut self, op: Operation, entered: Entered) -> Result<Applied> {
        let (name, origin) = (op.name(), entered.origin.clone());
        let applied = self.doc.apply(op, entered)?;
        if self.original.is_some() {
            self.revision += 1;
        } else if !applied.changes.is_empty() {
            self.after_project_replaced();
            self.log.add(self.revision, &origin, name, &applied.changes);
        }
        Ok(applied)
    }

    pub fn undo(&mut self) -> Result<bool> {
        self.stop_turns();
        self.step_back()
    }

    pub(crate) fn step_back(&mut self) -> Result<bool> {
        self.end_gesture();
        self.forget_crop();
        let step = self.doc.undo()?;
        self.after_step(step.as_ref(), "undo");
        Ok(step.is_some())
    }

    pub fn redo(&mut self) -> Result<bool> {
        self.stop_turns();
        self.step_forward()
    }

    pub(crate) fn step_forward(&mut self) -> Result<bool> {
        self.end_gesture();
        self.forget_crop();
        let step = self.doc.redo()?;
        self.after_step(step.as_ref(), "redo");
        Ok(step.is_some())
    }

    fn after_step(&mut self, step: Option<&Step>, name: &str) {
        if let Some(step) = step {
            self.after_project_replaced();
            let changes = &step.applied.changes;
            self.log
                .add(self.revision, &Origin::default(), name.to_owned(), changes);
        }
    }

    /// Imports files through the project store (copy into `media/`, register the asset), probes
    /// them and queues posters and waveforms. Returns what was created and what failed; one bad
    /// file never stops the others.
    pub fn import_media(&mut self, paths: &[PathBuf]) -> Result<ImportReport> {
        self.refuse_in_draft()?;
        if self.store().is_none() {
            return Err(AppError::state(
                "save the project to a folder before importing media",
            ));
        }
        let mut report = ImportReport::default();
        for path in paths {
            let imported = inspect_media(path)
                .and_then(|kind| self.import_file(path, kind).map_err(|e| e.to_string()));
            match imported {
                Ok(id) => report.imported.push(id),
                Err(error) => report.failed.push((path.clone(), error)),
            }
        }
        if !report.imported.is_empty() && self.original.is_none() {
            self.after_project_replaced();
        }
        Ok(report)
    }

    fn import_file(&mut self, path: &Path, kind: AssetKind) -> Result<Id> {
        if let Doc::Stored(store) = &mut self.doc {
            return Ok(store.import_media_as(path, Some(kind))?);
        }
        let imported = self.bring_file(self.project(), path, kind)?;
        let op = match &imported {
            Imported::Existing(id) => return Ok(*id),
            new => ProjectStore::registration(new),
        };
        self.brought_in.push(imported);
        let made = op.map(|op| self.apply(op)).transpose()?;
        let made = made.and_then(|made| made.created.first().copied());
        made.ok_or_else(|| AppError::state("the import created no asset"))
    }

    /// Copies a file into the folder of the project for `project`, a changed copy of it.
    pub(crate) fn bring_file(
        &self,
        project: &Project,
        path: &Path,
        kind: AssetKind,
    ) -> Result<Imported> {
        let store = self.store().ok_or_else(|| {
            AppError::state("save the project to a folder before importing media")
        })?;
        let plan = store.plan_import_for(project, path, Some(kind))?;
        let imported = plan.run(&mut |_, _| reframe_core::import::Step::Continue);
        Ok(imported.map_err(StoreError::from)?)
    }

    /// Deletes what a copy brought in when the project does not have it after all.
    pub(crate) fn forget_unused_files(&mut self) {
        let brought_in = std::mem::take(&mut self.brought_in);
        if let Some(store) = self.store() {
            brought_in.iter().for_each(|file| store.forget_import(file));
        }
    }

    /// Imports a file that a service generated, marked as such. One undoable step.
    ///
    /// # Errors
    /// When it is no media file, or the project was never saved.
    pub fn import_made(&mut self, path: &Path, made: Made) -> Result<Id> {
        let kind = inspect_media(path).map_err(AppError::invalid)?;
        let Doc::Stored(store) = &mut self.doc else {
            return Err(AppError::state(
                "save the project to a folder before importing media",
            ));
        };
        let id = store.import_made(path, kind, made)?;
        self.after_project_replaced();
        Ok(id)
    }

    /// Runs after anything replaced or edited the project: new revision, pruned selection,
    /// probed assets, published snapshots, a new preview picture and fresh audio if playing.
    pub(crate) fn after_project_replaced(&mut self) {
        self.revision += 1;
        self.selection.prune(self.doc.project());
        self.prune_still();
        self.tidy_drawing();
        let duration = self.doc.project().duration();
        if self.playhead > duration {
            self.playhead = duration;
        }
        if let Some((start, end)) = self.loop_range
            && (start >= duration || end > duration)
        {
            self.loop_range = None;
            self.loop_enabled = false;
        }
        self.refresh_assets();
        self.sync_context();
        self.changed.project = true;
        self.changed.timeline = true;
        self.changed.inspector = true;
        self.changed.playhead = true;
        self.changed.selection = true;
        self.changed.assets = true;
        self.changed.history = true;
        self.last_preview_frame = None;
        self.request_preview();
        if self.playing {
            self.resume_audio();
        }
    }

    /// After an asset joined the project. Nothing on the timeline changed, so playback goes on.
    pub(crate) fn after_asset_added(&mut self) {
        self.revision += 1;
        self.refresh_assets();
        self.sync_context();
        self.changed.project = true;
        self.changed.assets = true;
        self.changed.history = true;
    }

    fn refresh_assets(&mut self) {
        if self.is_draft() {
            return;
        }
        let root = self.root();
        let assets: Vec<Asset> = self.doc.project().assets.clone();
        // Undo gives ids back: the next file with this one must not show the picture of the last.
        for gone in self.assets.gone(&assets) {
            self.worker.forget(gone);
        }
        for unread in self.assets.sync(&root, &assets) {
            self.worker.read(&root, unread);
        }
        // A file that appeared since (relinked media) clears its missing flag on re-probe.
        let stale: Vec<Id> = assets
            .iter()
            .filter(|a| {
                self.assets.get(a.id).is_some_and(|i| i.missing) && root.join(&a.path).is_file()
            })
            .map(|a| a.id)
            .collect();
        for id in stale {
            if let Some(asset) = assets.iter().find(|a| a.id == id) {
                self.assets.insert(probe_asset(&root, asset));
            }
        }
        if let Doc::Stored(store) = &mut self.doc {
            for asset in &assets {
                let read = self
                    .assets
                    .get(asset.id)
                    .and_then(|info| info.facts.clone());
                if let Some(facts) = read.filter(|facts| asset.facts.as_ref() != Some(facts)) {
                    store.record_facts(asset.id, facts);
                }
            }
        }
        self.missing_media = assets
            .iter()
            .filter(|a| self.assets.get(a.id).is_some_and(|i| i.missing))
            .map(|a| (a.id, a.path.clone()))
            .collect();
        for asset in &assets {
            let readable = self
                .assets
                .get(asset.id)
                .is_some_and(|i| !i.missing && i.error.is_none());
            if readable {
                self.worker
                    .queue(asset.id, asset.kind, root.join(&asset.path));
            }
        }
    }

    // ------------------------------------------------------------ selection

    pub fn select(&mut self, ids: &[Id], mode: SelectMode) {
        let project = self.doc.project();
        // A group is selected as one.
        let mut all: Vec<Id> = Vec::with_capacity(ids.len());
        for id in ids {
            let mut group = if self.alone {
                Vec::new()
            } else {
                project.grouped_with(*id)
            };
            // The clip that was named stays the one the inspector shows.
            group.retain(|other| other != id);
            group.push(*id);
            all.retain(|known| !group.contains(known));
            all.extend(group);
        }
        self.selection.select(project, &all, mode);
        self.close_if_elsewhere();
        self.changed.selection = true;
        self.changed.inspector = true;
    }

    fn close_if_elsewhere(&mut self) {
        let open = self.drawing.clip;
        if open.is_some() && self.selection.primary() != open {
            self.close_graphic();
        }
    }

    pub fn select_track(&mut self, track: Option<Id>) -> Result<()> {
        if !self.selection.select_track(self.doc.project(), track) {
            return Err(AppError::missing("that track does not exist"));
        }
        self.changed.selection = true;
        Ok(())
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.close_if_elsewhere();
        self.changed.selection = true;
        self.changed.inspector = true;
    }

    pub fn select_all(&mut self) {
        let ids: Vec<Id> = self
            .doc
            .project()
            .timeline
            .tracks()
            .flat_map(|(t, _)| t.clips.iter().map(|c| c.id))
            .collect();
        self.select(&ids, SelectMode::Replace);
    }

    // ------------------------------------------------------------ playhead and transport

    fn clamp_time(&self, t: Ticks) -> Ticks {
        Ticks(t.0.clamp(0, self.duration().0))
    }

    /// Moves the playhead (clamped to the timeline) and, while playing, the audio clock.
    pub fn seek(&mut self, t: Ticks) -> Result<()> {
        let t = self.clamp_time(t);
        let rate = self.project().canvas.frame_rate;
        if t != self.playhead {
            self.changed.playhead = true;
        }
        if rate.frame_index(t) != rate.frame_index(self.playhead) {
            self.changed.inspector = true;
        }
        self.playhead = t;
        self.audio.seek(t)?;
        self.request_preview();
        Ok(())
    }

    /// Steps by whole frames of the project's frame rate: exact, never float time.
    pub fn step_frames(&mut self, frames: i64) -> Result<()> {
        let rate = self.project().canvas.frame_rate;
        let index = rate.frame_index(self.playhead);
        let target = index
            .checked_add(frames)
            .ok_or_else(|| AppError::invalid("that is too many frames"))?;
        let t = if target < 0 {
            Ticks::ZERO
        } else {
            rate.frame_start(target)?
        };
        self.seek(t)
    }

    /// Moves the playhead to a frame number.
    pub fn seek_frame(&mut self, frame: i64) -> Result<()> {
        let rate = self.project().canvas.frame_rate;
        let t = if frame < 0 {
            Ticks::ZERO
        } else {
            rate.frame_start(frame)?
        };
        self.seek(t)
    }

    /// Jumps to the previous (`forward == false`) or next clip edge or marker.
    pub fn jump_to_edge(&mut self, forward: bool) -> Result<()> {
        let mut targets = reframe_core::snap::edge_targets(&self.project().timeline, &[]);
        targets.extend(self.project().marker_times());
        targets.sort();
        targets.dedup();
        let here = self.playhead;
        let target = if forward {
            targets.into_iter().find(|t| *t > here)
        } else {
            targets.into_iter().rev().find(|t| *t < here)
        };
        match target {
            Some(t) => self.seek(t),
            None if forward => self.seek(self.duration()),
            None => self.seek(Ticks::ZERO),
        }
    }

    pub fn set_snapping(&mut self, on: bool) {
        self.snapping = on;
        self.changed.timeline = true;
    }

    /// Sets the zoom in pixels per second (clamped to [`MIN_PPS`], [`MAX_PPS`]).
    pub fn set_zoom(&mut self, pps: f64) -> Result<()> {
        if !pps.is_finite() || pps <= 0.0 {
            return Err(AppError::invalid(format!("{pps} is not a zoom")));
        }
        self.pps = pps.clamp(MIN_PPS, MAX_PPS);
        self.changed.zoom = true;
        Ok(())
    }

    /// Multiplies the zoom by `factor` (> 1 zooms in).
    pub fn zoom_by(&mut self, factor: f64) -> Result<()> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(AppError::invalid(format!("{factor} is not a zoom factor")));
        }
        self.set_zoom(self.pps * factor)
    }

    /// Zooms so the whole project fits `width_px` pixels.
    pub fn zoom_to_fit(&mut self, width_px: f64) -> Result<()> {
        if !width_px.is_finite() || width_px <= 0.0 {
            return Err(AppError::invalid(format!("{width_px} is not a width")));
        }
        let secs = self.duration().as_secs_f64();
        if secs <= 0.0 {
            return self.set_zoom(DEFAULT_PPS);
        }
        self.set_zoom(width_px / secs)
    }

    /// The snap tolerance at the current zoom.
    pub fn snap_tolerance(&self) -> Ticks {
        Ticks(((SNAP_PIXELS / self.pps) * TICKS_PER_SECOND as f64) as i64)
    }

    /// Times a drag snaps to besides clip edges: the playhead and markers.
    pub(crate) fn snap_extras(&self) -> Vec<Ticks> {
        let mut extra = self.project().marker_times();
        extra.push(self.playhead);
        extra
    }

    /// `t` pulled to a nearby clip edge, marker or the playhead when snapping is on.
    pub fn snapped(&self, t: Ticks, exclude: &[Id]) -> Ticks {
        if !self.snapping {
            return t;
        }
        reframe_core::snap::snap(
            &self.project().timeline,
            t,
            self.snap_tolerance(),
            &self.snap_extras(),
            exclude,
        )
        .unwrap_or(t)
    }

    pub fn set_loop(&mut self, enabled: bool, range: Option<(Ticks, Ticks)>) -> Result<()> {
        let duration = self.duration();
        let range = if enabled {
            let range = match range {
                Some(r) => r,
                None => self.default_loop_range(),
            };
            if range.0 < Ticks::ZERO || range.1 <= range.0 || range.1 > duration {
                return Err(AppError::invalid(
                    "the loop must start at or after 0, end after it starts and stay inside the project",
                ));
            }
            Some(range)
        } else {
            self.loop_range
        };
        self.loop_enabled = enabled;
        self.loop_range = range;
        self.audio.set_loop(if enabled {
            range.map(|(a, b)| a..b)
        } else {
            None
        })?;
        self.changed.playhead = true;
        Ok(())
    }

    /// The span of the selected clips, or the whole project.
    fn default_loop_range(&self) -> (Ticks, Ticks) {
        let project = self.project();
        let spans: Vec<(Ticks, Ticks)> = self
            .selection
            .clips()
            .iter()
            .filter_map(|id| project.timeline.clip(*id))
            .filter_map(|c| c.end().ok().map(|e| (c.start, e)))
            .collect();
        match (
            spans.iter().map(|s| s.0).min(),
            spans.iter().map(|s| s.1).max(),
        ) {
            (Some(a), Some(b)) => (a, b),
            _ => (Ticks::ZERO, project.duration()),
        }
    }

    fn ensure_audio(&mut self) -> Result<()> {
        if self.audio.is_current(self.revision) {
            return Ok(());
        }
        let project = self.project_arc();
        let renderer = Renderer::new(self.root(), RenderOptions::default())?;
        let sound = self.sound.get_or_insert_with(SoundCache::live);
        let mixer = renderer.live_audio(&project, sound)?;
        let looping = if self.loop_enabled {
            self.loop_range.map(|(a, b)| a..b)
        } else {
            None
        };
        if self.audio.has_player() {
            return self.audio.exchange(self.revision, mixer, looping);
        }
        self.audio
            .build(self.revision, mixer, self.playhead, looping)
    }

    pub fn play(&mut self) -> Result<()> {
        if self.playing {
            return Ok(());
        }
        let duration = self.duration();
        if duration <= Ticks::ZERO {
            return Err(AppError::state(
                "the timeline is empty, there is nothing to play",
            ));
        }
        if self.playhead >= duration && !self.loop_enabled {
            self.playhead = Ticks::ZERO;
        }
        self.ensure_audio()?;
        self.audio.seek(self.playhead)?;
        self.audio.play()?;
        self.playing = true;
        self.changed.playhead = true;
        Ok(())
    }

    fn pause_playback(&mut self) {
        self.audio.pause();
        self.playing = false;
    }

    pub fn pause(&mut self) {
        if self.playing {
            self.follow_audio_clock();
        }
        self.pause_playback();
        self.changed.playhead = true;
        self.changed.inspector = true;
    }

    pub fn toggle_play(&mut self) -> Result<()> {
        if self.playing {
            self.pause();
            Ok(())
        } else {
            self.play()
        }
    }

    /// Rebuilds the audio after an edit during playback and carries on from where it was.
    fn resume_audio(&mut self) {
        let at = self.audio.position().unwrap_or(self.playhead);
        self.playhead = self.clamp_time(at);
        let result = self.ensure_audio().and_then(|()| self.audio.play());
        if let Err(error) = result {
            self.playing = false;
            self.set_error(Some(error.to_string()));
        }
    }

    // ------------------------------------------------------------ preview

    pub fn preview_scale(&self) -> f64 {
        self.preview_scale
    }

    pub fn set_preview_scale(&mut self, scale: f64) -> Result<()> {
        if !scale.is_finite() || !(0.05..=1.0).contains(&scale) {
            return Err(AppError::invalid(format!(
                "the preview scale must be 0.05 to 1, got {scale}"
            )));
        }
        self.preview_scale = scale;
        self.changed.timeline = true;
        self.last_preview_frame = None;
        self.request_preview();
        Ok(())
    }

    /// Asks the preview worker for the picture at the playhead; returns its generation.
    pub fn request_preview(&mut self) -> Option<u64> {
        self.load_cutout_if_used();
        if self.is_draft() {
            return None;
        }
        let still = self.still_in_player().map(Arc::new);
        // A version that is looked at, or a motion that is tried, is shown whole.
        let window = self.window().filter(|_| still.is_some());
        let mut time = if still.is_some() {
            Ticks::ZERO
        } else {
            self.playhead
        };
        let shown = still.or_else(|| self.shown_instead.clone());
        let mut project = shown.unwrap_or_else(|| self.project_arc());
        if let Some(unkeyed) = self.unkeyed {
            show_as_the_key_sees_it(Arc::make_mut(&mut project), unkeyed);
        }
        if self.changes_pictures() {
            self.photo_view(Arc::make_mut(&mut project));
        }
        if let Some(color) = self.tried_color {
            Arc::make_mut(&mut project).canvas.color = color;
        }
        if let Some(tried) = self.tried_motion.as_ref().filter(|_| !self.playing) {
            (project, time) = (Arc::clone(&tried.project), tried.time);
        }
        let result = self.preview.request(preview::Request {
            time: project.picture_time(time),
            project,
            root: self.root(),
            scale: self.preview_scale,
            use_proxies: self.use_proxies,
            playing: self.playing,
            scopes: self.scopes,
            hdr: self.hdr_view.window,
            marks: self.hdr_view.marks,
            cutout: self.cutout.clone(),
            window,
        });
        match result {
            Ok(generation) => {
                let frame = self.project().canvas.frame_rate.frame_index(self.playhead);
                self.last_preview_frame = Some((frame, self.revision));
                Some(generation)
            }
            Err(error) => {
                self.set_error(Some(error.to_string()));
                None
            }
        }
    }

    pub(crate) fn show_instead(&mut self, version: Option<Project>) {
        self.shown_instead = version.map(Arc::new);
        self.request_preview();
    }

    /// Shows the project as if `color` were its setting (`None`: as it is). It does not change.
    pub fn try_color(&mut self, color: Option<ColorSettings>) {
        if self.tried_color != color {
            self.tried_color = color;
            self.changed.project = true;
            self.request_preview();
        }
    }

    pub fn tried_color(&self) -> Option<ColorSettings> {
        self.tried_color
    }

    /// Whether the preview is measured; see [`reframe_engine::Scopes`].
    pub fn set_scopes(&mut self, on: bool) {
        if self.scopes != on {
            self.scopes = on;
            self.request_preview();
        }
    }

    /// How the player helps to judge an HDR project; see [`HdrView`].
    pub fn set_hdr_view(&mut self, view: HdrView) {
        if self.hdr_view != view {
            self.hdr_view = view;
            self.request_preview();
        }
    }

    /// Shows `clip` alone in the colours its chroma key works on (`None`: everything as it is)
    /// until told otherwise, so the colour to key out can be picked. The project does not change.
    pub(crate) fn show_unkeyed(&mut self, clip: Option<Id>) {
        if self.unkeyed != clip {
            self.unkeyed = clip;
            self.request_preview();
        }
    }

    /// A project saved with a cutout needs the model in every later session, not only in the one
    /// that switched the cutout on. Without it the picture's own error says so.
    pub(crate) fn load_cutout_if_used(&mut self) {
        if self.cutout.is_none()
            && uses_cutout(self.project())
            && let Ok(resolver) = self.installed_cutout(false)
        {
            self.cutout = Some(resolver);
        }
    }

    /// Allows `count` heavy jobs at once: exports, proxies, transcriptions and smart tools.
    pub fn set_job_limit(&mut self, count: usize) {
        self.job_limit = count;
    }

    /// Refuses another heavy job where the device already has enough to do.
    pub(crate) fn refuse_when_busy(&self) -> Result<()> {
        let running = [
            (
                self.export_status.state == ExportState::Running,
                "an export",
            ),
            (
                self.proxy_status.state == ProxyState::Running,
                "making proxies",
            ),
            (
                self.transcribe_status.state == TranscribeState::Running,
                "a transcription",
            ),
            (
                self.smart_status.state == SmartState::Running,
                "a smart tool",
            ),
        ];
        let mut running = running.iter().filter(|(on, _)| *on).map(|(_, name)| name);
        match running.clone().count() < self.job_limit {
            true => Ok(()),
            false => Err(AppError::state(format!(
                "wait until {} is done, or cancel it",
                running.next().unwrap_or(&"the other job")
            ))),
        }
    }

    // ------------------------------------------------------------ export

    /// Runs something that writes files in the place of an export: it is followed and stopped like one.
    /// `work` returns where the files are.
    pub(crate) fn write_files(
        &mut self,
        output: PathBuf,
        work: impl FnOnce(&CancelToken, &mut dyn FnMut(u64, u64)) -> Result<Written> + Send + 'static,
    ) -> Result<()> {
        self.refuse_in_draft()?;
        if self.export_status.state == ExportState::Running {
            return Err(AppError::state("an export is already running"));
        }
        self.refuse_when_busy()?;
        self.credits_beside = None;
        let job = ExportJob::run(self.events.sink(), work)?;
        self.exporting(job, &output);
        Ok(())
    }

    pub fn start_export(&mut self, settings: &ExportSettings) -> Result<()> {
        self.refuse_in_draft()?;
        if self.export_status.state == ExportState::Running {
            return Err(AppError::state("an export is already running"));
        }
        self.refuse_when_busy()?;
        // What the device cannot do is said before anything is written, folders included.
        let requests = requests(settings, self.project())?;
        reframe_render::check_export(self.project(), &requests[0])?;
        if let Some(parent) = settings
            .output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::io(parent.display().to_string(), e))?;
        }
        self.run_export(requests, &settings.output)
    }

    /// Draws the clips of a timeline for other editors; the timeline is written after them.
    pub(crate) fn export_clips(&mut self, file: TimelineFile) -> Result<()> {
        if self.export_status.state == ExportState::Running {
            return Err(AppError::state("an export is already running"));
        }
        self.refuse_when_busy()?;
        for request in &file.requests {
            reframe_render::check_export(self.project(), request)?;
        }
        file.make_folder()?;
        self.run_export(file.requests.clone(), &file.path)
            .inspect_err(|_| file.give_up())?;
        self.timeline_file = Some(file);
        Ok(())
    }

    fn run_export(&mut self, requests: Vec<ExportRequest>, output: &Path) -> Result<()> {
        // Those of an export that failed belong to nothing.
        self.credits_beside = None;
        self.refuse_unmeasured()?;
        let project = self.project().clone();
        let sink = self.events.sink();
        let cutout = self.cutout_for_export()?;
        let job = ExportJob::start(self.root(), project, requests, sink, cutout)?;
        self.exporting(job, output);
        Ok(())
    }

    /// The model that cuts subjects out, when stills need it.
    pub(crate) fn cutout_for_stills(&self) -> Result<Option<Arc<dyn CutoutResolver>>> {
        let graphics = self
            .project()
            .stills
            .iter()
            .filter_map(|still| still.graphic());
        let uses = graphics.into_iter().any(|graphic| graphic.cuts_out());
        uses.then(|| self.export_cutout()).transpose()
    }

    fn cutout_for_export(&self) -> Result<Option<Arc<dyn CutoutResolver>>> {
        let uses = cuts_out(&self.project().timeline);
        uses.then(|| self.export_cutout()).transpose()
    }

    fn exporting(&mut self, job: ExportJob, output: &Path) {
        self.export = Some(job);
        self.export_status = ExportStatus {
            state: ExportState::Running,
            done: 0,
            total: 0,
            output: Some(output.display().to_string()),
            error: None,
            notes: Vec::new(),
        };
        self.changed.export = true;
    }

    /// Writes one video per row of a table into the folder `settings.output`. The project does not
    /// change; videos that are there from the same values are kept.
    pub fn start_batch(&mut self, table: &str, settings: &ExportSettings) -> Result<()> {
        if self.export_status.state == ExportState::Running {
            return Err(AppError::state("an export is already running"));
        }
        self.refuse_when_busy()?;
        let batch = Batch::read(self.project(), table)?;
        let mut settings = settings.clone();
        let preset = settings.preset.get_or_insert_with(|| "mp4-h264".into());
        let known = reframe_render::Preset::parse(preset);
        let known = known.ok_or_else(|| AppError::invalid(format!("unknown preset {preset:?}")))?;
        if known == reframe_render::Preset::Pngs {
            let why = "a batch writes one file per row; choose a format with one file";
            return Err(AppError::invalid(why));
        }
        self.credits_beside = None;
        let folder = settings.output.clone();
        let extension = known.extension();
        settings.output = folder.join(format!("video.{extension}"));
        reframe_render::check_export(self.project(), &requests(&settings, self.project())?[0])?;
        self.refuse_unmeasured()?;
        let (root, sink) = (self.root(), self.events.sink());
        let cutout = self.cutout_for_export()?;
        let into = folder.clone();
        let job = ExportJob::run(sink, move |cancel, progress| {
            const PARTS: f64 = 10_000.0;
            let how = format!("{:?}", settings);
            let mut shown = |part: f64| progress((part * PARTS) as u64, PARTS as u64);
            let to = Target {
                root: &root,
                folder: &into,
                extension,
                settings: &how,
            };
            let report = batch.run(&to, cancel, &mut shown, &mut |project, path, part| {
                let mut settings = settings.clone();
                settings.output = path.to_path_buf();
                let requests = requests(&settings, project)?;
                let progress = &mut |done: u64, total: u64| part(done as f64 / total.max(1) as f64);
                write_all(&root, project, &requests, cutout.as_ref(), cancel, progress).map(drop)
            })?;
            match report.problem() {
                _ if report.cancelled => Err(reframe_media::MediaError::Cancelled.into()),
                Some(problem) => Err(AppError::state(problem)),
                None => Ok(into.display().to_string().into()),
            }
        })?;
        self.exporting(job, &folder);
        Ok(())
    }

    pub fn cancel_export(&mut self) -> Result<()> {
        match (&self.export, self.export_status.state) {
            (Some(job), ExportState::Running) => {
                job.cancel();
                Ok(())
            }
            _ => Err(AppError::state("no export is running")),
        }
    }

    pub fn generate_proxies(&mut self, scale: f64) -> Result<()> {
        self.refuse_in_draft()?;
        if self.proxy_status.state == ProxyState::Running {
            return Err(AppError::state("proxy generation is already running"));
        }
        self.refuse_when_busy()?;
        let assets: Vec<_> = self
            .project()
            .assets
            .iter()
            .filter(|asset| asset.kind == reframe_core::AssetKind::Video)
            .filter(|asset| !self.assets.get(asset.id).is_some_and(|info| info.missing))
            .map(|asset| (asset.id, self.root().join(&asset.path)))
            .collect();
        if assets.is_empty() {
            return Err(AppError::state(
                "there are no available video assets to proxy",
            ));
        }
        let count = assets.len();
        self.proxy = Some(ProxyJob::start(
            self.root(),
            assets,
            scale,
            self.events.sink(),
        )?);
        self.proxy_status = ProxyStatus {
            state: ProxyState::Running,
            asset: None,
            done: 0,
            total: 0,
            count: 0,
            total_assets: count,
            use_proxies: self.use_proxies,
            error: None,
        };
        self.changed.proxy = true;
        Ok(())
    }

    pub fn cancel_proxies(&mut self) -> Result<()> {
        match (&self.proxy, self.proxy_status.state) {
            (Some(job), ProxyState::Running) => {
                job.cancel();
                Ok(())
            }
            _ => Err(AppError::state("proxy generation is not running")),
        }
    }

    pub fn set_use_proxies(&mut self, on: bool) {
        self.use_proxies = on;
        self.proxy_status.use_proxies = on;
        self.changed.proxy = true;
        self.request_preview();
    }

    pub fn set_input_factory(&mut self, factory: InputFactory) {
        self.input_factory = factory;
    }

    /// Shots, sound and speech of the media files.
    pub fn footage(&self) -> FootageIndex {
        self.footage.index()
    }

    /// Whether media files are looked through ahead of time, while the editor rests, and not only
    /// when something asks for it.
    pub fn set_index_ahead(&mut self, on: bool) {
        if self.index_ahead != on {
            self.index_ahead = on;
            self.pace_footage();
        }
    }

    /// How much the device can take at the moment. Work ahead of time waits until it is calm.
    pub fn set_strain(&mut self, strain: Strain) {
        if self.strain != strain {
            self.strain = strain;
            self.pace_footage();
        }
    }

    /// Work ahead of time would go on if the device were not warm or saving power.
    pub fn rests_for_the_device(&self) -> bool {
        self.index_ahead && self.strain != Strain::Calm
    }

    /// Writes speech down with `engine` instead of the installed models.
    pub fn set_speech_engine(&mut self, engine: Arc<dyn SpeechEngine>) {
        self.speech_engine = Some(engine);
        self.use_speech_engine();
    }

    pub(crate) fn use_speech_engine(&self) {
        let installed = || Arc::new(InstalledModels(self.models_dir().ok())) as Arc<_>;
        let engine = self.speech_engine.clone().unwrap_or_else(installed);
        self.footage.set_engine(engine);
    }

    fn pace_footage(&self) {
        if self.is_draft() {
            return;
        }
        let busy = self.strain != Strain::Calm
            || self.playing
            || self.is_recording()
            || self.dictation.is_listening()
            || self.is_importing()
            || self.export_status.state == ExportState::Running
            || self.proxy_status.state == ProxyState::Running
            || self.smart_status.state == SmartState::Running;
        self.footage.pace(self.index_ahead, busy);
    }

    fn follow_footage(&mut self) {
        // A draft looks into the index of its project.
        if self.is_draft() {
            return;
        }
        let Doc::Stored(store) = &self.doc else {
            self.footage.follow(None, Vec::new());
            return;
        };
        let root = store.folder();
        let assets = store.project().assets.iter();
        let sources = assets.filter_map(|asset| {
            let info = self.assets.get(asset.id)?;
            let timed = matches!(asset.kind, AssetKind::Video | AssetKind::Audio);
            let usable = timed && !info.missing && info.error.is_none();
            (usable && info.duration > Ticks::ZERO).then(|| Source {
                id: asset.id,
                file: root.join(&asset.path),
                duration: info.duration,
                has_picture: asset.kind == AssetKind::Video && info.has_video,
                has_sound: info.has_audio,
            })
        });
        self.footage.follow(Some(root), sources.collect());
    }

    pub fn start_transcription(
        &mut self,
        asset: Id,
        range: std::ops::Range<Ticks>,
        language: Option<String>,
    ) -> Result<()> {
        if self.transcribe_status.state == TranscribeState::Running {
            return Err(AppError::state("a transcription is already running"));
        }
        self.refuse_when_busy()?;
        self.media_path(asset)?;
        let index = self.footage();
        if index.known(asset).speech.is_none()
            && let Some(missing) = index.speech_missing()
        {
            return Err(missing);
        }
        let ask = index.ask(asset, Part::Speech, language)?;
        self.jobs += 1;
        let job = TranscribeJob::start(self.jobs, asset, ask, range, self.events.sink())?;
        self.transcribe = Some(job);
        self.job_turn = None;
        self.transcribe_status = TranscribeStatus {
            state: TranscribeState::Running,
            done: 0,
            total: 0,
            cues: 0,
            error: None,
        };
        self.changed.transcribe = true;
        Ok(())
    }

    pub fn cancel_transcription(&mut self) -> Result<()> {
        match (&self.transcribe, self.transcribe_status.state) {
            (Some(job), TranscribeState::Running) => {
                job.cancel();
                Ok(())
            }
            _ => Err(AppError::state("transcription is not running")),
        }
    }

    // ------------------------------------------------------------ events

    /// Handles everything the workers reported and advances the playhead from the audio clock.
    /// The QObject calls this whenever the notifier fires and on a timer while playing.
    pub fn poll(&mut self) -> Changed {
        for event in self.events.drain() {
            self.handle(event);
        }
        if self.playing {
            self.follow_audio_clock();
        }
        self.follow_sound();
        if self.prompter.since.is_some() {
            self.changed.teleprompter = true;
            if self.prompter_time() >= self.prompter_duration() {
                self.run_teleprompter(Some(false), None, None);
            }
        }
        self.measure_missing();
        self.continue_importing();
        self.pace_footage();
        self.follow_drafts();
        // The device writes into a small ring; what is not collected in time is lost.
        if let Some(recorder) = &mut self.recorder {
            recorder.poll();
        }
        self.dictation.poll();
        self.take_changed()
    }

    pub fn prompter_time(&self) -> Ticks {
        let running = self
            .prompter
            .since
            .map_or(0.0, |s| s.elapsed().as_secs_f64());
        let ticks = Ticks((running * TICKS_PER_SECOND as f64) as i64);
        Ticks(self.prompter.base.0 + ticks.0).min(self.prompter_duration())
    }

    /// How long the script takes to scroll by. One that stands still (speed 0) stays for good.
    pub fn prompter_duration(&self) -> Ticks {
        let prompter = &self.project().teleprompter;
        let lines = self.prompter.lines.unwrap_or_else(|| prompter.line_count());
        if prompter.speed == 0 {
            return Ticks(i64::MAX / 4);
        }
        let scroll = i64::from(lines) * 100 * TICKS_PER_SECOND / i64::from(prompter.speed);
        Ticks(prompter.countdown.0 + scroll)
    }

    pub fn prompter_playing(&self) -> bool {
        self.prompter.since.is_some()
    }

    /// Starts, stops or moves the teleprompter. Starting one that has ended begins again.
    pub fn run_teleprompter(&mut self, play: Option<bool>, to: Option<Ticks>, lines: Option<u32>) {
        let at = to.unwrap_or_else(|| self.prompter_time()).max(Ticks::ZERO);
        let play = play.unwrap_or(self.prompter.since.is_some());
        self.prompter.lines = lines.or(self.prompter.lines);
        let restart = play && self.prompter.since.is_none() && at >= self.prompter_duration();
        self.prompter.base = if restart { Ticks::ZERO } else { at };
        self.prompter.since = play.then(Instant::now);
        self.changed.teleprompter = true;
    }

    /// Blocks until the next worker event arrived and was handled (tests and shutdown).
    pub fn wait_for_event(&mut self, timeout: Duration) -> bool {
        match self.events.wait(timeout) {
            Some(event) => {
                self.handle(event);
                true
            }
            None => false,
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::PreviewReady(_) => {
                self.changed.preview = true;
                let load = self.preview.latest().map_or(self.load, |shown| shown.load);
                // Pausing shows the full quality again, so the note goes too.
                if load != self.load {
                    self.load = load;
                    self.changed.playhead = true;
                }
            }
            // Whoever shows them was woken and looks.
            Event::VersionsDrawn => {}
            Event::MediaReady(_) => {
                self.changed.assets = true;
                self.changed.timeline = true;
            }
            Event::MediaFailed(id, message) => {
                self.changed.assets = true;
                self.set_error(Some(format!("asset {}: {message}", id.0)));
            }
            Event::AssetProbed(info) => {
                if self
                    .assets
                    .get(info.id)
                    .is_some_and(|known| *known != *info)
                {
                    self.assets.insert(*info);
                    self.refresh_assets();
                    self.sync_context();
                    self.changed.timeline = true;
                    self.changed.inspector = true;
                    self.changed.assets = true;
                }
            }
            Event::ImportProgress { id, done, total } => self.import_progress(id, done, total),
            Event::ImportFinished { id, result } => self.finish_import(id, result),
            Event::ExportProgress { done, total } => {
                if self.export_status.state == ExportState::Running {
                    self.export_status.done = done;
                    self.export_status.total = total;
                    self.changed.export = true;
                }
            }
            Event::ExportFinished { result } => {
                if let Some(mut job) = self.export.take() {
                    job.join();
                }
                let result = match (self.timeline_file.take(), result) {
                    (Some(file), Ok(_)) => match file.write() {
                        Ok(()) => Ok(file.path.display().to_string().into()),
                        Err(error) => {
                            file.give_up();
                            Err(error.to_string())
                        }
                    },
                    (Some(file), failed) => {
                        file.give_up();
                        failed
                    }
                    (None, result) => result,
                };
                match result {
                    Ok(Written { place: path, notes }) => {
                        self.export_status.notes = notes;
                        if let Some(text) = self.credits_beside.take() {
                            let video = Path::new(&path);
                            let name = video.file_stem().unwrap_or_default().to_string_lossy();
                            let file = video.with_file_name(format!("{name}-credits.txt"));
                            if let Err(error) = reframe_access::write(&file, text) {
                                self.set_error(Some(format!("{}: {error}", file.display())));
                            }
                        }
                        self.export_status.state = ExportState::Finished;
                        self.export_status.output = Some(path);
                        self.export_status.done = self.export_status.total;
                    }
                    Err(message) if message == "cancelled" => {
                        self.export_status.state = ExportState::Cancelled;
                    }
                    Err(message) => {
                        self.export_status.state = ExportState::Failed;
                        self.export_status.error = Some(message);
                    }
                }
                self.changed.export = true;
            }
            Event::ModelProgress { id, done } => self.download_progress(id, done),
            Event::ModelFinished { id, result } => self.finish_download(id, result),
            Event::CheckFinished { id, result } => self.finish_check(id, result),
            Event::ThingFound { id, result } => self.finish_pick(id, result),
            Event::MomentsFound { id, result } => self.finish_moments(id, result),
            Event::DictationFinished { id, result } => self.finish_dictation(id, result),
            Event::ProxyProgress { asset, done, total } => {
                if done == total {
                    self.proxy_status.count += 1;
                }
                self.proxy_status.asset = Some(asset);
                self.proxy_status.done = done;
                self.proxy_status.total = total;
                self.changed.proxy = true;
            }
            Event::ProxyFinished { result } => {
                self.proxy = None;
                match result {
                    Ok(count) => {
                        self.proxy_status.state = ProxyState::Finished;
                        self.proxy_status.count = count;
                    }
                    Err(message) if message == "cancelled" => {
                        self.proxy_status.state = ProxyState::Cancelled;
                    }
                    Err(message) => {
                        self.proxy_status.state = ProxyState::Failed;
                        self.proxy_status.error = Some(message);
                    }
                }
                self.changed.proxy = true;
            }
            Event::SmartProgress { id, done, total } => {
                if self.smart.as_ref().is_some_and(|job| job.id == id) {
                    self.smart_status.done = done;
                    self.smart_status.total = total;
                    self.changed.smart = true;
                }
            }
            Event::SmartFinished { id, result } => {
                if self.smart.as_ref().is_some_and(|job| job.id == id) {
                    self.smart = None;
                    self.finish_smart(result);
                } else {
                    self.finish_measuring(id, result);
                }
            }
            Event::TranscribeProgress { id, done, total } => {
                if self.transcribe.as_ref().is_none_or(|job| job.id != id) {
                    return;
                }
                self.transcribe_status.done = done;
                self.transcribe_status.total = total;
                self.changed.transcribe = true;
            }
            Event::TranscribeFinished { id, result } => {
                let Some(job) = self.transcribe.take_if(|job| job.id == id) else {
                    return;
                };
                match result {
                    Ok(cues) => {
                        let count = cues.len();
                        let clips = clips_that_sound(self.project(), job.asset);
                        // Without a clip to follow, the captions keep the file's own times.
                        let op = if clips.is_empty() {
                            Operation::ImportCaptions {
                                cues,
                                replace: false,
                            }
                        } else {
                            Operation::CaptionClips { clips, cues }
                        };
                        match self.apply_job(|state| state.apply(op)) {
                            Ok(_) => {
                                self.transcribe_status.state = TranscribeState::Finished;
                                self.transcribe_status.cues = count;
                            }
                            Err(error) => {
                                self.transcribe_status.state = TranscribeState::Failed;
                                self.transcribe_status.error = Some(error.to_string());
                            }
                        }
                    }
                    Err(message) if message == "cancelled" => {
                        self.transcribe_status.state = TranscribeState::Cancelled;
                    }
                    Err(message) => {
                        self.transcribe_status.state = TranscribeState::Failed;
                        self.transcribe_status.error = Some(message);
                    }
                }
                self.changed.transcribe = true;
            }
        }
    }

    /// Runs a smart tool on a worker. One at a time; the result is applied as one undo step when
    /// it arrives, and `smart_json` follows the progress.
    pub fn start_smart(&mut self, tool: &str, request: SmartRequest) -> Result<()> {
        if self.smart_status.state == SmartState::Running {
            return Err(AppError::state("a smart tool is already running"));
        }
        self.refuse_when_busy()?;
        self.smart = Some(self.spawn_smart(request)?);
        self.job_turn = None;
        self.smart_status = SmartStatus {
            state: SmartState::Running,
            tool: tool.to_owned(),
            ..SmartStatus::default()
        };
        self.changed.smart = true;
        Ok(())
    }

    pub(crate) fn spawn_smart(&mut self, request: SmartRequest) -> Result<SmartJob> {
        self.jobs += 1;
        let (id, sink) = (self.jobs, self.events.sink());
        let cancel = CancelToken::new();
        let context = SmartContext::new(
            self.project_arc(),
            self.root(),
            self.assets.all().clone(),
            cancel.clone(),
            progress_events(id, sink.clone()),
        );
        let context = context.with_cutout(self.cutout_of(&request)?);
        let context = context.with_finder(self.finder_of(&request)?);
        let context = context.with_reader(self.reader_of(&request)?);
        SmartJob::start(id, context, cancel, request, sink)
    }

    /// Stops the running smart tool; whatever it still reports is ignored.
    pub fn cancel_smart(&mut self) -> Result<()> {
        if self.smart.take().is_none() {
            return Err(AppError::state("no smart tool is running"));
        }
        self.smart_status.state = SmartState::Cancelled;
        self.changed.smart = true;
        Ok(())
    }

    fn finish_smart(&mut self, result: std::result::Result<Box<SmartPlan>, String>) {
        let applied = result.and_then(|plan| {
            self.apply_job(|state| state.apply_smart(*plan))
                .map_err(|e| e.to_string())
        });
        match applied {
            Ok(outcome) => {
                if self.job_turn.is_none()
                    && ["pick_thing", "take_apart"].contains(&self.smart_status.tool.as_str())
                {
                    self.select_layers(&outcome.created);
                }
                self.smart_status.state = SmartState::Finished;
                self.smart_status.data = outcome.data;
            }
            Err(message) => {
                self.smart_status.state = SmartState::Failed;
                self.smart_status.error = Some(message);
            }
        }
        self.changed.smart = true;
    }

    /// Tells when sound effects are still being worked out, and what could not be read.
    fn follow_sound(&mut self) {
        let Some(sound) = &self.sound else { return };
        let pending = self.playing && sound.has_untreated();
        if let Some(error) = sound.take_error() {
            self.set_error(Some(error.to_string()));
        }
        if pending != self.sound_pending {
            self.sound_pending = pending;
            self.changed.playhead = true;
        }
    }

    fn follow_audio_clock(&mut self) {
        let duration = self.duration();
        if let Some(position) = self.audio.position() {
            let position = Ticks(position.0.clamp(0, duration.0));
            if position != self.playhead {
                let rate = self.project().canvas.frame_rate;
                let frame = rate.frame_index(position);
                self.changed.playhead = true;
                self.playhead = position;
                if self.last_preview_frame != Some((frame, self.revision)) {
                    self.request_preview();
                }
            }
        }
        if self.audio.finished() && !self.loop_enabled {
            self.pause_playback();
            self.playhead = duration;
            self.changed.playhead = true;
            self.changed.inspector = true;
            self.request_preview();
        }
    }

    /// The export worker's latest word.
    pub fn smart_status(&self) -> &SmartStatus {
        &self.smart_status
    }

    pub fn transcribe_status(&self) -> &TranscribeStatus {
        &self.transcribe_status
    }

    pub fn export_status(&self) -> &ExportStatus {
        &self.export_status
    }
    pub fn proxy_json(&self) -> String {
        serde_json::json!({
            "state": self.proxy_status.state.name(),
            "asset": self.proxy_status.asset,
            "done": self.proxy_status.done,
            "total": self.proxy_status.total,
            "fraction": self.proxy_status.fraction(),
            "count": self.proxy_status.count,
            "totalAssets": self.proxy_status.total_assets,
            "useProxies": self.use_proxies,
            "error": self.proxy_status.error,
        })
        .to_string()
    }

    pub fn smart_json(&self) -> String {
        serde_json::json!({
            "state": self.smart_status.state.name(),
            "tool": self.smart_status.tool,
            "fraction": self.smart_status.fraction(),
            "data": self.smart_status.data,
            "error": self.smart_status.error,
        })
        .to_string()
    }

    pub fn transcribe_json(&self) -> String {
        serde_json::json!({
            "state": self.transcribe_status.state.name(),
            "done": self.transcribe_status.done,
            "total": self.transcribe_status.total,
            "fraction": self.transcribe_status.fraction(),
            "cues": self.transcribe_status.cues,
            "error": self.transcribe_status.error,
        })
        .to_string()
    }
}

/// What an import did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ImportReport {
    pub imported: Vec<Id>,
    /// Source path and why it was refused.
    pub failed: Vec<(PathBuf, String)>,
}

/// What kind of media the file at `path` really is, or why it cannot be used. Looking before
/// importing keeps files nothing can read out of the project.
pub fn inspect_media(path: &Path) -> std::result::Result<AssetKind, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    if !path.is_file() {
        return Err(format!("{name} does not exist"));
    }
    let kind = ProjectStore::media_kind(path)
        .ok_or_else(|| format!("{name} is not a video, sound, picture, font or .cube file"))?;
    let unreadable =
        || format!("{name} cannot be read; it may be damaged or in an unsupported format");
    match kind {
        // The store looks into fonts, and at their licence.
        AssetKind::Lut | AssetKind::Font => Ok(kind),
        AssetKind::Image => match ImageSource::open(path) {
            Ok(_) => Ok(kind),
            Err(_) => Err(unreadable()),
        },
        AssetKind::Video | AssetKind::Audio => {
            let probed = reframe_media::probe(path).map_err(|error| match error {
                MediaError::UnsupportedColour(reason) => {
                    format!("{name} cannot be shown: {reason}")
                }
                _ => unreadable(),
            })?;
            match (&probed.video, &probed.audio) {
                // Cover art makes a song look like a video; the extension settles it.
                (Some(_), Some(_)) => Ok(kind),
                (Some(_), None) => Ok(AssetKind::Video),
                (None, Some(_)) => Ok(AssetKind::Audio),
                (None, None) => Err(unreadable()),
            }
        }
    }
}

/// Whether any clip, nested ones included, has its background cut out.
pub(crate) fn uses_cutout(project: &Project) -> bool {
    let mut stills = project.stills.iter().filter_map(|still| still.graphic());
    stills.any(|graphic| graphic.cuts_out()) || cuts_out(&project.timeline)
}

fn cuts_out(timeline: &Timeline) -> bool {
    timeline.tracks().any(|(track, _)| {
        track.clips.iter().any(|clip| {
            clip.cutout
                || matches!(&clip.kind, ClipKind::Graphic(graphic) if graphic.cuts_out())
                || matches!(&clip.kind, ClipKind::Compound { timeline } if cuts_out(timeline))
        })
    })
}

/// The clips of the timeline in which `asset` can be heard.
fn clips_that_sound(project: &Project, asset: Id) -> Vec<Id> {
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    clips
        .filter(|c| matches!(c.kind, ClipKind::Media { asset: a } if a == asset))
        .filter(|c| !c.audio.mute)
        .map(|c| c.id)
        .collect()
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
#[cfg(test)]
mod tests {
    //! Every public method and error path of [`EditorState`], hermetically: audio runs on the
    //! silent real-time clock ([`crate::audio_engine::silent_factory`]), projects live in
    //! `tempfile` folders, and edits use real core operations (`RenameProject`, `AddTrack`,
    //! `AddClip`, `AddMarker`, `ImportAsset`), so no media file, audio device or window is
    //! involved. `Effect` clips on overlay tracks stand in for media clips: they need no asset.
    //!
    //! Covered: defaults; new/open/save/save-as and their error paths; missing media and crash
    //! recovery; the recent list; history (undo/redo, gestures, keyed coalescing); selection and
    //! pruning; playhead, stepping, edges and playback; snapping; zoom; loop ranges; preview
    //! scale and the published frame; export start/cancel/status through the event queue;
    //! `poll`/`wait_for_event`; `last_error` clearing on the next successful action.

    use reframe_core::store::{AUTOSAVE_DIR, JOURNAL_FILE, MEDIA_DIR, PROJECT_FILE, StoreError};
    use reframe_core::{AssetKind, ClipKind, Rgba, TrackKind};
    use tempfile::tempdir;

    use super::*;
    use crate::audio_engine::silent_factory;

    fn sec(s: i64) -> Ticks {
        Ticks::from_secs(s).unwrap()
    }

    fn rename(name: &str) -> Operation {
        Operation::RenameProject {
            name: name.to_owned(),
        }
    }

    /// An [`EditorState`] on the silent clock; no audio device is ever opened.
    fn session() -> EditorState {
        EditorState::with_audio(silent_factory())
    }

    /// `new_project` as a 1080x1920 30 fps project, into `folder` or scratch.
    fn new_in(state: &mut EditorState, name: &str, folder: Option<&Path>) -> Result<()> {
        state.new_project(name, 1080, 1920, FrameRate::FPS_30, folder, false)
    }

    /// Adds an overlay track holding one `Effect` clip per `(start, duration)` span; returns
    /// the track and clip ids.
    fn overlay_clips(state: &mut EditorState, spans: &[(Ticks, Ticks)]) -> (Id, Vec<Id>) {
        let track = state
            .apply(Operation::AddTrack {
                kind: TrackKind::Overlay,
                index: None,
            })
            .unwrap()
            .created[0];
        let mut clips = Vec::new();
        for &(start, duration) in spans {
            let clip = state
                .apply(Operation::AddClip {
                    track,
                    kind: ClipKind::Effect,
                    start,
                    duration,
                    trim_in: Ticks::ZERO,
                })
                .unwrap()
                .created[0];
            clips.push(clip);
        }
        (track, clips)
    }

    /// A saved project plus one unsaved, journaled edit: a session that crashed.
    fn crashed(folder: &Path) {
        let mut state = session();
        new_in(&mut state, "Crashed", Some(folder)).unwrap();
        state.apply(rename("After the crash")).unwrap();
    }

    #[test]
    fn new_is_a_clean_scratch_session() {
        let mut state = EditorState::new();
        assert_eq!(state.project().name, "Untitled");
        assert_eq!(state.project().canvas.width, 1080);
        assert_eq!(state.project().canvas.height, 1920);
        assert!(state.folder().is_none());
        assert_eq!(state.root(), PathBuf::from("."));
        assert_eq!(state.playhead(), Ticks::ZERO);
        assert_eq!(state.pps(), DEFAULT_PPS);
        assert!(state.snapping());
        assert_eq!(state.preview_scale(), DEFAULT_PREVIEW_SCALE);
        assert_eq!(state.revision(), 0);
        assert_eq!(state.recovery_pending(), 0);
        assert!(state.selection().is_empty());
        assert!(state.missing_media().is_empty());
        assert!(!state.is_playing());
        assert!(!state.is_dirty());
        assert!(state.last_error().is_none());
        assert!(state.take_changed().any());
        assert!(!state.take_changed().any());
        assert_eq!(EditorState::default().pps(), DEFAULT_PPS);
    }

    #[test]
    fn new_project_saves_the_folder_and_refuses_occupied_ones() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("proj");
        let mut state = session();
        new_in(&mut state, "Movie", Some(folder.as_path())).unwrap();
        assert_eq!(state.folder(), Some(folder.as_path()));
        assert_eq!(state.root(), folder);
        assert!(folder.join(PROJECT_FILE).is_file());
        assert!(folder.join(MEDIA_DIR).is_dir());
        assert!(folder.join(AUTOSAVE_DIR).is_dir());
        assert!(!state.is_dirty()); // created and saved in one step
        state.apply(rename("Renamed")).unwrap();
        assert!(state.is_dirty());
        state.save_project().unwrap();
        assert!(!state.is_dirty());
        // the occupied folder is refused and the current project stays open
        let error = new_in(&mut state, "Dup", Some(folder.as_path())).unwrap_err();
        assert!(matches!(
            error,
            AppError::Store(StoreError::AlreadyExists(_))
        ));
        assert_eq!(state.folder(), Some(folder.as_path()));
        assert_eq!(state.project().name, "Renamed");
        // without a folder the project is scratch
        new_in(&mut state, "Scratch", None).unwrap();
        assert!(state.folder().is_none());
        assert_eq!(state.root(), PathBuf::from("."));
        assert_eq!(state.project().name, "Scratch");
    }

    #[test]
    fn save_as_gives_a_scratch_project_a_folder_once() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("saved");
        let mut state = session();
        // a scratch project cannot be saved in place
        let error = state.save_project().unwrap_err();
        assert!(matches!(error, AppError::State(_)));
        assert!(error.to_string().contains("save_project_as"));
        state.save_project_as(Some(&folder)).unwrap();
        assert_eq!(state.folder(), Some(folder.as_path()));
        assert!(folder.join(PROJECT_FILE).is_file());
        assert!(!state.is_dirty()); // saved on creation
        // a folder that holds a project is never written over
        let error = state.save_project_as(Some(&folder)).unwrap_err();
        assert!(error.to_string().contains("already"), "{error}");
        assert_eq!(state.folder(), Some(folder.as_path()));
        // in-place save works now and clears the dirty flag
        state.apply(rename("Edited")).unwrap();
        assert!(state.is_dirty());
        state.save_project().unwrap();
        assert!(!state.is_dirty());
    }

    #[test]
    fn open_refuses_the_open_folder_and_non_projects() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("proj");
        let mut state = session();
        new_in(&mut state, "Movie", Some(folder.as_path())).unwrap();
        let error = state.open_project(&folder, false).unwrap_err();
        assert!(matches!(error, AppError::State(_)));
        assert!(error.to_string().contains("already open"));
        let error = state
            .open_project(&dir.path().join("missing"), false)
            .unwrap_err();
        assert!(matches!(error, AppError::Store(StoreError::NotAProject(_))));
        // the failed opens left the current project open
        assert_eq!(state.folder(), Some(folder.as_path()));
    }

    #[test]
    fn open_reports_media_whose_file_is_absent() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("proj");
        let mut first = session();
        new_in(&mut first, "Broken", Some(folder.as_path())).unwrap();
        // ImportAsset registers a file that should be in media/ but is not there
        let asset = first
            .apply(Operation::ImportAsset {
                kind: AssetKind::Image,
                path: "media/gone.png".to_owned(),
                made: None,
            })
            .unwrap()
            .created[0];
        first.save_project().unwrap();
        drop(first);
        let mut second = session();
        let summary = second.open_project(&folder, false).unwrap();
        assert_eq!(
            summary.missing_media,
            vec![(asset, "media/gone.png".to_owned())]
        );
        assert_eq!(
            second.missing_media(),
            [(asset, "media/gone.png".to_owned())].as_slice()
        );
        assert!(second.asset_info(asset).expect("probed").missing);
        assert_eq!(summary.recoverable_ops, 0);
        assert_eq!(summary.migrated_from, None);
        assert!(!summary.journal_damaged);
    }

    #[test]
    fn recover_replays_the_journal_and_frees_editing() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("proj");
        crashed(&folder);
        let mut state = session();
        let summary = state.open_project(&folder, false).unwrap();
        assert_eq!(summary.recoverable_ops, 1);
        assert_eq!(state.recovery_pending(), 1);
        assert_eq!(state.project().name, "Crashed"); // the saved file, not the journal
        // while the journal waits for a decision, the store refuses edits
        let error = state.apply(rename("Nope")).unwrap_err();
        assert!(matches!(
            error,
            AppError::Store(StoreError::RecoveryPending)
        ));
        // the window is told to ask again, not that something failed
        let refused = state.invoke("rename_project", &serde_json::json!({ "name": "Nope" }));
        assert!(!refused.ok);
        assert_eq!(refused.data["recovery"], 1);
        assert_eq!(state.last_error(), None);
        let report = state.recover_project().unwrap();
        assert_eq!(report.applied, 1);
        assert!(!report.stopped_early);
        assert_eq!(state.recovery_pending(), 0);
        assert_eq!(state.project().name, "After the crash");
        assert!(state.is_dirty());
        // with the journal replayed, editing works again
        state.apply(rename("Edited")).unwrap();
        assert_eq!(state.project().name, "Edited");
    }

    #[test]
    fn discard_recovery_throws_the_journal_away() {
        let dir = tempdir().unwrap();
        let folder = dir.path().join("proj");
        crashed(&folder);
        let mut state = session();
        let summary = state.open_project(&folder, false).unwrap();
        assert_eq!(summary.recoverable_ops, 1);
        assert_eq!(state.recovery_pending(), 1);
        state.discard_recovery().unwrap();
        assert_eq!(state.recovery_pending(), 0);
        assert_eq!(state.project().name, "Crashed"); // the saved project is kept
        assert!(!folder.join(AUTOSAVE_DIR).join(JOURNAL_FILE).exists());
        // the journal is gone, so editing works straight away
        state.apply(rename("Kept")).unwrap();
        assert_eq!(state.project().name, "Kept");
    }

    #[test]
    fn recovery_of_a_scratch_project_is_a_typed_error() {
        let mut state = session();
        let error = state.recover_project().unwrap_err();
        assert!(matches!(error, AppError::State(_)));
        assert!(error.to_string().contains("nothing to recover"));
        let error = state.discard_recovery().unwrap_err();
        assert!(matches!(error, AppError::State(_)));
        assert!(error.to_string().contains("nothing to discard"));
    }

    #[test]
    fn the_recent_list_needs_a_config_directory() {
        let config = tempdir().unwrap();
        let store = tempdir().unwrap();
        let a = store.path().join("a");
        let b = store.path().join("b");
        let mut state = session();
        // without a config directory the list is empty and forgetting is a no-op
        assert!(state.recent_projects().is_empty());
        assert!(state.forget_recent(&a).unwrap().is_empty());
        state.set_config_dir(Some(config.path().to_path_buf()));
        new_in(&mut state, "Alpha", Some(a.as_path())).unwrap();
        new_in(&mut state, "Beta", Some(b.as_path())).unwrap();
        let list = state.recent_projects();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].path, b); // most recent first
        // a config directory set after start-up (the window does it on load) republishes the list
        let mut late = session();
        late.take_changed();
        late.set_config_dir(Some(config.path().to_path_buf()));
        assert!(late.take_changed().project);
        assert_eq!(list[0].name, "Beta");
        // opening touches the list too
        state.open_project(&a, false).unwrap();
        assert_eq!(state.recent_projects()[0].path, a);
        // forgetting an unknown folder changes nothing
        assert_eq!(
            state
                .forget_recent(&store.path().join("nope"))
                .unwrap()
                .len(),
            2
        );
        // forgetting a known one removes it
        let list = state.forget_recent(&a).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, b);
    }

    #[test]
    fn undo_and_redo_restore_the_project_exactly() {
        let mut state = session();
        assert!(!state.undo().unwrap()); // empty history: Ok(false), no error
        assert!(!state.redo().unwrap());
        let before = state.project().to_json().unwrap();
        let revision = state.revision();
        overlay_clips(&mut state, &[(Ticks::ZERO, sec(1))]);
        state.apply(rename("Named")).unwrap();
        assert!(state.is_dirty());
        assert!(state.revision() > revision);
        assert_eq!(state.history().undo_len(), 3);
        while state.undo().unwrap() {}
        assert_eq!(state.project().to_json().unwrap(), before);
        assert!(!state.undo().unwrap());
        // redo reapplies the same steps in order
        assert!(state.redo().unwrap());
        assert_eq!(state.history().redo_len(), 2);
        while state.redo().unwrap() {}
        assert_eq!(state.project().name, "Named");
        assert_eq!(state.project().clip_count(), 1);
        assert!(!state.redo().unwrap());
    }

    #[test]
    fn a_gesture_merges_its_edits_into_one_undo_step() {
        let mut state = session();
        state.begin_gesture();
        state.apply(rename("One")).unwrap();
        state.apply(rename("Two")).unwrap();
        state.end_gesture();
        assert_eq!(state.history().undo_len(), 1);
        assert!(state.undo().unwrap());
        assert_eq!(state.project().name, "Untitled"); // before the whole gesture
        assert!(!state.undo().unwrap());
    }

    #[test]
    fn keyed_edits_coalesce_until_the_key_or_gesture_changes() {
        let mut state = session();
        state.apply_keyed(rename("A"), "name").unwrap();
        state.apply_keyed(rename("B"), "name").unwrap();
        assert_eq!(state.history().undo_len(), 1); // the same key merged
        state.apply_keyed(rename("C"), "other").unwrap();
        assert_eq!(state.history().undo_len(), 2); // a new key is a new step
        state.end_gesture();
        state.apply_keyed(rename("D"), "other").unwrap();
        assert_eq!(state.history().undo_len(), 3); // the ended gesture broke the run
        let pause = |state: &mut EditorState| {
            let last = state.gestures.keyed.as_mut().unwrap();
            last.at = last.at.checked_sub(KEYED_PAUSE).unwrap();
        };
        pause(&mut state);
        state.apply_keyed(rename("E"), "other").unwrap();
        assert_eq!(state.history().undo_len(), 4); // the user stopped in between
        pause(&mut state);
        state.apply_joined(rename("F"), "other").unwrap();
        assert_eq!(state.history().undo_len(), 4); // this key says itself when it ends
        while state.undo().unwrap() {}
        assert_eq!(state.project().name, "Untitled");
    }

    #[test]
    fn selection_modes_unknown_ids_and_pruning_after_delete() {
        let mut state = session();
        let spans = [(Ticks::ZERO, sec(1)), (sec(2), sec(1))];
        let (track, clips) = overlay_clips(&mut state, &spans);
        let (first, second) = (clips[0], clips[1]);
        state.select(&[first], SelectMode::Replace);
        assert_eq!(state.selection().clips(), [first]);
        assert_eq!(state.selection().primary(), Some(first));
        state.select(&[second], SelectMode::Add);
        assert_eq!(state.selection().clips(), [first, second]);
        state.select(&[first], SelectMode::Toggle);
        assert_eq!(state.selection().clips(), [second]);
        // ids that do not exist are ignored
        state.select(&[Id(999)], SelectMode::Add);
        assert_eq!(state.selection().clips(), [second]);
        // the track can be selected, unknown ones are a typed error, None clears
        state.select_track(Some(track)).unwrap();
        assert_eq!(state.selection().track(), Some(track));
        assert!(matches!(
            state.select_track(Some(Id(999))),
            Err(AppError::NotFound(_))
        ));
        state.select_track(None).unwrap();
        assert_eq!(state.selection().track(), None);
        // deleting a selected clip prunes it from the selection
        state.select(&[second], SelectMode::Replace);
        state
            .apply(Operation::DeleteClip {
                clip: second,
                ripple: false,
            })
            .unwrap();
        assert!(state.selection().clips().is_empty());
        state.clear_selection();
        assert!(state.selection().clips().is_empty());
    }

    #[test]
    fn select_all_takes_every_clip_on_every_track() {
        let mut state = session();
        let (_, clips_a) = overlay_clips(&mut state, &[(Ticks::ZERO, sec(1))]);
        let (_, clips_b) = overlay_clips(&mut state, &[(sec(2), sec(1))]);
        state.select_all();
        let clips = state.selection().clips();
        assert_eq!(clips.len(), 2);
        assert!(clips.contains(&clips_a[0]));
        assert!(clips.contains(&clips_b[0]));
    }

    #[test]
    fn seek_and_step_frames_are_exact_and_clamped() {
        let mut state = session();
        overlay_clips(&mut state, &[(Ticks::ZERO, sec(3))]);
        let per_frame = FrameRate::FPS_30.ticks_per_frame();
        // stepping is exact at 30 fps
        state.step_frames(10).unwrap();
        assert_eq!(state.playhead(), Ticks(10 * per_frame.0));
        state.step_frames(-10).unwrap();
        assert_eq!(state.playhead(), Ticks::ZERO);
        state.step_frames(-5).unwrap(); // before the start clamps to zero
        assert_eq!(state.playhead(), Ticks::ZERO);
        // a step that cannot name a frame is a typed error
        assert!(matches!(
            state.step_frames(i64::MAX),
            Err(AppError::Time(_))
        ));
        // seeking clamps to the timeline
        state.seek(sec(-1)).unwrap();
        assert_eq!(state.playhead(), Ticks::ZERO);
        state.seek(sec(30)).unwrap();
        assert_eq!(state.playhead(), sec(3));
        state.seek(sec(1)).unwrap();
        assert_eq!(state.playhead(), sec(1));
        // frame addressing
        state.seek_frame(-3).unwrap();
        assert_eq!(state.playhead(), Ticks::ZERO);
        state.seek_frame(2).unwrap();
        assert_eq!(state.playhead(), Ticks(2 * per_frame.0));
    }

    #[test]
    fn jump_to_edge_walks_clip_edges_and_markers() {
        let mut state = session();
        overlay_clips(&mut state, &[(sec(1), sec(2))]); // edges at 1s and 3s
        let mid = Ticks(sec(2).0 + TICKS_PER_SECOND / 2); // a marker at 2.5s
        state
            .apply(Operation::AddMarker {
                time: mid,
                label: "mid".to_owned(),
                color: Rgba::GREEN,
                follow: false,
            })
            .unwrap();
        assert_eq!(state.duration(), sec(3));
        state.jump_to_edge(true).unwrap();
        assert_eq!(state.playhead(), sec(1));
        state.jump_to_edge(true).unwrap();
        assert_eq!(state.playhead(), mid);
        state.jump_to_edge(true).unwrap();
        assert_eq!(state.playhead(), sec(3));
        state.jump_to_edge(true).unwrap(); // nothing later: the end of the timeline
        assert_eq!(state.playhead(), sec(3));
        state.jump_to_edge(false).unwrap();
        assert_eq!(state.playhead(), mid);
        state.jump_to_edge(false).unwrap();
        assert_eq!(state.playhead(), sec(1));
        state.jump_to_edge(false).unwrap();
        assert_eq!(state.playhead(), Ticks::ZERO);
        state.jump_to_edge(false).unwrap(); // nothing earlier: the start
        assert_eq!(state.playhead(), Ticks::ZERO);
    }

    #[test]
    fn playback_needs_a_timeline_and_pauses_from_the_clock() {
        let mut state = session();
        let error = state.play().unwrap_err();
        assert!(matches!(error, AppError::State(_)));
        assert!(error.to_string().contains("nothing to play"));
        overlay_clips(&mut state, &[(Ticks::ZERO, sec(3))]);
        state.play().unwrap();
        assert!(state.is_playing());
        // pause follows the audio clock: on the silent real-time clock the playhead is at or
        // just past where playback started, and never outside the timeline
        let started = state.playhead();
        state.pause();
        assert!(!state.is_playing());
        assert!(state.playhead() >= started);
        assert!(state.playhead() <= sec(3));
        // toggle both ways
        state.toggle_play().unwrap();
        assert!(state.is_playing());
        state.toggle_play().unwrap();
        assert!(!state.is_playing());
    }

    #[test]
    fn snapping_pulls_to_edges_within_the_tolerance() {
        let mut state = session();
        let (_, clips) = overlay_clips(&mut state, &[(sec(1), sec(2))]);
        let clip = clips[0];
        let tolerance = Ticks(((SNAP_PIXELS / DEFAULT_PPS) * TICKS_PER_SECOND as f64) as i64);
        assert_eq!(state.snap_tolerance(), tolerance);
        let near = Ticks(sec(1).0 - tolerance.0 / 2);
        assert_eq!(state.snapped(near, &[]), sec(1)); // pulled to the clip's start
        let far = Ticks(sec(1).0 - 2 * tolerance.0);
        assert_eq!(state.snapped(far, &[]), far); // too far: identity
        // excluding the clip ignores its edges
        assert_eq!(state.snapped(near, &[clip]), near);
        // so does turning snapping off
        state.set_snapping(false);
        assert!(!state.snapping());
        assert_eq!(state.snapped(near, &[]), near);
        // the tolerance follows the zoom
        state.set_zoom(DEFAULT_PPS * 2.0).unwrap();
        assert_eq!(state.snap_tolerance(), Ticks(tolerance.0 / 2));
    }

    #[test]
    fn zoom_clamps_and_rejects_impossible_values() {
        let mut state = session();
        assert_eq!(state.pps(), DEFAULT_PPS);
        state.set_zoom(0.5).unwrap();
        assert_eq!(state.pps(), MIN_PPS);
        state.set_zoom(MAX_PPS * 10.0).unwrap();
        assert_eq!(state.pps(), MAX_PPS);
        for bad in [f64::NAN, 0.0, -80.0, f64::INFINITY] {
            assert!(matches!(state.set_zoom(bad), Err(AppError::Invalid(_))));
            assert!(matches!(state.zoom_by(bad), Err(AppError::Invalid(_))));
        }
        state.set_zoom(100.0).unwrap();
        state.zoom_by(2.0).unwrap();
        assert_eq!(state.pps(), 200.0);
        // an empty project fits at the default zoom whatever the width
        state.zoom_to_fit(500.0).unwrap();
        assert_eq!(state.pps(), DEFAULT_PPS);
        for bad in [-500.0, 0.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(state.zoom_to_fit(bad), Err(AppError::Invalid(_))));
        }
        // a 3-second timeline in 300 pixels is 100 pixels per second
        overlay_clips(&mut state, &[(Ticks::ZERO, sec(3))]);
        state.zoom_to_fit(300.0).unwrap();
        assert_eq!(state.pps(), 100.0);
    }

    #[test]
    fn loop_ranges_validate_and_survive_being_switched_off() {
        // an empty timeline has no loopable range at all
        let mut empty = session();
        assert!(matches!(
            empty.set_loop(true, None),
            Err(AppError::Invalid(_))
        ));

        let mut state = session();
        let (_, clips) = overlay_clips(&mut state, &[(sec(1), sec(2)), (sec(4), sec(1))]);
        // the default range is the span of the selection
        state.select(&[clips[0]], SelectMode::Replace);
        state.set_loop(true, None).unwrap();
        assert!(state.loop_enabled);
        assert_eq!(state.loop_range, Some((sec(1), sec(3))));
        // an explicit range is validated against the timeline (duration is 5s)
        state.set_loop(true, Some((sec(4), sec(5)))).unwrap();
        for bad in [(sec(5), sec(5)), (Ticks(-1), sec(1)), (sec(4), sec(6))] {
            assert!(matches!(
                state.set_loop(true, Some(bad)),
                Err(AppError::Invalid(_))
            ));
        }
        // switching off keeps the stored range
        state.set_loop(false, None).unwrap();
        assert!(!state.loop_enabled);
        assert_eq!(state.loop_range, Some((sec(4), sec(5))));
        // and switching back on validates again
        state.set_loop(true, Some((sec(4), sec(5)))).unwrap();
        assert!(state.loop_enabled);
    }

    #[test]
    fn preview_scale_bounds_and_rejections() {
        let mut state = session();
        assert_eq!(state.preview_scale(), DEFAULT_PREVIEW_SCALE);
        state.set_preview_scale(0.05).unwrap();
        assert_eq!(state.preview_scale(), 0.05);
        state.set_preview_scale(1.0).unwrap();
        assert_eq!(state.preview_scale(), 1.0);
        for bad in [0.0, 0.04, 1.01, 2.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                state.set_preview_scale(bad),
                Err(AppError::Invalid(_))
            ));
        }
    }

    #[test]
    fn preview_requests_publish_and_poll_reports_them() {
        let mut state = session();
        state.take_changed();
        // nothing pending: a short wait times out
        assert!(!state.wait_for_event(Duration::from_millis(20)));
        let generation = state.request_preview().unwrap();
        assert!(state.wait_for_event(Duration::from_secs(5)));
        let changed = state.poll();
        assert!(changed.preview);
        assert!(!changed.project);
        // the picture is published under the same generation
        let published = state
            .preview()
            .wait_for(generation, Duration::from_secs(5))
            .unwrap();
        assert_eq!(published.generation, generation);
        assert_eq!(published.time, Ticks::ZERO);
        assert!(published.frame.is_ok());
    }

    #[test]
    fn export_of_an_empty_project_fails_through_the_event_queue() {
        let mut state = session();
        let out = tempdir().unwrap();
        let settings = ExportSettings::new(out.path().join("movie.mp4"));
        // nothing is running yet
        assert!(matches!(state.cancel_export(), Err(AppError::State(_))));
        // the empty project builds a request; the export itself refuses the empty range
        state.start_export(&settings).unwrap();
        assert_eq!(state.export_status().state, ExportState::Running);
        // while the running job has not been collected, a second start is refused
        let error = state.start_export(&settings).unwrap_err();
        assert!(matches!(error, AppError::State(_)));
        assert!(error.to_string().contains("already running"));
        // the worker reports the failure
        assert!(state.wait_for_event(Duration::from_secs(5)));
        assert_eq!(state.export_status().state, ExportState::Failed);
        assert!(
            state
                .export_status()
                .error
                .as_deref()
                .is_some_and(|e| e.starts_with("invalid export request")),
            "{:?}",
            state.export_status().error
        );
        // with the job collected there is nothing to cancel
        assert!(matches!(state.cancel_export(), Err(AppError::State(_))));
        // a settings error never starts a job at all
        let bad = ExportSettings::new(out.path().join("movie.xyz"));
        assert!(matches!(
            state.start_export(&bad),
            Err(AppError::Invalid(_))
        ));
    }

    #[test]
    fn last_error_is_set_by_failures_and_cleared_by_successes() {
        let mut state = session();
        assert!(state.last_error().is_none());
        // a failed action records its message
        let result = state.invoke("save_project", &serde_json::Value::Null);
        assert!(!result.ok);
        assert!(
            state
                .last_error()
                .expect("recorded")
                .contains("save_project_as")
        );
        // the next successful action clears it
        let result = state.invoke("undo", &serde_json::Value::Null);
        assert!(result.ok);
        assert!(state.last_error().is_none());
        // the same failure twice is counted twice, so the window can announce it again
        let before = state.error_count();
        state.invoke("save_project", &serde_json::Value::Null);
        state.invoke("save_project", &serde_json::Value::Null);
        assert_eq!(state.error_count(), before + 2);
    }

    // Importing and probing real media files, playing through a real audio device, and a full
    // crash-recovery replay with damaged journals need FFmpeg or a device; the integration tests
    // and the core store tests cover them, so they are deliberately absent here.
}
