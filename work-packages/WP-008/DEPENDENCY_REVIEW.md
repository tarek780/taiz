# WP-008 Dependency Review

## Initial position
No new dependency is required for Round Robin and Weighted Round Robin. Prefer standard library and existing workspace dependencies.

## Randomness
Before adding an RNG crate:
1. inspect existing workspace dependencies and Rust MSRV;
2. evaluate approved existing/std options;
3. document production entropy requirements and failure behavior;
4. pin exact version if a new crate is justified;
5. review crate and relevant transitive licenses, maintenance, security advisories, and features.

Tests must inject a deterministic source regardless of production implementation.

## Hashing
Consistent Hash is optional and requires a separate decision on stable hash behavior, key semantics, compatibility across versions, and license review. A hash change can remap traffic.

## Required record for any dependency
Crate/exact version, purpose, alternatives, direct and relevant transitive licenses, maintenance/security status, enabled features/MSRV impact, replacement strategy, and approved Decision Proposal.

Do not add dependencies solely for abstraction convenience.
