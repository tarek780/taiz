# Decision proposals for WP-005

Create a separate proposal for any change to accepted architecture/contracts, including:

- WP-004 lifecycle cannot be mapped safely to Pingora's Server/service lifecycle.
- A dedicated owner thread or additional runtime is required and changes process/runtime ownership.
- A capability must be redefined because Pingora cannot provide the accepted semantics.
- A separate crate or new dependency is required for a material boundary reason.
- A TLS provider or feature choice changes project-wide security/platform commitments.

A proposal must state the current decision, evidence, alternatives, impact on existing contracts, migration plan, tests, and rollback. Do not make the change silently.
