# WP-004 Dependency Review

No new dependency is expected. Prefer standard-library types and existing workspace conventions.

If a dependency is proposed, submit a decision proposal first with exact crate/version, purpose, alternatives, declared and resolved transitive licenses, MSRV/edition impact, maintenance/security review, normal-vs-dev impact and replacement strategy.

Do not add an async runtime or `async-trait` merely for convenience. If async object safety becomes necessary, compare native async traits, boxed futures and a narrowly scoped helper dependency.
