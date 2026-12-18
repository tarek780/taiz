# WP-004 — Proxy Engine Abstraction

**Purpose:** Define Taiz-owned, engine-neutral contracts between the product runtime and concrete proxy engines. Pingora is the first planned adapter, implemented in WP-005.

## Repository context
- Workspace packages include `taiz` and `taiz-domain`.
- `taiz-domain` owns domain models such as `DomainSnapshot` and `RuntimeGeneration`.
- `taiz` is the current home for product runtime components.
- WP-003 defines runtime snapshot publication and stable `RuntimeHandle` leases.
- Pingora must remain behind an adapter; its types must not leak into product-owned APIs.

## Prerequisite gate
Required: WP-001, WP-002 and WP-003 accepted. If any prerequisite is not `Accepted` in the repository's authoritative status files, implementation remains `Blocked`. Do not bypass this gate silently.

## Core rule
Build the smallest useful abstraction. Do not create a speculative generic plugin framework or implement the HTTP request/response pipeline here; that belongs to WP-006.

## Contents
- `SPEC.md`: objective, scope and acceptance.
- `TASK.md`: implementation instructions and file ownership.
- `TESTS.md`: automated test matrix.
- `STATUS.md`: initial state and prerequisite gate.
- `HANDOFF.md`: completion report template.
- `contracts/`: engine and capability contracts.
- `DEPENDENCY_REVIEW.md`: dependency policy.
