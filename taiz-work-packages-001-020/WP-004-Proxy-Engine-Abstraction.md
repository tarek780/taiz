# WP-004 — Proxy Engine Abstraction

**Status:** Specification/implementation status must be verified; a specification ZIP alone is not proof of implementation.  
**Depends on:** WP-002, WP-003  
**Blocks:** WP-005 and future engine adapters

## Objective

Define the narrow engine-neutral boundary between Taiz's product/runtime model and a proxy execution engine. Pingora is the initial engine, not the owner of Taiz's architecture.

## Scope

- Engine lifecycle abstraction.
- Capability description.
- Engine configuration boundary.
- Runtime generation handoff.
- Listener/service registration boundary.
- Engine health and shutdown reporting.
- Error translation at adapter boundaries.
- Test doubles for engine-independent components.

## Non-goals

- Reimplementing proxy functionality.
- Exposing every underlying engine API.
- Building a plugin ABI.
- Requiring multiple engines in the MVP.

## Requirements

- Do not expose `pingora::Session`, `HttpPeer`, Pingora service types, or other engine-specific types in public domain contracts.
- Keep the abstraction as small as possible; do not design a speculative universal proxy framework.
- Model capabilities explicitly so unsupported features are not silently accepted.
- Define startup, readiness, graceful shutdown, and failure semantics.
- Define how a runtime generation is supplied to an engine.
- Keep engine-specific configuration and conversions inside adapters.
- Define how engine errors map to Taiz error categories while preserving diagnostic sources.
- Ensure the abstraction does not force unnecessary allocation or dynamic dispatch on hot paths without measurement.

## Tests

- Engine lifecycle conformance using a fake engine.
- Capability negotiation and unsupported-feature behavior.
- Startup and shutdown failure behavior.
- Runtime generation handoff.
- Error translation and source preservation.
- No engine-specific type leakage in public APIs.

## Acceptance criteria

- Engine boundary is narrow, documented, and testable.
- Pingora can be integrated without contaminating domain contracts.
- Capability limitations are explicit.
- No speculative abstraction layers without a demonstrated use case.

## Deliverables

Engine contracts, capability model, fake implementation/tests, docs, and an ADR explaining the abstraction boundary.
