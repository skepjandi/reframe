//! The editor session: the open project, its named actions, previews, exports and jobs, without Qt.
//! The app shows it in a window; the command line and the agent drive the same actions.

pub mod actions;
pub mod audio_engine;
pub mod bundled;
pub mod check;
mod dictation;
pub mod dispatch;
pub mod downloads;
pub mod error;
pub mod events;
pub mod export_job;
pub mod footage;
pub mod import_job;
pub mod library;
pub mod licenses;
pub mod measure;
pub mod media;
pub mod models;
pub mod pins;
pub mod preview;
pub mod props;
pub mod proxy_job;
pub mod recent;
pub mod registries;
pub mod schema;
pub mod selection;
pub mod shortcuts;
pub mod smart;
pub mod smart_job;
pub mod snapshots;
pub mod state;
pub mod templates;
pub mod text;
pub mod transcribe;
pub mod turns;
pub mod voiceover;
pub mod waveform;
