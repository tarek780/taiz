# WP-005 — Pingora Integration Adapter

**Status:** Ready for implementation, subject to prerequisite verification  
**Domain:** 01 — Proxy & Traffic Runtime  
**Target repository:** `https://github.com/tarek780/taiz`

## Purpose

Implement the first concrete engine adapter: connect the product-owned, engine-neutral proxy engine contract from WP-004 to Cloudflare Pingora. Pingora is an implementation detail behind the adapter. Product domain types, runtime lifecycle ownership, and public contracts remain product-owned.

This package is an implementation specification, not a claim that code has already been added to the repository.

## Read first

1. `AGENTS.md`
2. `ARCHITECTURE.md`, `DECISIONS.md`, `DEPENDENCY_REGISTRY.md`
3. The accepted WP-002, WP-003, and WP-004 packages **as committed in the target repository**
4. `SPEC.md`, `TASK.md`, `TESTS.md`, `contracts/pingora-adapter-v1.md`, and `DEPENDENCY_REVIEW.md`

The public GitHub README inspected while preparing this package still described the repository as having no Pingora integration. The implementation agent must inspect the actual checked-out branch and its work-package files; do not assume that public README or this ZIP is a substitute for repository state.

## Deliverables

- A concrete Pingora adapter implementing the exact accepted WP-004 contract.
- A minimal, explicitly limited HTTP proxy service sufficient to prove that Pingora can be hosted by Taiz. It must not implement WP-006 routing or policy behavior.
- Adapter and lifecycle tests, plus a local end-to-end smoke test using local fixture servers.
- Exact Pingora version, enabled features, license, and transitive dependency review recorded in the repository dependency registry.
- Updated work-package status and handoff evidence.

## Non-goals

No production request pipeline, routing engine, load balancer, health checks, cache, TLS management policy, configuration parser, dynamic listener reconfiguration, HTTP/3, WASM, Kubernetes integration, UI, or management API.
