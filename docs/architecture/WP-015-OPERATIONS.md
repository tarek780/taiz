# WP-015 — Cache Operations Guide

## 1. Deployment Modes

- **Disabled (default):** `[cache]` omitted or `enabled = false` — zero overhead and zero behavior change.
- **L1 Memory Only (`provider = "memory_l1"`):** Bounded by `max_entries`, `max_bytes`, and `max_object_bytes`.
- **Tiered L1 + L3 Disk (`provider = "tiered_l1_l3"`):** Requires `l3_disk_path` and `l3_max_bytes`. Directory is created with `0o700` on Unix. Do **not** share a single `l3_disk_path` across multiple proxy processes.

## 2. Outage & Failure Behavior

- Cache lookup/write errors record `CacheOperation::ProviderError` (bounded label, no key/URL) and **fail open** to upstream.
- Corrupt L3 `.tzch` entries fail SHA-256 checksum verification, are deleted automatically (self-healing), and return `CACHE_CORRUPTION` so the proxy refreshes from upstream.
- Stale `.tmp` files left by crashes are removed automatically on startup.

## 3. Purge & Invalidation

- Exact key, bounded key batch (`<= MAX_BULK_PURGE_KEYS = 1024`), tag, and namespace purge via `execute_purge`.
- `dry_run = true` validates bounds without mutating storage.
- `NamespaceGeneration::bump()` provides O(1) logical invalidation without synchronous full-store scans.

## 4. Security Checklist

- `Authorization`, `Cookie`, `Set-Cookie`, `Cache-Control: no-store`, `Cache-Control: private`, `Vary: *`, and `Range`/`206` responses are never stored unsafely.
- Disk filenames use SHA-256 hex digests exclusively (zero request-derived paths).
- Logs, traces, and metrics never include raw URLs, cache keys, cookies, or authorization headers.
