//! The one QObject QML talks to. It forwards every call to `EditorState` (Qt-free, tested on its
//! own) and publishes the JSON snapshots as properties; no project logic lives here.
//!
//! * Properties are JSON strings (`project`, `timeline`, `teleprompter`, `inspector`, `assets`,
//!   `history`, `registries`, `exportStatus`, `recent`, `playhead`, `selection`, `zoom`), the
//!   legacy `snapshot`, the last error `message`, `previewUrl` and `playing`. After its first
//!   full copy `timeline` is a delta (see `EditorState::timeline_delta`).
//! * `invoke(action, argsJson)` runs any action by name and returns `{ok, error, created, data}`
//!   as JSON; a few hot paths also have their own invokables (`undo`, `redo`, `play`, `pause`,
//!   `togglePlay`, `seek`).
//! * Worker threads (preview, media, export) wake the object through its notifier; a 16 ms ticker
//!   runs only while playing and reads the audio clock.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, snapshot)]
        #[qproperty(QString, message)]
        #[qproperty(QString, project)]
        #[qproperty(QString, teleprompter)]
        #[qproperty(QString, timeline)]
        #[qproperty(QString, inspector)]
        #[qproperty(QString, assets)]
        #[qproperty(QString, history)]
        #[qproperty(QString, registries)]
        #[qproperty(QString, proxy_status, cxx_name = "proxyStatus")]
        #[qproperty(QString, import_status, cxx_name = "importStatus")]
        #[qproperty(QString, transcribe_status, cxx_name = "transcribeStatus")]
        #[qproperty(QString, smart_status, cxx_name = "smartStatus")]
        #[qproperty(bool, recording)]
        #[qproperty(bool, sandboxed)]
        #[qproperty(bool, native_dialogs, cxx_name = "nativeDialogs")]
        #[qproperty(QString, recent)]
        #[qproperty(QString, export_status, cxx_name = "exportStatus")]
        #[qproperty(QString, shortcuts)]
        #[qproperty(QString, preview_url, cxx_name = "previewUrl")]
        #[qproperty(bool, playing)]
        #[qproperty(QString, playhead)]
        #[qproperty(QString, selection)]
        #[qproperty(QString, zoom)]
        #[qproperty(QString, chat)]
        #[qproperty(QString, agent_status, cxx_name = "agentStatus")]
        #[qproperty(QString, agent_settings, cxx_name = "agentSettings")]
        #[qproperty(QString, making)]
        #[qproperty(QString, models)]
        #[qproperty(QString, check)]
        #[qproperty(QString, dictation)]
        type Editor = super::EditorRust;

        /// Runs the action `action` with a JSON object of arguments; returns the JSON result.
        #[qinvokable]
        fn invoke(self: Pin<&mut Self>, action: &QString, args: &QString) -> QString;

        /// Handles worker events and the audio clock, then republishes what changed.
        #[qinvokable]
        fn poll(self: Pin<&mut Self>);

        /// Runs an action of the assistant (`reframe_assistant::ACTIONS`): `{ok, result}` or
        /// `{ok, error}`.
        #[qinvokable]
        fn agent(self: Pin<&mut Self>, action: &QString, args: &QString) -> QString;

        /// Republishes every snapshot.
        #[qinvokable]
        fn refresh(self: Pin<&mut Self>);

        #[qinvokable]
        fn undo(self: Pin<&mut Self>);

        #[qinvokable]
        fn redo(self: Pin<&mut Self>);

        #[qinvokable]
        fn play(self: Pin<&mut Self>);

        #[qinvokable]
        fn pause(self: Pin<&mut Self>);

        #[qinvokable]
        #[cxx_name = "togglePlay"]
        fn toggle_play(self: Pin<&mut Self>);

        /// Moves the playhead to `time` ticks.
        #[qinvokable]
        fn seek(self: Pin<&mut Self>, time: i64);

        /// What the app was started with: `{project, files}`, from its arguments without the program.
        #[qinvokable]
        #[cxx_name = "openedWith"]
        fn opened_with(self: &Self, arguments: &QStringList) -> QString;

        /// A folder in `parent` for the open project that nothing uses yet.
        #[qinvokable]
        #[cxx_name = "freeFolder"]
        fn free_folder(self: &Self, parent: &QString) -> QString;

        /// Where the recent-projects list is kept (the app's config directory).
        #[qinvokable]
        #[cxx_name = "setConfigDir"]
        fn set_config_dir(self: Pin<&mut Self>, dir: &QString);

        /// Starts a scratch project (kept for the first shell skeleton).
        #[qinvokable]
        #[cxx_name = "newProject"]
        fn new_project(
            self: Pin<&mut Self>,
            name: &QString,
            width: i32,
            height: i32,
            fps_num: i32,
            fps_den: i32,
        );

        /// Whether this platform has a native picker for `kind` (`"photos"` or `"files"`).
        #[qinvokable]
        #[cxx_name = "hasMediaPicker"]
        fn has_media_picker(self: &Self, kind: &QString) -> bool;

        /// Opens the native picker for `kind`. Returns `false` when there is none (the shell then
        /// uses the file dialog); otherwise `mediaPicked` fires once the user is done.
        #[qinvokable]
        #[cxx_name = "pickMedia"]
        fn pick_media(self: Pin<&mut Self>, kind: &QString) -> bool;

        /// The native picker finished: `paths` is a JSON array of readable local files (empty when
        /// cancelled) and `failed` counts chosen items that could not be loaded.
        #[qsignal]
        #[cxx_name = "mediaPicked"]
        fn media_picked(self: Pin<&mut Editor>, paths: &QString, failed: i32);

        /// Shows the system's share sheet for the last export. `false` when there is none.
        #[qinvokable]
        #[cxx_name = "shareExport"]
        fn share_export(self: &Self) -> bool;

        /// Puts the last export where the user finds it: Photos on iOS, the shared folders on Android. When it
        /// returns `true`, `exportKept` fires once that is done.
        #[qinvokable]
        #[cxx_name = "keepExport"]
        fn keep_export(self: Pin<&mut Self>) -> bool;

        /// `place` is the folder of the device, empty when it has no name the user knows; `failed` counts
        /// the files that could not be kept.
        #[qsignal]
        #[cxx_name = "exportKept"]
        fn export_kept(self: Pin<&mut Editor>, place: &QString, failed: i32);

        /// Another app shared `count` files. `pickMedia("shared")` fetches them.
        #[qsignal]
        #[cxx_name = "mediaShared"]
        fn media_shared(self: Pin<&mut Editor>, count: i32);
    }

    impl cxx_qt::Threading for Editor {}
    impl cxx_qt::Initialize for Editor {}
}

use core::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};
use reframe_assistant::Assistant;
use reframe_assistant::secrets::{SecretStore, SessionStore, System};
use reframe_core::{FrameRate, Ticks};

use crate::background::{self, Background, Running, Stop};
use crate::device;
use crate::media_picker::{self, PickerKind};
use crate::providers;
use crate::share;
use reframe_session::state::{Changed, EditorState};

/// How often the playhead is read while playing (about 60 Hz).
const TICK: Duration = Duration::from_millis(16);

const EMPTY_CHAT: &str = r#"{"reset":true,"count":0,"items":[]}"#;

pub struct EditorRust {
    state: EditorState,
    snapshot: QString,
    message: QString,
    /// `EditorState::error_count` when `message` was last published.
    announced_errors: u64,
    project: QString,
    timeline: QString,
    inspector: QString,
    teleprompter: QString,
    assets: QString,
    history: QString,
    registries: QString,
    export_status: QString,
    proxy_status: QString,
    import_status: QString,
    transcribe_status: QString,
    smart_status: QString,
    recording: bool,
    /// A save dialog opens one file and nothing beside it.
    sandboxed: bool,
    native_dialogs: bool,
    recent: QString,
    shortcuts: QString,
    preview_url: QString,
    playing: bool,
    playhead: QString,
    selection: QString,
    zoom: QString,
    models: QString,
    check: QString,
    dictation: QString,
    assistant: Assistant,
    /// Asks the phone to let work go on when the user leaves the app.
    background: Background<background::System>,
    chat: QString,
    agent_status: QString,
    agent_settings: QString,
    making: QString,
    /// Tells the ticker thread whether to wake the GUI thread.
    ticking: Arc<AtomicBool>,
}

impl Default for EditorRust {
    fn default() -> Self {
        let mut state = EditorState::new();
        // Replaced in `initialize`, which has the thread to wake.
        let assistant = Assistant::new(Arc::new(SessionStore::default()), Arc::new(|| {}));
        EditorRust {
            snapshot: QString::from(&state.snapshot_json()),
            message: QString::default(),
            announced_errors: 0,
            project: QString::from(&state.project_json()),
            timeline: QString::from(&state.timeline_delta()),
            inspector: QString::from(&state.inspector_json()),
            teleprompter: QString::from(&state.teleprompter_live_json()),
            assets: QString::from(&state.assets_json()),
            history: QString::from(&state.history_json()),
            registries: QString::from(state.registries_json()),
            export_status: QString::from(&state.export_json()),
            proxy_status: QString::from(&state.proxy_json()),
            import_status: QString::from(&state.import_json()),
            transcribe_status: QString::from(&state.transcribe_json()),
            smart_status: QString::from(&state.smart_json()),
            recording: false,
            sandboxed: reframe_access::is_sandboxed(),
            native_dialogs: crate::portal::has_native_dialogs(),
            recent: QString::from(&state.recent_json()),
            shortcuts: QString::from(&state.shortcuts_json()),
            preview_url: QString::default(),
            playing: false,
            playhead: QString::from(&state.playhead_json()),
            selection: QString::from(&state.selection_json()),
            zoom: QString::from(&state.zoom_json()),
            chat: QString::from(EMPTY_CHAT),
            agent_status: QString::from(&assistant.status_json(&state)),
            agent_settings: QString::from(&assistant.settings_json()),
            making: QString::from(&assistant.making_json()),
            models: QString::from(&state.models_json()),
            check: QString::from(&state.check_json()),
            dictation: QString::from(&state.dictation_json()),
            assistant,
            background: Background::new(background::System),
            ticking: Arc::new(AtomicBool::new(false)),
            state,
        }
    }
}

impl cxx_qt::Initialize for qobject::Editor {
    fn initialize(mut self: Pin<&mut Self>) {
        let notify = self.qt_thread();
        {
            let state = &mut self.as_mut().rust_mut().state;
            state.set_notifier(Some(Arc::new(move || {
                let _ = notify.queue(|editor| editor.poll());
            })));
            state.set_transport(Arc::new(reframe_assistant::Web));
            providers::set_active_hub(Some(state.provider_hub()));
        }
        let config = std::env::var_os("REFRAME_CONFIG_DIR").map(std::path::PathBuf::from);
        // A run with its own settings folder, a test for example, leaves the user's keys alone.
        let secrets: Arc<dyn SecretStore> = match config {
            Some(_) => Arc::new(SessionStore::default()),
            None => Arc::new(System::default()),
        };
        let wake = self.qt_thread();
        self.as_mut().rust_mut().assistant = Assistant::new(
            secrets,
            Arc::new(move || {
                let _ = wake.queue(|editor| editor.poll());
            }),
        );
        let stopped = self.qt_thread();
        background::on_stop(move || {
            let _ = stopped.queue(|editor| editor.poll());
        });
        let shared = self.qt_thread();
        media_picker::on_shared(move |count| {
            let _ = shared.queue(move |editor| editor.media_shared(count));
        });
        let changed = self.qt_thread();
        device::watch(move || {
            let _ = changed.queue(|editor| editor.poll());
        });
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if config.is_none()
            && let Some(home) = std::env::home_dir()
        {
            let skills = home.join(".agents/skills");
            self.as_mut().rust_mut().assistant.set_shared_skills(skills);
        }
        if let Some(dir) = config {
            self.as_mut().use_config_dir(Some(dir));
        }
        let ticking = Arc::clone(&self.rust().ticking);
        let tick = self.qt_thread();
        // The ticker ends when the object is destroyed (`queue` then fails).
        let _ = std::thread::Builder::new()
            .name("reframe-tick".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(TICK);
                    if ticking.load(Ordering::Relaxed)
                        && tick.queue(|editor| editor.poll()).is_err()
                    {
                        break;
                    }
                }
            });
        self.refresh();
    }
}

impl qobject::Editor {
    /// Publishes the snapshots named in `changed`, plus the playback fields and the error.
    fn publish(mut self: Pin<&mut Self>, changed: Changed) {
        if changed.project {
            let json = self.rust().state.project_json();
            self.as_mut().set_project(QString::from(&json));
            let legacy = self.rust().state.snapshot_json();
            self.as_mut().set_snapshot(QString::from(&legacy));
            let recent = self.rust().state.recent_json();
            self.as_mut().set_recent(QString::from(&recent));
        }
        if changed.shortcuts {
            let json = self.rust().state.shortcuts_json();
            self.as_mut().set_shortcuts(QString::from(&json));
        }
        if changed.timeline {
            let delta = self.as_mut().rust_mut().state.timeline_delta();
            self.as_mut().set_timeline(QString::from(&delta));
        }
        if changed.teleprompter || changed.timeline {
            let json = self.rust().state.teleprompter_live_json();
            self.as_mut().set_teleprompter(QString::from(&json));
        }
        if changed.inspector {
            let json = QString::from(&self.rust().state.inspector_json());
            if json != self.rust().inspector {
                self.as_mut().set_inspector(json);
            }
        }
        if changed.assets {
            let json = QString::from(&self.rust().state.assets_json());
            if json != self.rust().assets {
                self.as_mut().set_assets(json);
            }
        }
        if changed.history {
            let json = self.rust().state.history_json();
            self.as_mut().set_history(QString::from(&json));
        }
        if changed.export {
            let json = self.rust().state.export_json();
            self.as_mut().set_export_status(QString::from(&json));
        }
        if changed.proxy {
            let json = self.rust().state.proxy_json();
            self.as_mut().set_proxy_status(QString::from(&json));
        }
        if changed.import {
            let json = self.rust().state.import_json();
            self.as_mut().set_import_status(QString::from(&json));
        }
        if changed.transcribe {
            let json = self.rust().state.transcribe_json();
            self.as_mut().set_transcribe_status(QString::from(&json));
        }
        if changed.smart {
            let json = self.rust().state.smart_json();
            self.as_mut().set_smart_status(QString::from(&json));
        }
        if changed.models {
            let json = self.rust().state.models_json();
            self.as_mut().set_models(QString::from(&json));
        }
        if changed.check {
            let json = self.rust().state.check_json();
            self.as_mut().set_check(QString::from(&json));
        }
        if changed.dictation {
            let json = self.rust().state.dictation_json();
            self.as_mut().set_dictation(QString::from(&json));
        }
        if changed.preview
            && let Some(frame) = self.rust().state.preview().latest()
        {
            // The part of a still that the picture shows goes with its address, so that it is put
            // where it belongs once it is there.
            let part = frame.window.map(|part| {
                let (width, height) = (f64::from(part.width), f64::from(part.height));
                let size = (width / part.scale, height / part.scale);
                format!("?part={},{},{},{}", part.x, part.y, size.0, size.1)
            });
            self.as_mut().set_preview_url(QString::from(&format!(
                "image://frames/{}{}",
                frame.generation,
                part.unwrap_or_default()
            )));
        }
        let (playing, error, recording, errors) = {
            let state = &self.rust().state;
            (
                state.is_playing(),
                state.last_error().unwrap_or_default().to_owned(),
                state.is_recording(),
                state.error_count(),
            )
        };
        if changed.playhead {
            let json = QString::from(&self.rust().state.playhead_json());
            self.as_mut().set_playhead(json);
        }
        if changed.selection {
            let json = QString::from(&self.rust().state.selection_json());
            self.as_mut().set_selection(json);
        }
        if changed.zoom {
            let json = QString::from(&self.rust().state.zoom_json());
            self.as_mut().set_zoom(json);
        }
        // a recording is collected, and the teleprompter scrolled, on the tick that follows the playhead
        let prompting = self.rust().state.prompter_playing();
        let dictating = self.rust().state.is_dictating();
        let writing = self.rust().assistant.is_working();
        self.as_mut().publish_assistant(
            changed.selection || changed.history || (changed.playhead && !playing),
        );
        self.rust().ticking.store(
            playing || recording || prompting || dictating || writing,
            Ordering::Relaxed,
        );
        self.as_mut().set_playing(playing);
        self.as_mut().set_recording(recording);
        // the same text twice in a row does not change the property, so clear it first
        if errors != self.rust().announced_errors {
            self.as_mut().rust_mut().announced_errors = errors;
            self.as_mut().set_message(QString::default());
        }
        self.as_mut().set_message(QString::from(&error));
    }

    fn run_state<R>(mut self: Pin<&mut Self>, f: impl FnOnce(&mut EditorState) -> R) -> R {
        let mut rust = self.as_mut().rust_mut();
        let EditorRust {
            state,
            assistant,
            background,
            ..
        } = &mut *rust;
        let result = f(state);
        assistant.poll(state);
        state.set_strain(device::strain());
        if device::take_memory_low() {
            providers::release_memory();
            assistant.release_memory();
        }
        let stop = background::take_stop();
        if let Some(stop) = stop {
            // Nothing to stop is fine: it ended in the same moment.
            let _ = assistant.act(state, "stop", &serde_json::json!({}));
            let _ = state.cancel_export();
            if stop == Stop::System {
                background.paused();
            }
        }
        let changed = state.poll();
        // How many steps the agent has is not known.
        let agent = assistant.is_working().then_some((0, 0));
        let export = state.export_status();
        let now = Running::new(export, agent, assistant.wants_attention());
        background.update(now, export.state);
        self.publish(changed);
        result
    }

    fn run_simple(
        self: Pin<&mut Self>,
        f: impl FnOnce(&mut EditorState) -> reframe_session::error::Result<()>,
    ) {
        self.run_state(|state| {
            let result = f(state);
            state.set_error(result.err().map(|e| e.to_string()));
        });
    }

    pub fn invoke(self: Pin<&mut Self>, action: &QString, args: &QString) -> QString {
        let (action, args) = (action.to_string(), args.to_string());
        let result = self.run_state(|state| state.invoke_json(&action, &args));
        QString::from(&result)
    }

    pub fn poll(self: Pin<&mut Self>) {
        self.run_state(|_| ());
    }

    pub fn agent(mut self: Pin<&mut Self>, action: &QString, args: &QString) -> QString {
        let args = serde_json::from_str(&args.to_string()).unwrap_or_default();
        let result = {
            let mut rust = self.as_mut().rust_mut();
            let EditorRust {
                state, assistant, ..
            } = &mut *rust;
            assistant.act(state, &action.to_string(), &args)
        };
        self.poll();
        let answer = match result {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }),
            Err(error) => serde_json::json!({ "ok": false, "error": error }),
        };
        QString::from(&answer.to_string())
    }

    fn use_config_dir(mut self: Pin<&mut Self>, dir: Option<std::path::PathBuf>) {
        let mut rust = self.as_mut().rust_mut();
        if let Some(dir) = &dir {
            rust.assistant.set_folder(dir);
        }
        rust.state.set_config_dir(dir);
    }

    /// The chat grows by changes; its state follows the selection too.
    fn publish_assistant(mut self: Pin<&mut Self>, looks_elsewhere: bool) {
        if let Some(delta) = self.as_mut().rust_mut().assistant.chat_json() {
            self.as_mut().set_chat(QString::from(&delta));
        }
        if self.as_mut().rust_mut().assistant.settings_changed() {
            let json = self.rust().assistant.settings_json();
            self.as_mut().set_agent_settings(QString::from(&json));
        }
        if self.as_mut().rust_mut().assistant.making_changed() {
            let json = self.rust().assistant.making_json();
            self.as_mut().set_making(QString::from(&json));
        }
        if self.as_mut().rust_mut().assistant.status_changed() || looks_elsewhere {
            let rust = self.rust();
            let json = rust.assistant.status_json(&rust.state);
            self.as_mut().set_agent_status(QString::from(&json));
        }
    }

    pub fn refresh(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().assistant.start_over();
        self.as_mut().rust_mut().state.poll();
        self.as_mut().rust_mut().state.forget_timeline_base();
        let registries = QString::from(self.rust().state.registries_json());
        self.as_mut().set_registries(registries);
        self.publish(all_changed());
    }

    pub fn undo(self: Pin<&mut Self>) {
        self.run_simple(|s| s.undo().map(|_| ()));
    }

    pub fn redo(self: Pin<&mut Self>) {
        self.run_simple(|s| s.redo().map(|_| ()));
    }

    pub fn play(self: Pin<&mut Self>) {
        self.run_simple(EditorState::play);
    }

    pub fn pause(self: Pin<&mut Self>) {
        self.run_simple(|s| {
            s.pause();
            Ok(())
        });
    }

    pub fn toggle_play(self: Pin<&mut Self>) {
        self.run_simple(EditorState::toggle_play);
    }

    pub fn seek(self: Pin<&mut Self>, time: i64) {
        self.run_simple(|s| s.seek(Ticks(time)));
    }

    pub fn set_config_dir(mut self: Pin<&mut Self>, dir: &QString) {
        let dir = dir.to_string();
        let dir = (!dir.is_empty()).then(|| reframe_session::dispatch::path_from_url(&dir));
        self.as_mut().use_config_dir(dir);
        self.poll();
    }

    pub fn new_project(
        self: Pin<&mut Self>,
        name: &QString,
        width: i32,
        height: i32,
        fps_num: i32,
        fps_den: i32,
    ) {
        let name = name.to_string();
        let numbers = [width, height, fps_num, fps_den].map(|n| u32::try_from(n).unwrap_or(0));
        self.run_simple(|state| {
            let [w, h, num, den] = numbers;
            let rate = FrameRate::new(num, den)?;
            state.new_project(&name, w, h, rate, None, false)
        });
    }

    pub fn opened_with(&self, arguments: &QStringList) -> QString {
        let arguments: Vec<String> = arguments.iter().map(ToString::to_string).collect();
        let folder = std::env::current_dir().unwrap_or_default();
        let opened = reframe_session::opened::opened_with(&arguments, &folder);
        QString::from(&serde_json::to_string(&opened).unwrap_or_default())
    }

    pub fn free_folder(&self, parent: &QString) -> QString {
        let parent = reframe_session::dispatch::path_from_url(&parent.to_string());
        let name = &self.rust().state.project().name;
        let folder = reframe_session::library::free_folder(&parent, name);
        QString::from(&*folder.to_string_lossy())
    }

    pub fn has_media_picker(&self, kind: &QString) -> bool {
        PickerKind::from_name(&kind.to_string()).is_some_and(PickerKind::is_native)
    }

    fn exported_files(&self) -> Vec<std::path::PathBuf> {
        let output = self.rust().state.export_status().output.as_deref();
        output.map_or_else(Vec::new, |output| share::files_of(output.as_ref()))
    }

    pub fn share_export(&self) -> bool {
        share::share(&self.exported_files())
    }

    pub fn keep_export(self: Pin<&mut Self>) -> bool {
        let notify = self.qt_thread();
        share::keep(&self.exported_files(), move |kept| {
            let _ = notify.queue(move |editor| {
                editor.export_kept(&QString::from(&kept.place), kept.failed);
            });
        })
    }

    pub fn pick_media(self: Pin<&mut Self>, kind: &QString) -> bool {
        let Some(kind) = PickerKind::from_name(&kind.to_string()) else {
            return false;
        };
        let notify = self.qt_thread();
        media_picker::start(kind, move |picked| {
            let paths = serde_json::to_string(&picked.paths).unwrap_or_else(|_| "[]".to_owned());
            let _ = notify.queue(move |editor| {
                editor.media_picked(&QString::from(&paths), picked.failed);
            });
        })
    }
}

fn all_changed() -> Changed {
    Changed {
        project: true,
        timeline: true,
        inspector: true,
        assets: true,
        history: true,
        preview: true,
        export: true,
        playhead: true,
        shortcuts: true,
        proxy: true,
        import: true,
        transcribe: true,
        smart: true,
        recording: true,
        teleprompter: true,
        selection: true,
        zoom: true,
        models: true,
        check: true,
        dictation: true,
    }
}
