# WP-009 Dependency Review

No new dependency is approved by this package. Reuse existing workspace runtime, clock/time, synchronization and telemetry abstractions.

Before adding async scheduling, timers, metrics, RNG/jitter or synchronization crates:
- inspect workspace versions, feature flags and MSRV;
- justify why existing dependencies/std are insufficient;
- record exact version;
- review direct and relevant transitive licenses;
- review maintenance and security advisories;
- document enabled features and replacement strategy;
- submit an approved Decision Proposal.

Do not introduce a second async runtime or parallel networking/TLS stack for probes.
