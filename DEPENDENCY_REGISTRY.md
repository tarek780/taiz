# Dependency registry

Third-party dependencies are reviewed individually (including transitive runtime
dependencies) before adoption. A dependency remains provisional until the required
evidence is recorded.

## Approved dependencies

### 1. `arc-swap`

| Field | Required information |
|---|---|
| Name | `arc-swap` |
| Upstream | `https://github.com/vorner/arc-swap` |
| Version | `=1.9.5` |
| License | `MIT OR Apache-2.0` |
| Purpose | Lock-free atomic `Arc<DomainSnapshot>` / `Arc<ConfigGeneration>` reads and pointer swaps. |
| Scope | `taiz::runtime`, `taiz-lb`, `taiz-resilience`, `taiz-config`. Never exposed publicly. |
| Decision | **Wrap** |

### 2. `pingora` (`features = ["proxy"]`)

| Field | Required information |
|---|---|
| Name | `pingora` (umbrella crate) |
| Upstream | `https://github.com/cloudflare/pingora` |
| Version | `=0.9.1` |
| License | `Apache-2.0` |
| Purpose | Initial HTTP/1.1 & HTTP/2 proxy engine adapter (`ADR-001`), reusing upstream pooling, `PeerOptions`, and `TcpKeepalive`. |
| Scope | Private to `crates/taiz/src/engine/pingora/`. |
| Decision | **Wrap** |

### 3. `thiserror` & `anyhow`

| Field | Required information |
|---|---|
| Name | `thiserror = "=2.0.24"`, `anyhow = "=1.0.105"` |
| Upstream | `https://github.com/dtolnay/thiserror`, `https://github.com/dtolnay/anyhow` |
| License | `MIT OR Apache-2.0` |
| Purpose | Typed error hierarchies with `#[source]` chains (`thiserror` in libraries) and composition-root formatting (`anyhow` strictly in `crates/taiz/src/main.rs`). |
| Decision | **Adopt** |

### 4. `tracing`, `tracing-subscriber`

| Field | Required information |
|---|---|
| Name | `tracing = "=0.1.45"`, `tracing-subscriber = "=0.3.24"` |
| Upstream | `https://github.com/tokio-rs/tracing` |
| License | `MIT` |
| Purpose | Library instrumentation (`tracing`) and composition-root subscriber initialization (`tracing-subscriber` behind optional `subscriber` feature / tests). |
| Decision | **Adopt** |

### 5. `serde` & `toml_edit` (`WP-011`)

| Field | Required information |
|---|---|
| Name | `serde = "=1.0.230"` (`derive`), `toml_edit = "=0.25.22"` (`default-features = false`, `features = ["parse"]`) |
| Upstream | `https://github.com/serde-rs/serde`, `https://github.com/toml-rs/toml` |
| License | `MIT OR Apache-2.0` |
| Purpose | Typed configuration schema (`serde`) and standards-compliant TOML v1.1 parsing (`toml_edit::Document`) in `taiz-config`. |
| Scope | `crates/taiz-config` only. |
| Decision | **Adopt** |

### 6. `rustls`, `tokio-rustls`, `rustls-pemfile`, `rustls-pki-types`, `ring` (`WP-010` feature `tls-rustls`)

| Field | Required information |
|---|---|
| Name | `rustls = "=0.23.49"`, `tokio-rustls = "=0.26.6"`, `rustls-pemfile = "=2.2.0"`, `rustls-pki-types = "=1.16.0"`, `ring = "0.17.14"` |
| Upstream | `https://github.com/rustls/rustls`, `https://github.com/rustls/tokio-rustls` |
| License | `Apache-2.0 OR ISC OR MIT` (`ring`: `ISC`/permissive) |
| Purpose | Real TLS 1.2/1.3 termination, upstream HTTPS verification, mTLS client cert verification (`WebPkiClientVerifier`), and atomic zero-downtime certificate rotation (`RotatingCertResolver`). |
| Scope | Opt-in `tls-rustls` feature in `crates/taiz-network/src/tls_rustls.rs`; zero public leakage. |
| Security note | Kept intentionally on `ring` (`0.17.14`) to avoid CMake/`aws-lc-sys` build dependency on Linux-first offline builds; `verify_cert = true` and `verify_hostname = true` default. |
| Decision | **Wrap (feature-gated)** |

### 7. `quinn`, `h3`, `h3-quinn` (`WP-010` feature `http3-quinn`, `ADR-010` / `ADR-HTTP3-PROVIDER`)

| Field | Required information |
|---|---|
| Name | `quinn = "=0.11.12"`, `h3 = "=0.0.8"`, `h3-quinn = "=0.0.10"`, `bytes = "=1.12.2"`, `http = "=1.6.0"`, `tokio = "=1.54.2"` |
| Upstream | `https://github.com/quinn-rs/quinn`, `https://github.com/hyperium/h3` |
| License | `MIT OR Apache-2.0` (`h3`/`h3-quinn`/`bytes`: `MIT`, `http`: `MIT OR Apache-2.0`, `quinn`: `MIT OR Apache-2.0`) |
| Purpose | Independent inbound HTTP/3 & QUIC adapter (`QuinnH3Server`, `QuinnH3Provider`) with TLS 1.3, ALPN `h3`, flow control, cancellation, graceful shutdown, and HTTP/3 -> HTTP/1.1 upstream forwarding. |
| Scope | Opt-in `http3-quinn` feature in `crates/taiz-network/src/http3_quinn.rs`; zero public leakage of `quinn`/`h3`/`h3-quinn`/`tokio` types. |
| Alternatives evaluated | `cloudflare/quiche` (`BSD-2-Clause` + BoringSSL native C/C++ toolchain), `s2n-quic` (`Apache-2.0`). |
| Security note | `enable_0rtt = false` strictly enforced by default; outbound HTTP/3 remains separate and disabled (`outbound_supported = false`). |
| Decision | **Wrap (feature-gated)** |

### 8. `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, `tracing-opentelemetry` (`WP-012` feature `otlp`)

| Field | Required information |
|---|---|
| Name | `opentelemetry = "=0.27.1"`, `opentelemetry_sdk = "=0.27.1"`, `opentelemetry-otlp = "=0.27.0"`, `tracing-opentelemetry = "=0.28.0"` |
| Upstream | `https://github.com/open-telemetry/opentelemetry-rust` |
| License | `Apache-2.0` |
| Purpose | Real OTLP HTTP-proto binary trace and metric export (`OtlpTelemetryHandle`) with configurable sampling, resource attributes, bounded flush, and graceful shutdown. |
| Scope | Opt-in `otlp` feature in `crates/taiz-observability/src/otlp_exporter.rs` (composition root only; libraries never initialize providers). |
| Note | OTLP **logs** export and `metrics-exporter-prometheus` are not enabled; Prometheus scraping is served directly via bounded std `PrometheusHttpServer` reusing `AtomicMetricsRegistry` (single metrics registry, zero duplicate system). |
| Decision | **Wrap (feature-gated, composition root only)** |

### 9. `lru`, `parking_lot`, `httpdate`, `sha2` (`WP-014` / `WP-015` — `taiz-cache`)

| Field | Required information |
|---|---|
| Name | `lru = "=0.18.5"`, `parking_lot = "=0.12.5"`, `httpdate = "=1.0.4"`, `sha2 = "=0.10.9"`, `bytes = "=1.12.2"`, `http = "=1.6.0"` |
| License | `MIT` (`lru`, `httpdate`), `MIT OR Apache-2.0` (`parking_lot`, `sha2`, `bytes`, `http`) |
| Purpose | O(1) LRU victim ordering (`taiz-cache::eviction::lru`), low-overhead `RwLock`/`Mutex`/`Condvar`, RFC 9110 HTTP-date parsing/formatting, SHA-256 deterministic cache key & disk-envelope integrity checksums, zero-copy `Bytes` body sharing, and standard `http::HeaderMap`. |
| Scope | `crates/taiz-cache` (zero `pingora` or `tokio` coupling). |
| Alternatives evaluated | `pingora-cache::memory::MemCache` (test-only, unbounded, leaks Pingora types); `redis` (deferred — not cached locally and must remain optional). |
| Security note | `unsafe_code = "forbid"` preserved across `taiz-cache`; disk filenames derive exclusively from SHA-256 hex digests; raw keys/URLs never appear in logs or metric labels. |
| Decision | **Adopt** |

### 10. `redis` (`taiz-cache` feature `redis`, `WP-015` L2 distributed cache)

| Field | Required information |
|---|---|
| Name | `redis = "=1.8.6"` (`default-features = false`) |
| Upstream | `https://github.com/redis-rs/redis-rs` |
| License | `BSD-3-Clause` |
| Purpose | Optional external L2 distributed cache provider (`RedisCacheStore`) with bounded timeouts, real `SET EX` TTL, namespace prefixing, SHA-256 `TZCH` envelope integrity verification, and redacted URL diagnostics. |
| Scope | Opt-in `redis` feature in `crates/taiz-cache/src/providers/redis.rs`; Taiz builds and runs completely without Redis. |
| Decision | **Wrap (feature-gated)** |

### 11. `wasmtime` (`WP-018` — `crates/taiz-extensions-wasmtime`)

| Field | Required information |
|---|---|
| Name | `wasmtime = "=52.0.1"` (`default-features = false`, `features = ["cranelift", "runtime", "std", "wat"]`) |
| Upstream | `https://github.com/bytecodealliance/wasmtime` |
| License | `Apache-2.0 WITH LLVM-exception` |
| MSRV | `1.98.0` (compatible with workspace `rustc 1.100.0`) |
| Purpose | Sandboxed WebAssembly extension runtime enforcing default-deny host capabilities, memory limits, fuel budgets, and epoch deadline interruption. |
| Scope | Private to `crates/taiz-extensions-wasmtime/src/runtime.rs`; zero `wasmtime` types leak into public contracts. WASI, `threads`, `async`, and `component-model` intentionally disabled in MVP. |
| Decision | **Wrap (isolated crate)** |

## Deferred & evaluated dependencies

- `notify` (OS `inotify` watcher behind `taiz-config::watcher`; zero-dependency polling fallback with debounce and atomic-rename tolerance is implemented and tested).
- `hickory-resolver` (async DNS wire resolver behind `taiz-network::dns::DnsResolver`; non-blocking `SystemDnsResolver` + bounded TTL/negative/single-flight `CachingDnsResolver` is implemented and tested).
- `pingora-rustls` / `x509-parser` (direct Pingora TLS integration; real standalone TLS/mTLS/rotation is verified via `taiz-network::tls_rustls`).
- `figment`, `config`, `validator`, `schemars` (evaluated in `WP-011`; not adopted to avoid redundant dependencies alongside `serde` + `toml_edit`).
