# Decision Proposals

Approval is required before:
- setting default passive-failure status codes;
- changing idempotency/replay safety assumptions;
- adding probe transport or duplicate DNS/TLS/socket stack;
- changing half-open concurrency or breaker epoch semantics;
- introducing distributed/shared health state;
- adding retry-budget dependency or global contention point;
- allowing retries after response commit;
- changing state retention/migration across generations.

Each proposal includes context, options, compatibility, security, performance, tests, dependency/license implications, recommendation and approval status.
