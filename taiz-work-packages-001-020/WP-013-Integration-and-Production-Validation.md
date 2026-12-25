# WP-013 — Integration & Production Validation

**Status:** Planned  
**Depends on:** WP-001 through WP-012 as applicable; all required predecessor WPs must be Accepted  
**Blocks:** Production release and broad integration work

## Objective

Validate the integrated Taiz system as a coherent product rather than a collection of individually passing crates.

## Scope

- End-to-end integration.
- Performance and capacity testing.
- Security validation.
- Failure and recovery testing.
- Configuration/reload validation.
- Operational readiness.
- Reproducible release verification.
- Known limitations and release gates.

## Non-goals

- Adding unrelated features during validation.
- Treating benchmark wins as proof of correctness.
- Claiming production readiness without documented operational evidence.

## Test environments

Define supported Linux distributions/kernel versions and reproducible test environments. Document container runtime assumptions and resource limits. Other platforms remain explicitly unsupported or experimental until validated.

## Functional integration tests

Cover:

- Inbound request to route to backend to response.
- Multiple routes and backend groups.
- LB algorithm behavior.
- Health and Circuit Breaker interaction.
- Retry and failover.
- Bulkhead and load shedding.
- Connection pooling and TLS.
- Configuration reload, LKG, rollback, and generation draining.
- Telemetry under normal and failed collector conditions.
- Graceful shutdown and restart behavior.

## Performance tests

Measure and publish:

- Throughput.
- p50/p95/p99 latency.
- CPU and memory.
- Connection establishment and reuse.
- Routing/LB overhead.
- Telemetry overhead.
- Reload impact.
- Backpressure behavior.
- Behavior under overload.

Use representative workloads and compare against a documented baseline. Record hardware, kernel, compiler, build flags, configuration, and test tool versions. Avoid unsupported comparisons.

## Security tests

- TLS verification and certificate handling.
- Authentication boundaries where implemented.
- Input and configuration validation.
- Resource exhaustion limits.
- Secret redaction.
- Dependency/license review.
- Fuzzing/property tests for parsers and critical contracts where appropriate.
- Dependency vulnerability scanning process.

## Failure tests

- Backend outage.
- DNS failure.
- Slow/stalled backend.
- Partial network failure.
- Collector outage.
- Runtime reload failure.
- Resource exhaustion.
- Process shutdown during active requests.
- Repeated failure/recovery and stale observations.

## Acceptance

- All required integration tests pass.
- Performance results and methodology are published.
- Security findings are resolved or explicitly accepted with owners.
- Supported platform matrix is clear.
- Operational procedures exist.
- No unresolved critical correctness issue remains.
- Release claims match tested capabilities.

## Deliverables

Test plans, automated integration suites, benchmark reports, security report, operational runbooks, supported-platform matrix, and release-readiness decision.
