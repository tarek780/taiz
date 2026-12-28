//! Debounced configuration file watcher trigger (`WP-011` §11).
//!
//! File watching is strictly a *trigger* — never a source of truth. Every detected
//! change reloads and validates the complete configuration via [`ConfigManager`],
//! preserving Last Known Good on partial writes or invalid content.
//!
//! *Note*: `notify` is not present in the offline Cargo cache (documented in
//! `DEPENDENCY_REGISTRY.md`). This implementation provides a zero-dependency polling
//! trigger with content-based deduplication, debounce, and atomic-rename tolerance.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::errors::ConfigError;
use crate::reload::ConfigManager;
use crate::source::TomlFileSource;

/// Configuration for [`ConfigFileWatcher`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileWatcherConfig {
    /// Poll interval checking file content changes.
    pub poll_interval: Duration,
    /// Minimum quiet debounce window after a detected change before triggering reload.
    pub debounce_window: Duration,
    /// Allow reload to proceed if only hot-reloadable/staged changes exist.
    pub allow_restart_required: bool,
}

impl Default for FileWatcherConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(100),
            debounce_window: Duration::from_millis(150),
            allow_restart_required: false,
        }
    }
}

/// Handle managing a background debounced configuration file watcher thread.
pub struct ConfigFileWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ConfigFileWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigFileWatcher")
            .field("stopped", &self.stop.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl ConfigFileWatcher {
    /// Spawns a debounced watcher monitoring `path` and reloading `manager` on changes.
    pub fn start(
        path: PathBuf,
        manager: Arc<ConfigManager>,
        cfg: FileWatcherConfig,
    ) -> Result<Self, ConfigError> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let initial_bytes = fs::read(&path).ok();

        let handle = thread::Builder::new()
            .name("taiz-config-watcher".into())
            .spawn(move || {
                let mut last_applied = initial_bytes;
                let mut pending_since: Option<Instant> = None;
                let mut pending_bytes: Option<Vec<u8>> = None;
                let source = TomlFileSource::new(path.clone());

                while !stop_bg.load(Ordering::Acquire) {
                    thread::sleep(cfg.poll_interval);
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(current) = fs::read(&path) else {
                        // Tolerate transient ENOENT during atomic file rename.
                        continue;
                    };
                    if last_applied.as_deref() == Some(current.as_slice()) {
                        pending_since = None;
                        pending_bytes = None;
                        continue;
                    }
                    if pending_bytes.as_deref() != Some(current.as_slice()) {
                        pending_bytes = Some(current);
                        pending_since = Some(Instant::now());
                        continue;
                    }
                    if let Some(since) = pending_since
                        && since.elapsed() >= cfg.debounce_window
                    {
                        let _ =
                            manager.reload_from_source(&source, None, cfg.allow_restart_required);
                        last_applied = pending_bytes.take();
                        pending_since = None;
                    }
                }
            })
            .map_err(|_| ConfigError::WatcherFailed {
                reason: Arc::from("failed to spawn config file watcher thread"),
            })?;

        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }

    /// Signals the watcher thread to stop and joins cleanly.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for ConfigFileWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
