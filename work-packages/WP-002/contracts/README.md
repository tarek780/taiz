# Domain contracts

This directory contains product-owned, engine-independent contracts implemented by
`crates/taiz-domain` (`taiz-domain` v0.1.0, re-exported as `taiz::domain`).

- `domain-v1.md`: identifiers, host/port/endpoint, route, upstream group, generation, precedence, and aggregate validation.
- `error-model-v1.md`: structured validation error contract (`DomainError` and `DomainErrorCode`).

These documents match the Rust public API in `crates/taiz-domain`. Engine-specific details do not belong here. Contract changes require corresponding tests and a reviewed change proposal.
