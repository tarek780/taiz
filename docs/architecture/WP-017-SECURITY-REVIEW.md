# WP-017 — HTTP/3 Security Review

**Date:** 2027-01-02  
**Status:** Complete

| Threat | Mitigation Implemented | Residual Risk |
|---|---|---|
| UDP flood / connection exhaustion | `max_active_connections` cap (default `1024`) with `connecting.refuse()` + `Http3RuntimeStats::rejected_connections` | Host firewall/rate-limiting still recommended at edge |
| Stream exhaustion | `max_concurrent_bidi_streams` (`100`) & `max_concurrent_uni_streams` (`16`) configured on `quinn::TransportConfig` | None beyond operator misconfiguration |
| QPACK / header bomb | `qpack_max_table_capacity` (`4096`), `max_header_count` (`128`), `max_header_bytes` (`64 KiB`) -> `431` | None |
| Large request body DoS | `max_request_body_bytes` (`10 MiB` default) -> `413` before buffering further | Bounded per-request memory |
| 0-RTT replay attacks | `enable_0rtt = false` strictly enforced; enabling returns `UnsupportedCapability` | None (disabled) |
| TLS downgrade / invalid certs | TLS 1.3 exclusively, ALPN `h3` required, `verify_cert = true` / `verify_hostname = true` defaults | None |
| Key/secret leakage | `RedactedPrivateKey` & `RotatingCertResolver`; no headers/queries/keys logged or used as metric labels | None |
| `unsafe` code | Workspace lint `unsafe_code = "forbid"` preserved across all crates | None |
| Alt-Svc poisoning / blackhole | `format_alt_svc_header` returns `None` when disabled or unhealthy | None |
