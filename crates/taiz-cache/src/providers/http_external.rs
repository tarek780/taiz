//! Generic external HTTP/1.1 REST cache provider (`HttpExternalCacheStore`).
//!
//! Allows Taiz to integrate with external HTTP KV/cache services or sidecars using
//! zero extra dependencies, bounded socket timeouts, and the shared `TZCH` SHA-256 envelope.
//!
//! Protocol:
//! - `GET /cache/{namespace}/{digest_hex}` -> `200 OK` (raw `TZCH` body) or `404 Not Found`
//! - `PUT /cache/{namespace}/{digest_hex}` with `X-Taiz-TTL: <secs>` -> `200`/`201`/`204`
//! - `DELETE /cache/{namespace}/{digest_hex}` -> `200`/`204`/`404`

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::clock::{CacheClock, SystemCacheClock};
use crate::entry::CacheEntry;
use crate::envelope::{decode_envelope, encode_envelope};
use crate::errors::{CacheError, CacheErrorCode};
use crate::key::CacheKey;
use crate::lookup::CacheLookup;
use crate::store::{CacheProviderHealth, CacheStore, CacheStoreCapabilities};

/// Configuration for [`HttpExternalCacheStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpExternalCacheConfig {
    /// Target external cache HTTP server address.
    pub addr: SocketAddr,
    /// Connect/read/write timeout for each request.
    pub timeout: Duration,
    /// Maximum single object body size (bytes).
    pub max_object_bytes: usize,
}

/// Real external HTTP/1.1 cache client implementing [`CacheStore`].
pub struct HttpExternalCacheStore {
    config: HttpExternalCacheConfig,
    clock: Arc<dyn CacheClock>,
    shutdown: AtomicBool,
}

impl HttpExternalCacheStore {
    /// Creates a new external HTTP cache store using [`SystemCacheClock`].
    #[must_use]
    pub fn new(config: HttpExternalCacheConfig) -> Self {
        Self::with_clock(config, Arc::new(SystemCacheClock))
    }

    /// Creates a new external HTTP cache store with an injectable [`CacheClock`].
    #[must_use]
    pub fn with_clock(config: HttpExternalCacheConfig, clock: Arc<dyn CacheClock>) -> Self {
        Self {
            config,
            clock,
            shutdown: AtomicBool::new(false),
        }
    }

    fn send_http(
        &self,
        method: &str,
        key: &CacheKey,
        body: &[u8],
        extra_headers: &str,
    ) -> Result<(u16, Vec<u8>), CacheError> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err(CacheError::new(
                CacheErrorCode::Shutdown,
                "external HTTP cache store is shut down",
            ));
        }
        let mut stream = TcpStream::connect_timeout(&self.config.addr, self.config.timeout)
            .map_err(|e| {
                CacheError::new(
                    CacheErrorCode::Unavailable,
                    "failed to connect to external HTTP cache",
                )
                .with_source(e)
            })?;
        let _ = stream.set_read_timeout(Some(self.config.timeout));
        let _ = stream.set_write_timeout(Some(self.config.timeout));

        let path = format!("/cache/{}/{}", key.namespace(), key.digest_hex());
        let header = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n",
            self.config.addr,
            body.len()
        );
        stream.write_all(header.as_bytes()).map_err(|e| {
            CacheError::new(
                CacheErrorCode::Transient,
                "failed to write external HTTP cache request",
            )
            .with_source(e)
        })?;
        if !body.is_empty() {
            stream.write_all(body).map_err(|e| {
                CacheError::new(
                    CacheErrorCode::Transient,
                    "failed to write external HTTP cache body",
                )
                .with_source(e)
            })?;
        }

        let max_read = self.config.max_object_bytes.saturating_add(64 * 1024);
        let mut buf = Vec::new();
        stream
            .take(max_read as u64)
            .read_to_end(&mut buf)
            .map_err(|e| {
                CacheError::new(
                    CacheErrorCode::Transient,
                    "failed to read external HTTP cache response",
                )
                .with_source(e)
            })?;

        let Some(split) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            return Err(CacheError::new(
                CacheErrorCode::Corruption,
                "malformed HTTP response from external cache",
            ));
        };
        let head = std::str::from_utf8(&buf[..split]).map_err(|_| {
            CacheError::new(
                CacheErrorCode::Corruption,
                "non-UTF-8 HTTP status line from external cache",
            )
        })?;
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| {
                CacheError::new(
                    CacheErrorCode::Corruption,
                    "invalid HTTP status code from external cache",
                )
            })?;
        Ok((status, buf[split + 4..].to_vec()))
    }
}

impl CacheStore for HttpExternalCacheStore {
    fn name(&self) -> &'static str {
        "http_external"
    }

    fn capabilities(&self) -> CacheStoreCapabilities {
        CacheStoreCapabilities {
            persistent: true,
            distributed: true,
            exact_purge: true,
            tag_purge: false,
            namespace_purge: false,
            bounded_bytes: false,
            bounded_entries: false,
            streaming_body: false,
            max_object_bytes: Some(self.config.max_object_bytes),
        }
    }

    fn health(&self) -> CacheProviderHealth {
        if self.shutdown.load(Ordering::Acquire) {
            CacheProviderHealth::Unavailable
        } else {
            CacheProviderHealth::Healthy
        }
    }

    fn get(&self, key: &CacheKey) -> Result<CacheLookup, CacheError> {
        let (status, body) = self.send_http("GET", key, &[], "")?;
        match status {
            404 => Ok(CacheLookup::NotFound),
            200 => {
                let (_, entry) = decode_envelope(&body)?;
                if self.clock.now_unix_secs() >= entry.metadata.hard_expiry_unix_secs() {
                    let _ = self.delete(key);
                    return Ok(CacheLookup::NotFound);
                }
                Ok(CacheLookup::Found(entry))
            }
            _ => Err(CacheError::new(
                CacheErrorCode::Transient,
                "external HTTP cache returned unexpected status",
            )),
        }
    }

    fn put(&self, key: CacheKey, entry: CacheEntry) -> Result<(), CacheError> {
        if entry.body.len() > self.config.max_object_bytes {
            return Err(CacheError::new(
                CacheErrorCode::CapacityExceeded,
                "external HTTP cache object exceeded max_object_bytes",
            ));
        }
        let ttl = entry
            .metadata
            .hard_expiry_unix_secs()
            .saturating_sub(self.clock.now_unix_secs())
            .max(1);
        let payload = encode_envelope(&key, &entry);
        let (status, _) =
            self.send_http("PUT", &key, &payload, &format!("X-Taiz-TTL: {ttl}\r\n"))?;
        if matches!(status, 200 | 201 | 204) {
            Ok(())
        } else {
            Err(CacheError::new(
                CacheErrorCode::Transient,
                "external HTTP cache rejected PUT",
            ))
        }
    }

    fn delete(&self, key: &CacheKey) -> Result<bool, CacheError> {
        let (status, _) = self.send_http("DELETE", key, &[], "")?;
        match status {
            200 | 204 => Ok(true),
            404 => Ok(false),
            _ => Err(CacheError::new(
                CacheErrorCode::Transient,
                "external HTTP cache rejected DELETE",
            )),
        }
    }

    fn purge_namespace(&self, _namespace: &str) -> Result<u64, CacheError> {
        Ok(0)
    }

    fn shutdown(&self) -> Result<(), CacheError> {
        self.shutdown.store(true, Ordering::Release);
        Ok(())
    }
}
