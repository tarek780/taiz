//! Engine-neutral DNS resolution with bounded TTL cache, negative caching,
//! single-flight lookup-storm protection, timeouts, and cancellation (`WP-010` §3.2).

use std::collections::BTreeMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use taiz_domain::DnsName;

use crate::errors::{DnsErrorKind, NetworkError};
use crate::observability::NetworkMetrics;

/// Address family selection preference for DNS lookups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IpFamilyPreference {
    /// Return both IPv4 and IPv6 addresses in resolver order.
    #[default]
    DualStack,
    /// Filter to IPv4 addresses only.
    Ipv4Only,
    /// Filter to IPv6 addresses only.
    Ipv6Only,
}

/// DNS cache & lookup policy configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DnsResolverConfig {
    /// Maximum duration allowed for a single upstream DNS resolution attempt.
    pub lookup_timeout: Duration,
    /// Minimum TTL floor clamped onto positive cache entries.
    pub min_positive_ttl: Duration,
    /// Maximum TTL ceiling clamped onto positive cache entries.
    pub max_positive_ttl: Duration,
    /// TTL for negative (`NotFound`) cache entries (`Duration::ZERO` disables negative caching).
    pub negative_ttl: Duration,
    /// Hard cap on cached host entries (LRU/oldest eviction).
    pub max_cache_entries: NonZeroUsize,
    /// Address family preference.
    pub ip_family: IpFamilyPreference,
}

impl DnsResolverConfig {
    /// Validates timeouts and TTL bounds.
    pub fn validate(&self) -> Result<(), NetworkError> {
        if self.lookup_timeout.is_zero() {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("dns lookup_timeout must be non-zero"),
            });
        }
        if self.min_positive_ttl > self.max_positive_ttl {
            return Err(NetworkError::InvalidConfiguration {
                reason: Arc::from("dns min_positive_ttl must not exceed max_positive_ttl"),
            });
        }
        Ok(())
    }
}

impl Default for DnsResolverConfig {
    fn default() -> Self {
        Self {
            lookup_timeout: Duration::from_secs(3),
            min_positive_ttl: Duration::from_secs(5),
            max_positive_ttl: Duration::from_secs(300),
            negative_ttl: Duration::from_secs(15),
            max_cache_entries: NonZeroUsize::new(4096).unwrap_or(NonZeroUsize::MIN),
            ip_family: IpFamilyPreference::DualStack,
        }
    }
}

/// Immutable resolved DNS record with TTL metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsRecord {
    /// Normalized DNS hostname.
    pub name: DnsName,
    /// Resolved IPv4/IPv6 addresses (guaranteed non-empty).
    pub addresses: Arc<[IpAddr]>,
    /// Provider-reported TTL (clamped by [`DnsResolverConfig`]).
    pub ttl: Duration,
}

/// Cooperative cancellation token for in-flight DNS resolution.
#[derive(Debug, Clone, Default)]
pub struct DnsCancelToken {
    cancelled: Arc<AtomicBool>,
}

impl DnsCancelToken {
    /// Creates an active non-cancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals cancellation.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Returns `true` if cancellation was signaled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Pluggable engine-neutral DNS resolution provider seam.
///
/// Future async providers (e.g. `hickory-resolver`) implement this trait behind an adapter.
pub trait DnsResolver: Send + Sync {
    /// Resolves `name` respecting `timeout` and `cancel`.
    fn resolve(
        &self,
        name: &DnsName,
        timeout: Duration,
        cancel: &DnsCancelToken,
    ) -> Result<DnsRecord, NetworkError>;
}

type StaticDnsEntry = Result<(Vec<IpAddr>, Duration), DnsErrorKind>;

/// Deterministic in-memory DNS resolver for tests, pinned overrides, and offline environments.
#[derive(Debug, Default)]
pub struct StaticDnsResolver {
    records: Mutex<BTreeMap<DnsName, StaticDnsEntry>>,
}

impl StaticDnsResolver {
    /// Creates an empty static resolver.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a positive record mapping `name` to `addresses` with `ttl`.
    pub fn insert(&self, name: DnsName, addresses: Vec<IpAddr>, ttl: Duration) {
        if let Ok(mut map) = self.records.lock() {
            map.insert(name, Ok((addresses, ttl)));
        }
    }

    /// Inserts a deterministic failure (e.g. `DnsErrorKind::NotFound`).
    pub fn insert_error(&self, name: DnsName, kind: DnsErrorKind) {
        if let Ok(mut map) = self.records.lock() {
            map.insert(name, Err(kind));
        }
    }
}

impl DnsResolver for StaticDnsResolver {
    fn resolve(
        &self,
        name: &DnsName,
        _timeout: Duration,
        cancel: &DnsCancelToken,
    ) -> Result<DnsRecord, NetworkError> {
        if cancel.is_cancelled() {
            return Err(NetworkError::DnsResolutionFailed {
                kind: DnsErrorKind::Cancelled,
                reason: Arc::from("dns lookup cancelled before execution"),
            });
        }
        let map = self
            .records
            .lock()
            .map_err(|_| NetworkError::InternalFailure {
                reason: Arc::from("static dns resolver lock poisoned"),
            })?;
        match map.get(name) {
            Some(Ok((addrs, ttl))) if !addrs.is_empty() => Ok(DnsRecord {
                name: name.clone(),
                addresses: Arc::from(addrs.clone().into_boxed_slice()),
                ttl: *ttl,
            }),
            Some(Ok(_)) => Err(NetworkError::DnsResolutionFailed {
                kind: DnsErrorKind::EmptyResponse,
                reason: Arc::from("static dns entry contained zero addresses"),
            }),
            Some(Err(kind)) => Err(NetworkError::DnsResolutionFailed {
                kind: *kind,
                reason: Arc::from(kind.as_str()),
            }),
            None => Err(NetworkError::DnsResolutionFailed {
                kind: DnsErrorKind::NotFound,
                reason: Arc::from("dns name not found in static resolver"),
            }),
        }
    }
}

/// Non-blocking OS resolver running `ToSocketAddrs` on a detached worker thread with
/// bounded timeout enforcement so callers never stall indefinitely.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemDnsResolver {
    /// Default synthetic TTL assigned when OS `getaddrinfo` omits wire TTL.
    pub default_ttl: Duration,
}

impl SystemDnsResolver {
    /// Creates a system resolver with a 30-second default TTL.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            default_ttl: Duration::from_secs(30),
        }
    }
}

impl DnsResolver for SystemDnsResolver {
    fn resolve(
        &self,
        name: &DnsName,
        timeout: Duration,
        cancel: &DnsCancelToken,
    ) -> Result<DnsRecord, NetworkError> {
        if cancel.is_cancelled() {
            return Err(NetworkError::DnsResolutionFailed {
                kind: DnsErrorKind::Cancelled,
                reason: Arc::from("dns lookup cancelled"),
            });
        }
        let host = name.as_str().to_owned();
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("taiz-dns-lookup".into())
            .spawn(move || {
                let res = (host.as_str(), 0_u16)
                    .to_socket_addrs()
                    .map(|iter| iter.map(|sa| sa.ip()).collect::<Vec<_>>());
                let _ = tx.send(res);
            })
            .map_err(|_| NetworkError::InternalFailure {
                reason: Arc::from("failed to spawn dns lookup thread"),
            })?;

        let deadline = Instant::now() + timeout;
        loop {
            if cancel.is_cancelled() {
                return Err(NetworkError::DnsResolutionFailed {
                    kind: DnsErrorKind::Cancelled,
                    reason: Arc::from("dns lookup cancelled while waiting"),
                });
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NetworkError::DnsResolutionFailed {
                    kind: DnsErrorKind::Timeout,
                    reason: Arc::from("system dns lookup exceeded timeout"),
                });
            }
            let wait_slice = remaining.min(Duration::from_millis(25));
            match rx.recv_timeout(wait_slice) {
                Ok(Ok(addrs)) if !addrs.is_empty() => {
                    return Ok(DnsRecord {
                        name: name.clone(),
                        addresses: Arc::from(addrs.into_boxed_slice()),
                        ttl: self.default_ttl,
                    });
                }
                Ok(Ok(_)) => {
                    return Err(NetworkError::DnsResolutionFailed {
                        kind: DnsErrorKind::EmptyResponse,
                        reason: Arc::from("system dns returned zero addresses"),
                    });
                }
                Ok(Err(err)) => {
                    return Err(NetworkError::DnsResolutionFailed {
                        kind: DnsErrorKind::ResolverFailure,
                        reason: Arc::from(err.to_string()),
                    });
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(NetworkError::DnsResolutionFailed {
                        kind: DnsErrorKind::ResolverFailure,
                        reason: Arc::from("dns worker terminated before responding"),
                    });
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
enum CacheEntryValue {
    Positive(DnsRecord),
    Negative(DnsErrorKind),
}

#[derive(Debug, Clone)]
struct CacheEntry {
    value: CacheEntryValue,
    expires_at: Instant,
    inserted_at: Instant,
}

type InFlightSlot = Arc<(Mutex<Option<Result<DnsRecord, NetworkError>>>, Condvar)>;

/// Bounded TTL-aware DNS cache with negative caching, single-flight coalescing
/// (lookup-storm protection), cancellation, and bounded metrics.
pub struct CachingDnsResolver {
    cfg: DnsResolverConfig,
    upstream: Arc<dyn DnsResolver>,
    cache: Mutex<BTreeMap<DnsName, CacheEntry>>,
    inflight: Mutex<BTreeMap<DnsName, InFlightSlot>>,
    metrics: Arc<NetworkMetrics>,
}

impl std::fmt::Debug for CachingDnsResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachingDnsResolver")
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

impl CachingDnsResolver {
    /// Validates `cfg` and wraps `upstream` with bounded TTL caching and single-flight coalescing.
    pub fn try_new(
        cfg: DnsResolverConfig,
        upstream: Arc<dyn DnsResolver>,
        metrics: Arc<NetworkMetrics>,
    ) -> Result<Self, NetworkError> {
        cfg.validate()?;
        Ok(Self {
            cfg,
            upstream,
            cache: Mutex::new(BTreeMap::new()),
            inflight: Mutex::new(BTreeMap::new()),
            metrics,
        })
    }

    /// Resolves `name` using cache -> single-flight coalescing -> upstream [`DnsResolver`].
    pub fn resolve_with_cancel(
        &self,
        name: &DnsName,
        cancel: &DnsCancelToken,
    ) -> Result<DnsRecord, NetworkError> {
        if cancel.is_cancelled() {
            return Err(NetworkError::DnsResolutionFailed {
                kind: DnsErrorKind::Cancelled,
                reason: Arc::from("dns lookup cancelled"),
            });
        }

        // 1. Check bounded cache.
        if let Some(hit) = self.lookup_cache(name) {
            return hit;
        }

        // 2. Single-flight deduplication prevents DNS lookup storms for hot uncached names.
        let (slot, is_leader) = {
            let mut map = self
                .inflight
                .lock()
                .map_err(|_| NetworkError::InternalFailure {
                    reason: Arc::from("dns single-flight lock poisoned"),
                })?;
            if let Some(existing) = map.get(name) {
                (Arc::clone(existing), false)
            } else {
                let fresh = Arc::new((Mutex::new(None), Condvar::new()));
                map.insert(name.clone(), Arc::clone(&fresh));
                (fresh, true)
            }
        };

        if !is_leader {
            self.metrics.record_dns_coalesced();
            let (lock, cv) = &*slot;
            let deadline = Instant::now() + self.cfg.lookup_timeout;
            let mut guard = lock.lock().map_err(|_| NetworkError::InternalFailure {
                reason: Arc::from("dns inflight slot lock poisoned"),
            })?;
            while guard.is_none() {
                if cancel.is_cancelled() {
                    return Err(NetworkError::DnsResolutionFailed {
                        kind: DnsErrorKind::Cancelled,
                        reason: Arc::from("coalesced dns wait cancelled"),
                    });
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    self.metrics.record_timeout();
                    return Err(NetworkError::DnsResolutionFailed {
                        kind: DnsErrorKind::Timeout,
                        reason: Arc::from("coalesced dns wait timed out"),
                    });
                }
                let (next, _) = cv
                    .wait_timeout(guard, remaining.min(Duration::from_millis(25)))
                    .map_err(|_| NetworkError::InternalFailure {
                        reason: Arc::from("dns inflight condvar wait failed"),
                    })?;
                guard = next;
            }
            return guard.clone().unwrap_or_else(|| {
                Err(NetworkError::InternalFailure {
                    reason: Arc::from("dns inflight result missing"),
                })
            });
        }

        // 3. Leader executes upstream lookup and notifies coalesced waiters.
        let started = Instant::now();
        let raw_result = self.upstream.resolve(name, self.cfg.lookup_timeout, cancel);
        let filtered_result = raw_result.and_then(|mut rec| {
            let addrs: Vec<IpAddr> = rec
                .addresses
                .iter()
                .copied()
                .filter(|ip| match self.cfg.ip_family {
                    IpFamilyPreference::DualStack => true,
                    IpFamilyPreference::Ipv4Only => ip.is_ipv4(),
                    IpFamilyPreference::Ipv6Only => ip.is_ipv6(),
                })
                .collect();
            if addrs.is_empty() {
                return Err(NetworkError::DnsResolutionFailed {
                    kind: DnsErrorKind::EmptyResponse,
                    reason: Arc::from("no addresses matched configured ip_family preference"),
                });
            }
            rec.addresses = Arc::from(addrs.into_boxed_slice());
            Ok(rec)
        });

        let elapsed = started.elapsed();
        let succeeded = filtered_result.is_ok();
        self.metrics.record_dns_lookup(elapsed, succeeded);

        match &filtered_result {
            Ok(record) => {
                let clamped_ttl = record
                    .ttl
                    .clamp(self.cfg.min_positive_ttl, self.cfg.max_positive_ttl);
                self.insert_cache(
                    name.clone(),
                    CacheEntryValue::Positive(DnsRecord {
                        name: record.name.clone(),
                        addresses: Arc::clone(&record.addresses),
                        ttl: clamped_ttl,
                    }),
                    clamped_ttl,
                );
            }
            Err(NetworkError::DnsResolutionFailed {
                kind: kind @ DnsErrorKind::NotFound,
                ..
            }) if !self.cfg.negative_ttl.is_zero() => {
                self.insert_cache(
                    name.clone(),
                    CacheEntryValue::Negative(*kind),
                    self.cfg.negative_ttl,
                );
            }
            Err(NetworkError::DnsResolutionFailed {
                kind: DnsErrorKind::Timeout,
                ..
            }) => {
                self.metrics.record_timeout();
            }
            Err(_) => {}
        }

        tracing::debug!(
            subsystem = "network",
            operation = "dns_resolve",
            succeeded,
            latency_us = elapsed.as_micros() as u64,
            "dns lookup completed"
        );

        let (lock, cv) = &*slot;
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(filtered_result.clone());
            cv.notify_all();
        }
        if let Ok(mut map) = self.inflight.lock() {
            map.remove(name);
        }

        filtered_result
    }

    /// Returns the current number of cached entries (for bounds verification).
    pub fn cache_len(&self) -> Result<usize, NetworkError> {
        let map = self
            .cache
            .lock()
            .map_err(|_| NetworkError::InternalFailure {
                reason: Arc::from("dns cache lock poisoned"),
            })?;
        Ok(map.len())
    }

    fn lookup_cache(&self, name: &DnsName) -> Option<Result<DnsRecord, NetworkError>> {
        let now = Instant::now();
        let mut map = self.cache.lock().ok()?;
        let entry = map.get(name)?;
        if now >= entry.expires_at {
            map.remove(name);
            return None;
        }
        match &entry.value {
            CacheEntryValue::Positive(rec) => {
                self.metrics.record_dns_cache_hit(false);
                Some(Ok(rec.clone()))
            }
            CacheEntryValue::Negative(kind) => {
                self.metrics.record_dns_cache_hit(true);
                Some(Err(NetworkError::DnsResolutionFailed {
                    kind: *kind,
                    reason: Arc::from("negative dns cache hit"),
                }))
            }
        }
    }

    fn insert_cache(&self, name: DnsName, value: CacheEntryValue, ttl: Duration) {
        let now = Instant::now();
        let Ok(mut map) = self.cache.lock() else {
            return;
        };
        if map.len() >= self.cfg.max_cache_entries.get() && !map.contains_key(&name) {
            // Evict expired entries first, then oldest entry to keep cache strictly bounded.
            map.retain(|_, v| now < v.expires_at);
            if map.len() >= self.cfg.max_cache_entries.get()
                && let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, v)| v.inserted_at)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
                self.metrics.record_resource_exhaustion();
            }
        }
        map.insert(
            name,
            CacheEntry {
                value,
                expires_at: now + ttl,
                inserted_at: now,
            },
        );
    }
}

impl DnsResolver for CachingDnsResolver {
    fn resolve(
        &self,
        name: &DnsName,
        _timeout: Duration,
        cancel: &DnsCancelToken,
    ) -> Result<DnsRecord, NetworkError> {
        self.resolve_with_cancel(name, cancel)
    }
}
