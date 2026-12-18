# Proxy Engine Contract v1

## Ownership
Taiz owns this contract. Concrete adapters implement it. WP-005 supplies the first Pingora adapter. The contract must not depend on a concrete engine crate. RuntimeStore and snapshot publication remain owned by WP-003.

## Responsibilities
An adapter reports identity and actual capabilities, validates requested requirements, prepares against one immutable RuntimeHandle, starts only after successful preparation, reports lifecycle state and accepts a graceful shutdown request.

## Lifecycle
Minimum conceptual states: Created, Prepared, Running, ShutdownRequested, Stopped and Failed. A smaller representation is acceptable only if it preserves all required distinctions. Allowed transitions and repeated-call semantics must be explicit. Failed prepare/start must never be reported as success. A shutdown request does not prove that resources have drained.

## Runtime handle
Preparation receives one immutable RuntimeHandle. The adapter must not mutate it, replace it, or create a competing publication mechanism. Later runtime replacement integration is deferred until actual Pingora integration points are verified.

## Errors
Errors have stable machine-readable categories. Display text is for humans, not a programmatic contract. Concrete engine error types remain private to the adapter.

## Non-guarantees
The contract does not promise that every engine supports every protocol, that every capability is hot-reconfigurable, that shutdown is instantaneous, or that a shutdown request means all connections have drained.
