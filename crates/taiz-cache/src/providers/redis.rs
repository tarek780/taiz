//! Real external Redis L2 distributed cache provider (`WP-015` §3, feature = `"redis"`).
//!
//! Uses the official `redis` crate with bounded connection/read/write timeouts,
//! namespace/version key prefixing, real Redis TTL (`SET EX`), SHA-256 `TZCH` envelope
//! integrity verification, and strict credential redaction in errors/logs.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use redis::{Client, Commands, Connection};

use crate::clock::{CacheClock, SystemCacheClock};
use crate::entry::CacheEntry;
use crate::envelope::{decode_envelope, encode_envelope};
use crate::errors::{CacheError, CacheErrorCode};
use crate::key::CacheKey;
use crate::lookup::CacheLookup;
use crate::store::{CacheProviderHealth, CacheStore, CacheStoreCapabilities};

const MAX_SCAN_PURGE_KEYS: usize = 10_000;

/// Configuration for [`RedisCacheStore`].
#[derive(Clone)]
pub struct RedisCacheConfig {
    /// Redis connection URL (for example `"redis://127.0.0.1:6379/"`).
    /// Redacted in `Debug` output so passwords/tokens are never logged.
    pub url: String,
    /// Global key prefix isolating Taiz deployments on a shared Redis cluster.
    pub key_prefix: String,
    /// Maximum single object body size (bytes).
    pub max_object_bytes: usize,
    /// Operation/socket read & write timeout.
    pub operation_timeout: Duration,
    /// Fallback TTL (seconds) when metadata computes zero remaining lifetime.
    pub min_ttl_secs: u64,
}

impl std::fmt::Debug for RedisCacheConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RedisCacheConfig")
            .field("url", &"<redacted>")
            .field("key_prefix", &self.key_prefix)
            .field("max_object_bytes", &self.max_object_bytes)
            .field("operation_timeout", &self.operation_timeout)
            .field("min_ttl_secs", &self.min_ttl_secs)
            .finish()
    }
}

impl RedisCacheConfig {
    /// Creates a baseline config with safe bounded defaults.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            key_prefix: "taiz:cache".to_owned(),
            max_object_bytes: 1024 * 1024,
            operation_timeout: Duration::from_millis(500),
            min_ttl_secs: 1,
        }
    }
}

struct RedisState {
    conn: Option<Connection>,
    shutdown: bool,
}

/// Real external Redis L2 cache store implementing [`CacheStore`].
pub struct RedisCacheStore {
    client: Client,
    config: RedisCacheConfig,
    clock: Arc<dyn CacheClock>,
    state: Mutex<RedisState>,
}

impl RedisCacheStore {
    /// Validates the URL and constructs a [`RedisCacheStore`] (lazy connection on first op
    /// so Taiz can still start cleanly when Redis is temporarily unavailable).
    pub fn new(config: RedisCacheConfig) -> Result<Self, CacheError> {
        Self::with_clock(config, Arc::new(SystemCacheClock))
    }

    /// Constructs a [`RedisCacheStore`] with an injectable [`CacheClock`].
    pub fn with_clock(
        config: RedisCacheConfig,
        clock: Arc<dyn CacheClock>,
    ) -> Result<Self, CacheError> {
        let client = Client::open(config.url.as_str()).map_err(|_| {
            CacheError::new(
                CacheErrorCode::InvalidPolicy,
                "invalid Redis connection URL (redacted)",
            )
        })?;
        Ok(Self {
            client,
            config,
            clock,
            state: Mutex::new(RedisState {
                conn: None,
                shutdown: false,
            }),
        })
    }

    fn format_key(&self, key: &CacheKey) -> String {
        format!(
            "{}:{}:v{}:{}",
            self.config.key_prefix,
            key.namespace(),
            key.key_version(),
            key.digest_hex()
        )
    }

    fn with_conn<T, F>(&self, op: F) -> Result<T, CacheError>
    where
        F: FnOnce(&mut Connection) -> redis::RedisResult<T>,
    {
        let mut guard = self.state.lock();
        if guard.shutdown {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "redis cache store is shut down",
            ));
        }
        if guard.conn.is_none() {
            let conn = self
                .client
                .get_connection_with_timeout(self.config.operation_timeout)
                .map_err(|_| {
                    CacheError::new(
                        CacheErrorCode::Unavailable,
                        "failed to connect to Redis backend",
                    )
                })?;
            let _ = conn.set_read_timeout(Some(self.config.operation_timeout));
            let _ = conn.set_write_timeout(Some(self.config.operation_timeout));
            guard.conn = Some(conn);
        }

        let Some(ref mut conn) = guard.conn else {
            return Err(CacheError::new(
                CacheErrorCode::Unavailable,
                "redis connection unavailable",
            ));
        };

        match op(conn) {
            Ok(val) => Ok(val),
            Err(_) => {
                // Drop broken connection so the next call reconnects cleanly.
                guard.conn = None;
                Err(CacheError::new(
                    CacheErrorCode::Transient,
                    "redis operation failed",
                ))
            }
        }
    }
}

impl CacheStore for RedisCacheStore {
    fn name(&self) -> &'static str {
        "redis_l2"
    }

    fn capabilities(&self) -> CacheStoreCapabilities {
        CacheStoreCapabilities {
            persistent: true,
            distributed: true,
            exact_purge: true,
            tag_purge: false,
            namespace_purge: true,
            bounded_bytes: false,
            bounded_entries: false,
            streaming_body: false,
            max_object_bytes: Some(self.config.max_object_bytes),
        }
    }

    fn health(&self) -> CacheProviderHealth {
        if self.state.lock().shutdown {
            return CacheProviderHealth::Unavailable;
        }
        match self.with_conn(|c| c.ping::<String>()) {
            Ok(_) => CacheProviderHealth::Healthy,
            Err(_) => CacheProviderHealth::Unavailable,
        }
    }

    fn get(&self, key: &CacheKey) -> Result<CacheLookup, CacheError> {
        let redis_key = self.format_key(key);
        let raw: Option<Vec<u8>> = self.with_conn(|c| c.get(&redis_key))?;
        let Some(bytes) = raw else {
            return Ok(CacheLookup::NotFound);
        };
        let Ok((_decoded_key, entry)) = decode_envelope(&bytes) else {
            // Self-heal corrupted payload and report Corruption so caller fails open.
            let _ = self.with_conn(|c| c.del::<_, usize>(&redis_key));
            return Err(CacheError::new(
                CacheErrorCode::Corruption,
                "redis cache entry failed envelope integrity verification",
            ));
        };
        let now = self.clock.now_unix_secs();
        if now >= entry.metadata.hard_expiry_unix_secs() {
            let _ = self.with_conn(|c| c.del::<_, usize>(&redis_key));
            return Ok(CacheLookup::NotFound);
        }
        Ok(CacheLookup::Found(entry))
    }

    fn put(&self, key: CacheKey, entry: CacheEntry) -> Result<(), CacheError> {
        if entry.body.len() > self.config.max_object_bytes {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "redis cache object exceeded max_object_bytes",
            ));
        }
        let now = self.clock.now_unix_secs();
        let ttl = entry
            .metadata
            .hard_expiry_unix_secs()
            .saturating_sub(now)
            .max(self.config.min_ttl_secs);
        let redis_key = self.format_key(&key);
        let payload = encode_envelope(&key, &entry);
        self.with_conn(|c| c.set_ex::<_, _, ()>(&redis_key, payload, ttl))?;
        Ok(())
    }

    fn delete(&self, key: &CacheKey) -> Result<bool, CacheError> {
        let redis_key = self.format_key(key);
        let removed: usize = self.with_conn(|c| c.del(&redis_key))?;
        Ok(removed > 0)
    }

    fn purge_namespace(&self, namespace: &str) -> Result<u64, CacheError> {
        let pattern = format!("{}:{namespace}:*", self.config.key_prefix);
        self.with_conn(|c| {
            let keys: Vec<String> = {
                let iter = c.scan_match(&pattern)?;
                iter.take(MAX_SCAN_PURGE_KEYS)
                    .filter_map(Result::ok)
                    .collect()
            };
            if keys.is_empty() {
                return Ok(0u64);
            }
            let deleted: u64 = c.del(keys)?;
            Ok(deleted)
        })
    }

    fn shutdown(&self) -> Result<(), CacheError> {
        let mut guard = self.state.lock();
        guard.shutdown = true;
        guard.conn = None;
        Ok(())
    }
}
