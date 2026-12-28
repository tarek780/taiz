# WP-013 — Performance Benchmark Report

**Date:** 2026-12-28  
**Method:** Reproducible in-repo release tests (exact recorded outputs only; zero fabricated metrics).

## Measured `taiz-lb` Selection Latency (`--release`)

Command:
```bash
cargo test --manifest-path /home/tarek/Desktop/proxy/taiz/Cargo.toml -p taiz --test load_balancing --release --offline benchmark_load_balancing_representative_candidates_and_concurrency -- --nocapture
```

| Scenario | Pre-Refactor Baseline (`WP-008`) | Post-Extraction (`taiz-lb`, `0.1.3`) |
| --- | --- | --- |
| `rr@3` | `1t=173ns, 4t=720ns` | `1t=215ns, 4t=290ns` |
| `wrr@3` | `1t=193ns, 4t=361ns` | `1t=227ns, 4t=787ns` |
| `rand-sys@3` | `1t=132ns, 4t=246ns` | `1t=179ns, 4t=508ns` |
| `rr@16` | `1t=440ns, 4t=504ns` | `1t=1114ns, 4t=516ns` |
| `wrr@16` | `1t=475ns, 4t=502ns` | `1t=661ns, 4t=527ns` |
| `rand-sys@16` | `1t=163ns, 4t=201ns` | `1t=193ns, 4t=242ns` |
| `rr@100` | `1t=3561ns, 4t=1814ns` | `1t=2461ns, 4t=3020ns` |
| `wrr@100` | `1t=3679ns, 4t=2559ns` | `1t=5556ns, 4t=3253ns` |
| `rand-sys@100` | `1t=364ns, 4t=1041ns` | `1t=471ns, 4t=576ns` |

## Unmeasured / Blocked Benchmarks

- HTTP/2 vs HTTP/3 throughput / p50 / p95 / p99: **Not measured** (live `quinn`/`h3` crates absent offline).
- TLS handshake overhead: **Not measured** (live TLS provider feature absent offline).
- Live OTLP exporter overhead: **Not measured** (`opentelemetry*` crates absent offline).
