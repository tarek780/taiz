# pingora-adapter-v1 — Adapter Boundary Contract

This document constrains the adapter implementation. WP-004 remains the authoritative engine interface; this file does not replace or duplicate it.

## Ownership

- Product-owned: engine contract, runtime generation, runtime snapshot/handle, capability vocabulary, product error model, engine lifecycle state.
- Adapter-owned/private: Pingora Server, Pingora Service, ProxyHttp implementation, Session, HttpPeer, Pingora errors, listener internals, Pingora-specific configuration.

## Boundary rules

1. Public callers interact only through WP-004 types.
2. Pingora objects are constructed, used, and destroyed inside the adapter boundary.
3. Conversion from product types to Pingora types is explicit and fallible.
4. Conversion from Pingora failures to product errors is explicit and stable.
5. No `Any`, stringly typed escape hatch, or public opaque Pingora wrapper may be used to bypass the boundary.
6. The adapter may hold a WP-003 runtime lease/handle; it may not own runtime publication.
7. The adapter may cache derived private configuration only when it is tied to a specific runtime generation and has clear invalidation/lifetime semantics.

## Minimal smoke service

A private `ProxyHttp` implementation may forward to one explicitly configured local fixture upstream solely to prove the Pingora service host. It is not a product routing implementation and must not be exported as a stable API.

## Lifecycle mapping

The adapter must document a mapping table from each WP-004 lifecycle operation/state to the exact Pingora operation, thread/task owner, readiness signal, and failure/shutdown behavior. Where there is no exact Pingora equivalent, the mapping must state the limitation and either:

- implement a safe adapter-owned bridge that preserves WP-004 guarantees; or
- submit a Decision Proposal before changing any accepted guarantee.

## Capability truth table

For every WP-004 capability, record one of Supported / Unsupported / Conditional with conditions and test evidence. The table must describe the Taiz adapter, not the theoretical maximum of Pingora.
