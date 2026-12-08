# WP-003 Dependency Review

## Candidate: arc-swap
- Candidate version reviewed: `1.9.5`.
- Purpose: atomically publish/read an `Arc<DomainSnapshot>` in a read-mostly, write-seldom runtime.
- License declared by docs.rs: `MIT OR Apache-2.0`.
- Documented normal runtime dependency: `rustversion ^1`.
- Candidate resolved transitive version to verify from Cargo.lock: `rustversion 1.0.23`.
- `rustversion` declares `MIT OR Apache-2.0`.
- Do not enable optional `serde` unless separately justified.
- Do not add arc-swap development dependencies to the product's normal dependency graph.

## Evidence reviewed
- arc-swap 1.9.5 docs.rs package metadata and API documentation.
- arc-swap documentation describes atomic `Arc` replacement and read-mostly access.
- rustversion 1.0.23 docs.rs metadata.

## Required before adoption
1. Verify exact package metadata against the actual crates.io package resolved by Cargo.
2. Inspect Cargo.lock and `cargo tree -p taiz -e normal`.
3. Verify all resolved normal/transitive dependency licenses.
4. Check maintenance and security advisories at implementation time.
5. Record exact resolved versions and evidence in `DEPENDENCY_REGISTRY.md`.
6. Use Cargo.lock to preserve the actual resolution.

## Decision
`arc-swap` is the preferred candidate for WP-003, subject to mandatory repository dependency review. This document does not replace the dependency registry or approve future version upgrades.

## Replacement strategy
Keep `ArcSwap` private behind RuntimeStore. Replacing it later should require changes only to RuntimeStore internals and performance/concurrency tests; public RuntimeHandle and publication contracts remain stable.
