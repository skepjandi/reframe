//! Proxy generation: `reframe_media::generate_proxy` on a worker thread, with
//! progress and cancel, one asset at a time. The proxies land exactly where the
//! renderer looks for them (`reframe_render::proxy_path`), so the preview and
//! export pick them up through `RenderOptions::use_proxies`.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use reframe_core::Id;
use reframe_media::{CancelToken, Progress, generate_proxy, probe};
use reframe_render::proxy_path;

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};

/// Progress events are throttled to this (the last one always is).
const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// A running (or finished, not yet collected) proxy pass.
pub struct ProxyJob {
    handle: Option<JoinHandle<()>>,
    cancel: CancelToken,
}

impl ProxyJob {
    /// Generates a proxy for every `(asset, source)` pair into
    /// `root/cache/proxies` at `scale`. Finished (or failed, or
    /// cancelled) reports through [`Event::ProxyFinished`].
    pub fn start(
        root: PathBuf,
        assets: Vec<(Id, PathBuf)>,
        scale: f64,
        sink: EventSink,
    ) -> Result<ProxyJob> {
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("reframe-proxies".into())
            .spawn(move || {
                let result = run(&root, &assets, scale, &token, &sink);
                sink.send(Event::ProxyFinished { result });
            })
            .map_err(|e| AppError::state(format!("could not start proxy generation: {e}")))?;
        Ok(ProxyJob {
            handle: Some(handle),
            cancel,
        })
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for ProxyJob {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run(
    root: &Path,
    assets: &[(Id, PathBuf)],
    scale: f64,
    token: &CancelToken,
    sink: &EventSink,
) -> std::result::Result<usize, String> {
    let mut done_assets = 0;
    for (asset, source) in assets {
        if token.is_cancelled() {
            return Err("cancelled".to_owned());
        }
        let video = probe(source).map_err(|e| e.to_string())?.video;
        // A proxy has no transparency: the preview would show black instead.
        if video.as_ref().is_some_and(|video| video.has_alpha) {
            continue;
        }
        let converted = video.is_some_and(|video| video.colour.needs_conversion());
        let out = proxy_path(root, *asset, converted);
        if let Some(parent) = out.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return Err(format!("{}: {e}", out.display()));
        }
        let mut last = std::time::Instant::now();
        let report = |p: Progress| {
            if last.elapsed() >= PROGRESS_INTERVAL {
                last = std::time::Instant::now();
                sink.send(Event::ProxyProgress {
                    asset: asset.0,
                    done: p.done,
                    total: p.total.unwrap_or(0),
                });
            }
        };
        generate_proxy(source, &out, scale, token, report).map_err(|e| e.to_string())?;
        sink.send(Event::ProxyProgress {
            asset: asset.0,
            done: 1,
            total: 1,
        });
        done_assets += 1;
    }
    Ok(done_assets)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyState {
    Idle,
    Running,
    Finished,
    Failed,
    Cancelled,
}

impl ProxyState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProxyStatus {
    pub state: ProxyState,
    pub asset: Option<u64>,
    pub done: u64,
    pub total: u64,
    pub count: usize,
    pub total_assets: usize,
    pub use_proxies: bool,
    pub error: Option<String>,
}

impl ProxyStatus {
    pub fn idle() -> Self {
        Self {
            state: ProxyState::Idle,
            asset: None,
            done: 0,
            total: 0,
            count: 0,
            total_assets: 0,
            use_proxies: false,
            error: None,
        }
    }

    pub fn fraction(&self) -> f64 {
        match self.state {
            ProxyState::Finished => 1.0,
            _ if self.total == 0 => 0.0,
            _ => (self.done as f64 / self.total as f64).clamp(0.0, 1.0),
        }
    }
}
