//! Safe L3 persistent disk cache provider (`WP-015` §4).
//!
//! Security & durability guarantees:
//! - Filenames derive exclusively from SHA-256 hex digests (never raw request input).
//! - Atomic temp-file write + `sync_all` + `rename` prevents partial/torn reads.
//! - Versioned binary envelope (`TZCH`, version `1`) with SHA-256 payload checksum
//!   detects corruption and recovers safely by removing corrupt files without failing proxy.
//! - Enforces bounded `max_bytes` and `max_object_bytes` quotas with pluggable [`EvictionStrategy`].
//! - On Unix, creates the cache directory with restrictive `0o700` permissions.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;

use crate::clock::{CacheClock, SystemCacheClock};
use crate::entry::CacheEntry;
use crate::envelope::{decode_envelope, encode_envelope};
use crate::errors::{CacheError, CacheErrorCode};
use crate::eviction::{EvictionPolicy, EvictionStrategy};
use crate::key::CacheKey;
use crate::lookup::CacheLookup;
use crate::store::{CacheProviderHealth, CacheStore, CacheStoreCapabilities, CacheStoreStats};

/// Configuration for [`DiskCacheStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskCacheConfig {
    /// Root directory dedicated to Taiz L3 cache files.
    pub root_dir: PathBuf,
    /// Maximum total bytes stored on disk.
    pub max_bytes: usize,
    /// Maximum single object body size (bytes).
    pub max_object_bytes: usize,
    /// Pluggable eviction policy managing on-disk entries.
    pub eviction_policy: EvictionPolicy,
}

struct DiskState {
    index: HashMap<CacheKey, u64>,
    eviction: Box<dyn EvictionStrategy>,
    bytes_used: usize,
    evictions: u64,
    expirations: u64,
    shutdown: bool,
}

/// Real L3 local persistent cache provider backed by atomic files and checksum verification.
pub struct DiskCacheStore {
    config: DiskCacheConfig,
    clock: Arc<dyn CacheClock>,
    state: Mutex<DiskState>,
    tmp_seq: AtomicU64,
}

impl DiskCacheStore {
    /// Opens or creates the disk cache directory and recovers valid existing entries.
    pub fn open(config: DiskCacheConfig) -> Result<Self, CacheError> {
        Self::open_with_clock(config, Arc::new(SystemCacheClock))
    }

    /// Opens the disk cache store with a custom [`CacheClock`] (for deterministic tests).
    pub fn open_with_clock(
        config: DiskCacheConfig,
        clock: Arc<dyn CacheClock>,
    ) -> Result<Self, CacheError> {
        fs::create_dir_all(&config.root_dir).map_err(|e| {
            CacheError::new(CacheErrorCode::Io, "failed to create disk cache directory")
                .with_source(e)
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o700);
            fs::set_permissions(&config.root_dir, perms).map_err(|e| {
                CacheError::new(
                    CacheErrorCode::Io,
                    "failed to set cache directory permissions",
                )
                .with_source(e)
            })?;
        }

        let mut eviction = config.eviction_policy.build();
        let mut index = HashMap::new();
        let mut bytes_used = 0usize;
        let now = clock.now_unix_secs();

        // Recovery pass: skip/remove corrupt or stale temp files without aborting startup.
        let entries = fs::read_dir(&config.root_dir).map_err(|e| {
            CacheError::new(CacheErrorCode::Io, "failed to scan disk cache directory")
                .with_source(e)
        })?;
        for dir_entry in entries.flatten() {
            let path = dir_entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("tmp") {
                let _ = fs::remove_file(&path);
                continue;
            }
            if path.extension().and_then(|s| s.to_str()) != Some("tzch") {
                continue;
            }
            let Ok(file_len) = dir_entry.metadata().map(|m| m.len()) else {
                continue;
            };
            match read_and_verify_file(&path) {
                Ok((key, entry)) if now < entry.metadata.hard_expiry_unix_secs() => {
                    eviction.on_insert(key.clone(), file_len as usize);
                    index.insert(key, file_len);
                    bytes_used = bytes_used.saturating_add(file_len as usize);
                }
                _ => {
                    let _ = fs::remove_file(&path);
                }
            }
        }

        Ok(Self {
            config,
            clock,
            state: Mutex::new(DiskState {
                index,
                eviction,
                bytes_used,
                evictions: 0,
                expirations: 0,
                shutdown: false,
            }),
            tmp_seq: AtomicU64::new(1),
        })
    }

    fn entry_path(&self, key: &CacheKey) -> PathBuf {
        self.config
            .root_dir
            .join(format!("{}.tzch", key.digest_hex()))
    }

    fn temp_path(&self, key: &CacheKey) -> PathBuf {
        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        self.config
            .root_dir
            .join(format!("{}-{seq}.tmp", key.digest_hex()))
    }
}

impl CacheStore for DiskCacheStore {
    fn name(&self) -> &'static str {
        "disk_l3"
    }

    fn capabilities(&self) -> CacheStoreCapabilities {
        CacheStoreCapabilities {
            persistent: true,
            distributed: false,
            exact_purge: true,
            tag_purge: true,
            namespace_purge: true,
            bounded_bytes: true,
            bounded_entries: false,
            streaming_body: false,
            max_object_bytes: Some(self.config.max_object_bytes),
        }
    }

    fn health(&self) -> CacheProviderHealth {
        if self.state.lock().shutdown {
            CacheProviderHealth::Unavailable
        } else {
            CacheProviderHealth::Healthy
        }
    }

    fn get(&self, key: &CacheKey) -> Result<CacheLookup, CacheError> {
        let now = self.clock.now_unix_secs();
        let mut guard = self.state.lock();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "disk cache store is shut down",
            ));
        }
        if !guard.index.contains_key(key) {
            return Ok(CacheLookup::NotFound);
        }
        let path = self.entry_path(key);
        match read_and_verify_file(&path) {
            Ok((_recovered_key, entry)) => {
                if now >= entry.metadata.hard_expiry_unix_secs() {
                    if let Some(len) = guard.index.remove(key) {
                        guard.bytes_used = guard.bytes_used.saturating_sub(len as usize);
                        guard.eviction.on_remove(key);
                        guard.expirations = guard.expirations.saturating_add(1);
                    }
                    let _ = fs::remove_file(&path);
                    return Ok(CacheLookup::NotFound);
                }
                guard.eviction.on_access(key);
                Ok(CacheLookup::Found(entry))
            }
            Err(_) => {
                // Self-heal corrupt entry and report Corruption so caller may fail open.
                if let Some(len) = guard.index.remove(key) {
                    guard.bytes_used = guard.bytes_used.saturating_sub(len as usize);
                    guard.eviction.on_remove(key);
                }
                let _ = fs::remove_file(&path);
                Err(CacheError::new(
                    CacheErrorCode::Corruption,
                    "disk cache entry failed checksum validation and was removed",
                ))
            }
        }
    }

    fn put(&self, key: CacheKey, entry: CacheEntry) -> Result<(), CacheError> {
        if entry.body.len() > self.config.max_object_bytes {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "disk cache object exceeded max_object_bytes",
            ));
        }
        let encoded = encode_envelope(&key, &entry);
        if encoded.len() > self.config.max_bytes {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "disk cache entry exceeded total disk quota",
            ));
        }

        let mut guard = self.state.lock();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "disk cache store is shut down",
            ));
        }

        if let Some(prev_len) = guard.index.remove(&key) {
            guard.bytes_used = guard.bytes_used.saturating_sub(prev_len as usize);
            guard.eviction.on_remove(&key);
        }

        while guard.bytes_used.saturating_add(encoded.len()) > self.config.max_bytes {
            let Some(victim) = guard.eviction.pop_victim() else {
                break;
            };
            if let Some(len) = guard.index.remove(&victim) {
                guard.bytes_used = guard.bytes_used.saturating_sub(len as usize);
                guard.evictions = guard.evictions.saturating_add(1);
                let _ = fs::remove_file(self.entry_path(&victim));
            }
        }

        let tmp = self.temp_path(&key);
        let dst = self.entry_path(&key);
        {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&tmp)
                .map_err(|e| {
                    CacheError::new(CacheErrorCode::Io, "failed to create temp cache file")
                        .with_source(e)
                })?;
            file.write_all(&encoded).map_err(|e| {
                let _ = fs::remove_file(&tmp);
                CacheError::new(CacheErrorCode::Io, "failed to write temp cache file")
                    .with_source(e)
            })?;
            file.sync_all().map_err(|e| {
                let _ = fs::remove_file(&tmp);
                CacheError::new(CacheErrorCode::Io, "failed to sync temp cache file").with_source(e)
            })?;
        }
        fs::rename(&tmp, &dst).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            CacheError::new(CacheErrorCode::Io, "failed to atomically rename cache file")
                .with_source(e)
        })?;

        let len = encoded.len() as u64;
        guard.eviction.on_insert(key.clone(), encoded.len());
        guard.index.insert(key, len);
        guard.bytes_used = guard.bytes_used.saturating_add(encoded.len());
        Ok(())
    }

    fn delete(&self, key: &CacheKey) -> Result<bool, CacheError> {
        let mut guard = self.state.lock();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "disk cache store is shut down",
            ));
        }
        if let Some(len) = guard.index.remove(key) {
            guard.bytes_used = guard.bytes_used.saturating_sub(len as usize);
            guard.eviction.on_remove(key);
            let _ = fs::remove_file(self.entry_path(key));
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn purge_namespace(&self, namespace: &str) -> Result<u64, CacheError> {
        let mut guard = self.state.lock();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "disk cache store is shut down",
            ));
        }
        let victims: Vec<CacheKey> = guard
            .index
            .keys()
            .filter(|k| k.namespace() == namespace)
            .cloned()
            .collect();
        let mut count = 0u64;
        for key in victims {
            if let Some(len) = guard.index.remove(&key) {
                guard.bytes_used = guard.bytes_used.saturating_sub(len as usize);
                guard.eviction.on_remove(&key);
                let _ = fs::remove_file(self.entry_path(&key));
                count = count.saturating_add(1);
            }
        }
        Ok(count)
    }

    fn purge_tag(&self, namespace: &str, tag: &str) -> Result<u64, CacheError> {
        let mut guard = self.state.lock();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "disk cache store is shut down",
            ));
        }
        let keys: Vec<CacheKey> = guard
            .index
            .keys()
            .filter(|k| k.namespace() == namespace)
            .cloned()
            .collect();
        let mut count = 0u64;
        for key in keys {
            let path = self.entry_path(&key);
            let matches_tag = read_and_verify_file(&path)
                .map(|(_, entry)| entry.metadata.tags.iter().any(|t| t == tag))
                .unwrap_or(false);
            if matches_tag && let Some(len) = guard.index.remove(&key) {
                guard.bytes_used = guard.bytes_used.saturating_sub(len as usize);
                guard.eviction.on_remove(&key);
                let _ = fs::remove_file(&path);
                count = count.saturating_add(1);
            }
        }
        Ok(count)
    }

    fn stats(&self) -> CacheStoreStats {
        let guard = self.state.lock();
        CacheStoreStats {
            entries: guard.index.len(),
            bytes_used: guard.bytes_used,
            evictions: guard.evictions,
            expirations: guard.expirations,
        }
    }

    fn shutdown(&self) -> Result<(), CacheError> {
        let mut guard = self.state.lock();
        guard.shutdown = true;
        Ok(())
    }
}

fn read_and_verify_file(path: &Path) -> Result<(CacheKey, CacheEntry), CacheError> {
    let mut buf = Vec::new();
    File::open(path)
        .and_then(|mut f| f.read_to_end(&mut buf))
        .map_err(|e| {
            CacheError::new(CacheErrorCode::Io, "failed to read disk cache file").with_source(e)
        })?;
    decode_envelope(&buf)
}
