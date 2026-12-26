//! Model-backed editor features: where the model store lives, the typed
//! "install the model" refusal when a model is absent, and the `CutoutResolver`
//! built from the `neural` U²-Net-P matte.
//!
//! Models come into the models directory by a download the user agreed to
//! ([`crate::downloads`]) or by hand (SHA-256 pinned in `crates/neural/models.toml`;
//! `scripts/fetch-models.sh` fetches them for development). Every action that needs one checks the
//! store first and refuses with a readable message instead of failing mid-render.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use reframe_core::Project;
use reframe_neural::error::NeuralError;
use reframe_neural::matte::{Matte, TemporalSmoother, U2NetpMatte};
use reframe_neural::models::{Manifest, ModelStatus, ModelStore};
use reframe_render::CutoutResolver;

use crate::error::{AppError, Result};
use crate::state::EditorState;

/// The cutout model's id in `crates/neural/models.toml`.
pub const CUTOUT_MODEL: &str = "u2netp";
/// The transcription model's id.
pub const TRANSCRIBE_MODEL: &str = "whisper-tiny-q5_1";
/// Hears better and takes longer. Used instead of [`TRANSCRIBE_MODEL`] when it is installed.
pub const BETTER_TRANSCRIBE_MODEL: &str = "whisper-base-q5_1";
/// The voice-activity model gating the transcriber.
pub const VAD_MODEL: &str = "silero-vad-ggml";

/// The set that speaks.
pub const SPEAK_SET: &str = "kokoro";
/// The set that makes pictures.
pub const PAINT_SET: &str = "flux-2-klein";

/// Finds faces and how open their eyes are.
pub const FACE_MODEL: &str = "face-landmarker";

pub(crate) fn no_models_folder() -> AppError {
    AppError::state(
        "no folder for on-device models is known; start with --models, or name the settings folder of the app in REFRAME_CONFIG_DIR",
    )
}

impl EditorState {
    /// Where the user's installed models live: `<config dir>/models` unless
    /// [`EditorState::set_models_dir`] named a folder. Nothing here ever reaches the network; the
    /// store only reads files.
    pub fn models_dir(&self) -> Result<PathBuf> {
        self.models_dir
            .clone()
            .or_else(|| Some(self.config_dir.as_ref()?.join("models")))
            .ok_or_else(no_models_folder)
    }

    pub fn set_models_dir(&mut self, dir: PathBuf) {
        self.models_dir = Some(dir);
        self.use_speech_engine();
        self.changed.models = true;
    }

    /// The model store over the configured models directory.
    pub fn model_store(&self) -> Result<ModelStore> {
        let dir = self.models_dir()?;
        ModelStore::open(&dir).map_err(|e| AppError::state(e.to_string()))
    }

    /// The cutout resolver from the installed model, or the typed refusal. See
    /// [`U2NetCutout::open`] for `smooth`.
    pub(crate) fn installed_cutout(&self, smooth: bool) -> Result<Arc<dyn CutoutResolver>> {
        if !self.model_installed(CUTOUT_MODEL)? {
            return Err(model_missing(CUTOUT_MODEL, &self.models_dir()?));
        }
        cutout_resolver(&self.model_store()?, smooth)
    }

    /// What cuts out people in `project`, for a renderer outside of the session. `None` when it has
    /// no cutout, or the model is not installed.
    pub fn cutout_for(&self, project: &Project) -> Option<Arc<dyn CutoutResolver>> {
        if !crate::state::uses_cutout(&project.timeline) {
            return None;
        }
        let known = self.cutout.clone();
        known.or_else(|| self.installed_cutout(false).ok())
    }

    /// A fresh resolver per export: smoothing starts at its first frame.
    pub(crate) fn export_cutout(&self) -> Result<Arc<dyn CutoutResolver>> {
        self.installed_cutout(true)
    }

    /// True when `id` is installed (size checked; hash verification stays the
    /// installer's job).
    pub fn model_installed(&self, id: &str) -> Result<bool> {
        let store = self.model_store()?;
        let status = store
            .status(id)
            .map_err(|e| AppError::state(e.to_string()))?;
        Ok(matches!(status, ModelStatus::Installed))
    }
}

/// The refusal every model-backed action returns when the model file is absent:
/// typed, and it says what to do. Never a mid-analysis crash.
pub fn model_missing(id: &str, dir: &std::path::Path) -> AppError {
    let file = Manifest::builtin()
        .ok()
        .and_then(|manifest| manifest.get(id).map(|entry| entry.file.clone()))
        .unwrap_or_else(|| id.to_owned());
    AppError::ModelMissing {
        model: id.to_owned(),
        file,
        directory: dir.display().to_string(),
    }
}

/// The renderer's cutout resolver over the U²-Net-P matte: one loaded model, one
/// temporal smoother per clip so consecutive frames do not flicker at the edges.
pub struct U2NetCutout {
    matte: U2NetpMatte,
    /// `None` for the player: a still, scrubbed-to picture must not carry the last one's edges.
    smoothers: Option<Mutex<BTreeMap<u64, TemporalSmoother>>>,
}

impl U2NetCutout {
    /// Loads the installed `u2netp` model. Fails with the typed
    /// [`NeuralError::NotInstalled`] when the store does not have it.
    ///
    /// `smooth` blends each matte with the previous frame's, which needs frames in order: an
    /// export asks for it, the player does not.
    pub fn open(store: &ModelStore, smooth: bool) -> std::result::Result<U2NetCutout, NeuralError> {
        Ok(U2NetCutout {
            matte: U2NetpMatte::load(store.path(CUTOUT_MODEL)?)?,
            smoothers: smooth.then(Mutex::default),
        })
    }
}

impl CutoutResolver for U2NetCutout {
    fn matte(
        &self,
        clip: u64,
        frame: &reframe_frame::Frame,
    ) -> reframe_render::Result<reframe_neural::matte::Alpha> {
        let alpha = self
            .matte
            .matte(frame)
            .map_err(|e| reframe_render::RenderError::InvalidOptions(e.to_string()))?;
        let smoothed = match &self.smoothers {
            None => alpha,
            Some(smoothers) => {
                let mut smoothers = smoothers.lock().unwrap_or_else(|e| e.into_inner());
                let smoother = TemporalSmoother::new(0.6).map_err(invalid_options)?;
                smoothers
                    .entry(clip)
                    .or_insert(smoother)
                    .smooth(&alpha)
                    .map_err(invalid_options)?
            }
        };
        reframe_neural::matte::refine(&smoothed, 48, 200).map_err(invalid_options)
    }
}

fn invalid_options(error: NeuralError) -> reframe_render::RenderError {
    reframe_render::RenderError::InvalidOptions(error.to_string())
}

/// Loads the cutout resolver from the installed model, or the typed refusal.
pub fn cutout_resolver(store: &ModelStore, smooth: bool) -> Result<Arc<dyn CutoutResolver>> {
    let resolver = U2NetCutout::open(store, smooth).map_err(|e| AppError::state(e.to_string()))?;
    Ok(Arc::new(resolver) as Arc<dyn CutoutResolver>)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn a_folder_named_after_the_start_publishes_the_models() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = EditorState::with_audio(crate::audio_engine::silent_factory());
        state.take_changed();
        state.set_config_dir(Some(dir.path().to_owned()));
        assert!(state.take_changed().models);
        assert!(state.models_json().contains(TRANSCRIBE_MODEL));
        state.set_models_dir(dir.path().join("elsewhere"));
        assert!(state.take_changed().models);
    }

    #[test]
    fn a_missing_model_is_a_typed_readable_refusal() {
        let dir = TempDir::new().expect("tempdir");
        let store = ModelStore::open(dir.path().join("models")).expect("store");
        let error = match U2NetCutout::open(&store, false) {
            Err(error) => error,
            Ok(_) => panic!("model absent"),
        };
        assert!(matches!(error, NeuralError::NotInstalled(id) if id == "u2netp"));

        let missing = model_missing(CUTOUT_MODEL, &dir.path().join("models"));
        assert!(
            matches!(missing, AppError::ModelMissing { model, file, .. } if model == CUTOUT_MODEL && file == "u2netp.onnx")
        );
    }
}
