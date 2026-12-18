# Decision Proposals

Submit a Decision Proposal before changing an accepted contract or crossing a work-package boundary.

For WP-007, a proposal is mandatory if:
- path-prefix semantics are absent or ambiguous in WP-002;
- request authority normalization differs between WP-006 and WP-002;
- candidate ordering cannot be made deterministic under existing snapshot semantics;
- a new dependency or index structure is proposed;
- route matching requires fields not present in accepted domain contracts.

A proposal must include: context, exact ambiguity, options, compatibility impact, performance impact, tests, recommendation, and approval status.
