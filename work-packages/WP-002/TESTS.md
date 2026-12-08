# Test plan — WP-002

## Prerequisite
Verify WP-001 is Accepted and its toolchain/workspace instructions are available.

## Required workspace checks
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check --workspace --all-targets --all-features
```

## Unit-test matrix

### Identifiers
- Valid construction and invalid/empty values according to documented rules.
- Different ID types cannot be interchanged at compile time.
- Equality and ordering semantics.

### Hosts and endpoints
- IPv4 and IPv6 literals.
- Valid and malformed DNS hostnames.
- Case normalization and trailing-dot behavior.
- Ports 1 and 65535 accepted; 0 and values above 65535 rejected.
- Construction does not perform DNS/network operations.

### Routes
- Specific-host and host-agnostic matches.
- `/`, `/api`, and nested prefixes.
- Empty/malformed prefix behavior.
- Explicit and unrestricted methods.
- Case sensitivity and trailing-slash behavior.
- Deterministic precedence.
- Ambiguous duplicate rules rejected.

### Upstream groups
- One and multiple backends accepted.
- Empty group rejected.
- Duplicate backend IDs rejected.
- Duplicate endpoint policy matches documentation.
- Missing route target rejected by aggregate validation.

### Errors
- Each validation failure has a typed variant or stable inspectable code.
- Display messages are useful.
- Tests never parse error strings to identify variants.

## Evidence
Record OS/architecture, Rust versions, exact commands, exit codes, test counts,
skipped tests, dependencies and license evidence in `HANDOFF.md`.
