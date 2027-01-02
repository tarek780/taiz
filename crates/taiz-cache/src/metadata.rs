//! HTTP cache metadata, RFC 9111 `Cache-Control` parsing, validators, and freshness (`WP-014`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http::HeaderMap;

/// Parsed RFC 9111 / RFC 5861 `Cache-Control` directives relevant to shared HTTP caches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheControl {
    /// `no-store` directive present.
    pub no_store: bool,
    /// `no-cache` directive present.
    pub no_cache: bool,
    /// `private` directive present.
    pub private: bool,
    /// `public` directive present.
    pub public: bool,
    /// `must-revalidate` directive present.
    pub must_revalidate: bool,
    /// `proxy-revalidate` directive present.
    pub proxy_revalidate: bool,
    /// `immutable` directive present.
    pub immutable: bool,
    /// `only-if-cached` request directive present.
    pub only_if_cached: bool,
    /// `max-age=<seconds>`.
    pub max_age: Option<u64>,
    /// `s-maxage=<seconds>` (takes precedence over `max-age` in shared caches).
    pub s_maxage: Option<u64>,
    /// `stale-while-revalidate=<seconds>` (RFC 5861).
    pub stale_while_revalidate: Option<u64>,
    /// `stale-if-error=<seconds>` (RFC 5861).
    pub stale_if_error: Option<u64>,
}

impl CacheControl {
    /// Parses all `Cache-Control` header values in `headers`.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let mut cc = Self::default();
        for value in headers.get_all(http::header::CACHE_CONTROL) {
            if let Ok(s) = value.to_str() {
                cc.parse_line(s);
            }
        }
        cc
    }

    /// Parses a single `Cache-Control` header string (may be called repeatedly).
    pub fn parse_line(&mut self, header: &str) {
        for part in header.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (raw_name, raw_val) = match trimmed.split_once('=') {
                Some((k, v)) => (k.trim(), Some(v.trim().trim_matches('"'))),
                None => (trimmed, None),
            };
            match raw_name.to_ascii_lowercase().as_str() {
                "no-store" => self.no_store = true,
                "no-cache" => self.no_cache = true,
                "private" => self.private = true,
                "public" => self.public = true,
                "must-revalidate" => self.must_revalidate = true,
                "proxy-revalidate" => self.proxy_revalidate = true,
                "immutable" => self.immutable = true,
                "only-if-cached" => self.only_if_cached = true,
                "max-age" => self.max_age = parse_delta_seconds(raw_val),
                "s-maxage" => self.s_maxage = parse_delta_seconds(raw_val),
                "stale-while-revalidate" => {
                    self.stale_while_revalidate = parse_delta_seconds(raw_val);
                }
                "stale-if-error" => self.stale_if_error = parse_delta_seconds(raw_val),
                _ => {}
            }
        }
    }
}

fn parse_delta_seconds(raw: Option<&str>) -> Option<u64> {
    let val = raw?;
    val.parse::<u64>().ok().map(|n| n.min(i32::MAX as u64))
}

/// Conditional HTTP validators stored alongside a cached response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheValidators {
    /// `ETag` header value (strong or weak).
    pub etag: Option<String>,
    /// `Last-Modified` header value (HTTP-date string).
    pub last_modified: Option<String>,
    /// Parsed `Last-Modified` Unix timestamp in seconds, when valid.
    pub last_modified_unix_secs: Option<u64>,
}

impl CacheValidators {
    /// Extracts validators from response headers.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let etag = headers
            .get(http::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let last_modified = headers
            .get(http::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let last_modified_unix_secs = last_modified.as_deref().and_then(parse_http_date_secs);
        Self {
            etag,
            last_modified,
            last_modified_unix_secs,
        }
    }

    /// Returns `true` if `If-None-Match` matches this entry's `ETag` (RFC 9110 weak comparison).
    #[must_use]
    pub fn matches_if_none_match(&self, header_value: &str) -> bool {
        let trimmed = header_value.trim();
        if trimmed == "*" {
            return true;
        }
        let Some(current) = self.etag.as_deref() else {
            return false;
        };
        let norm_current = normalize_weak_etag(current);
        trimmed
            .split(',')
            .map(str::trim)
            .any(|candidate| candidate == "*" || normalize_weak_etag(candidate) == norm_current)
    }

    /// Returns `true` if `If-Modified-Since` makes the stored representation not modified.
    #[must_use]
    pub fn matches_if_modified_since(&self, header_value: &str) -> bool {
        let (Some(since), Some(last_mod)) = (
            parse_http_date_secs(header_value.trim()),
            self.last_modified_unix_secs,
        ) else {
            return false;
        };
        last_mod <= since
    }
}

fn normalize_weak_etag(tag: &str) -> &str {
    tag.trim()
        .strip_prefix("W/")
        .or_else(|| tag.trim().strip_prefix("w/"))
        .unwrap_or(tag.trim())
}

/// Parses an HTTP-date string into Unix epoch seconds using `httpdate`.
#[must_use]
pub fn parse_http_date_secs(value: &str) -> Option<u64> {
    httpdate::parse_http_date(value)
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

/// Formats Unix epoch seconds into an HTTP-date string using `httpdate`.
#[must_use]
pub fn format_http_date(unix_secs: u64) -> String {
    httpdate::fmt_http_date(SystemTime::UNIX_EPOCH + Duration::from_secs(unix_secs))
}

/// Freshness state of a cached response at a given timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreshnessState {
    /// Entry is fresh and may be served directly.
    Fresh {
        /// Remaining fresh lifetime in seconds.
        remaining_secs: u64,
    },
    /// Entry is stale but within `stale-while-revalidate` window.
    StaleWhileRevalidate {
        /// Age past expiration in seconds.
        stale_for_secs: u64,
    },
    /// Entry is stale and outside SWR (may still satisfy `stale-if-error` if permitted).
    Stale {
        /// Age past expiration in seconds.
        stale_for_secs: u64,
        /// Whether `stale-if-error` is permitted by directives and window.
        allow_stale_if_error: bool,
    },
}

/// Stored metadata for a cached HTTP response, separated from body bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheMetadata {
    /// HTTP response status code.
    pub status: u16,
    /// Selected safe response headers (normalized lowercase names).
    pub headers: Vec<(String, String)>,
    /// Unix timestamp (seconds) when the response was stored.
    pub stored_at_unix_secs: u64,
    /// Initial `Age` value reported by upstream (seconds).
    pub initial_age_secs: u64,
    /// Computed freshness lifetime (seconds).
    pub freshness_lifetime_secs: u64,
    /// RFC 5861 `stale-while-revalidate` window (seconds).
    pub stale_while_revalidate_secs: u64,
    /// RFC 5861 `stale-if-error` window (seconds).
    pub stale_if_error_secs: u64,
    /// Whether `must-revalidate` / `proxy-revalidate` forbids stale serving.
    pub must_revalidate: bool,
    /// Whether `no-cache` requires revalidation on every reuse.
    pub requires_revalidation: bool,
    /// Conditional validators (`ETag` / `Last-Modified`).
    pub validators: CacheValidators,
    /// Lowercased `Vary` header names captured with this entry.
    pub vary_headers: Vec<String>,
    /// Optional invalidation tags (for `WP-015` tag-based purge).
    pub tags: Vec<String>,
    /// Namespace isolation scope.
    pub namespace: String,
    /// Metadata schema version.
    pub version: u32,
}

impl CacheMetadata {
    /// Computes current age in seconds at `now_unix_secs`.
    #[must_use]
    pub const fn current_age_secs(&self, now_unix_secs: u64) -> u64 {
        self.initial_age_secs
            .saturating_add(now_unix_secs.saturating_sub(self.stored_at_unix_secs))
    }

    /// Evaluates [`FreshnessState`] at `now_unix_secs`.
    #[must_use]
    pub const fn freshness_at(&self, now_unix_secs: u64) -> FreshnessState {
        if self.requires_revalidation {
            return FreshnessState::Stale {
                stale_for_secs: self.current_age_secs(now_unix_secs),
                allow_stale_if_error: false,
            };
        }
        let age = self.current_age_secs(now_unix_secs);
        if age < self.freshness_lifetime_secs {
            return FreshnessState::Fresh {
                remaining_secs: self.freshness_lifetime_secs - age,
            };
        }
        let stale_for = age - self.freshness_lifetime_secs;
        if !self.must_revalidate && stale_for < self.stale_while_revalidate_secs {
            return FreshnessState::StaleWhileRevalidate {
                stale_for_secs: stale_for,
            };
        }
        FreshnessState::Stale {
            stale_for_secs: stale_for,
            allow_stale_if_error: !self.must_revalidate && stale_for < self.stale_if_error_secs,
        }
    }

    /// Returns absolute expiry Unix timestamp (including maximum stale grace window).
    #[must_use]
    pub const fn hard_expiry_unix_secs(&self) -> u64 {
        let max_stale = if self.must_revalidate {
            0
        } else if self.stale_while_revalidate_secs > self.stale_if_error_secs {
            self.stale_while_revalidate_secs
        } else {
            self.stale_if_error_secs
        };
        let remaining_fresh = self
            .freshness_lifetime_secs
            .saturating_sub(self.initial_age_secs);
        self.stored_at_unix_secs
            .saturating_add(remaining_fresh)
            .saturating_add(max_stale)
    }

    /// Approximate heap byte footprint of headers/metadata (excluding body).
    #[must_use]
    pub fn approx_bytes(&self) -> usize {
        let headers_bytes: usize = self
            .headers
            .iter()
            .map(|(k, v)| k.len() + v.len() + 16)
            .sum();
        let vary_bytes: usize = self.vary_headers.iter().map(|s| s.len() + 8).sum();
        let tag_bytes: usize = self.tags.iter().map(|s| s.len() + 8).sum();
        128 + headers_bytes + vary_bytes + tag_bytes + self.namespace.len()
    }
}

/// Computes shared-cache freshness lifetime in seconds per RFC 9111 §4.2.1.
#[must_use]
pub fn compute_freshness_lifetime_secs(
    cc: &CacheControl,
    headers: &HeaderMap,
    default_ttl_secs: u64,
    max_ttl_secs: u64,
) -> u64 {
    let raw = if let Some(s_maxage) = cc.s_maxage {
        s_maxage
    } else if let Some(max_age) = cc.max_age {
        max_age
    } else if let Some(expires) = headers
        .get(http::header::EXPIRES)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_http_date_secs)
    {
        let date = headers
            .get(http::header::DATE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_http_date_secs)
            .unwrap_or(0);
        if date > 0 {
            expires.saturating_sub(date)
        } else {
            default_ttl_secs
        }
    } else {
        default_ttl_secs
    };
    raw.min(max_ttl_secs)
}

/// Parses `Vary` response header names (lowercased, deduplicated).
/// Returns `None` if `Vary: *` is present (never reusable).
#[must_use]
pub fn parse_vary_headers(headers: &HeaderMap) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for val in headers.get_all(http::header::VARY) {
        if let Ok(s) = val.to_str() {
            for part in s.split(',') {
                let name = part.trim().to_ascii_lowercase();
                if name.is_empty() {
                    continue;
                }
                if name == "*" {
                    return None;
                }
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.sort();
    Some(names)
}
