# WP-011 — Review Report (Runtime Configuration & Hot Reload)

**Date:** 2026-12-28  
**Crate:** `crates/taiz-config` (`taiz::config`)  
**Status:** **`Review Required`**

| Criterion | Status | Evidence |
| --- | --- | --- |
| Atomic publication | Implemented and tested | `ConfigManager` uses `ArcSwap<ConfigGeneration>` + writer mutex (`config_lifecycle.rs`) |
| Last Known Good (LKG) | Implemented and tested | Invalid TOML, unknown fields, unsupported version, and partial writes preserve active generation |
| Rollback | Implemented and tested | `rollback_to` publishes retained config as a new monotonic generation; evicted history returns `RollbackUnavailable` |
| Concurrent updates | Implemented and tested | Writer mutex + optimistic concurrency `expected_generation` (`GenerationConflict`) |
| Runtime Generation consistency | Implemented and tested | `pinned_gen1` retains v1 routes across live v2 reload (`config_lifecycle.rs` & `wp013_end_to_end.rs`) |
| Restart-required classification | Implemented and tested | `diff_configs` classifies `worker_threads` and listener bind/protocol changes as `RestartRequired` |
| Staged replacement classification | Implemented and tested | `pool`, `service_name`, and non-bind listener/upstream TLS changes classified as `StagedReconfiguration` |
| Secret handling | Implemented and tested | `RedactedSecretValue` redacts `Debug`; `..` path traversal rejected on `SecretReference::File` and `TomlFileSource` |
| File watcher behavior | Implemented and tested (polling) | `ConfigFileWatcher` debounces and tolerates transient atomic-rename ENOENT (`notify` deferred) |

## Notes / Limitations

- Direct automatic listener rebinding/restart orchestration is intentionally classified (`RestartRequired`) rather than mutating bound sockets in-place.
- `notify` OS inotify watcher remains deferred behind `ConfigFileWatcher`.
