# Work package index

## Rules

- A package is executable only when its prerequisites are Accepted.
- `Ready` means prerequisites and contracts are available.
- Parallel execution is optional, never mandatory.
- Packages that touch the same files or shared contracts must be serialized unless
  ownership and integration are explicitly coordinated.
- Any change to package scope or shared contracts requires a documented proposal.

## Domain 01 packages

| ID | Name | Prerequisites | Initial status |
|---|---|---|---|
| WP-001 | Project Foundation | None | Ready |
| WP-002 | Domain Models & Contracts | WP-001 | Not Started |
| WP-003 | Runtime Lifecycle | WP-001, WP-002 | Not Started |
| WP-004 | Proxy Engine Abstraction | WP-002 | Not Started |
| WP-005 | Pingora Integration | WP-004 | Not Started |
| WP-006 | HTTP Proxy Pipeline | WP-005 | Not Started |
| WP-007 | Routing & Upstream Registry | WP-002, WP-006 | Not Started |
| WP-008 | Load Balancing | WP-007 | Not Started |
| WP-009 | Health & Resilience | WP-007, WP-008 | Not Started |
| WP-010 | TLS & Connection Management | WP-005 | Not Started |
| WP-011 | Runtime Configuration & Hot Reload | WP-002, WP-003 | Not Started |
| WP-012 | Observability Integration | WP-002, WP-006 | Not Started |
| WP-013 | Integration & Production Validation | WP-006 through WP-012 | Not Started |

## Parallelization guidance

WP-002 and WP-004 are not parallel because WP-004 consumes WP-002 contracts.
After WP-005 is accepted, WP-007 and WP-010 may be independently implementable if
their file ownership is disjoint. WP-011 and WP-012 can be developed independently
once their prerequisites are accepted, subject to contract stability.

This is a planning guide, not a requirement to use multiple agents.
