# WP-018 — Events & Management Streaming API

**Status:** Planned  
**Depends on:** WP-014, WP-017  
**Blocks:** Live SDK features and operational interfaces

## Objective

Provide a versioned event and streaming interface so management clients can observe state changes and long-running operations without polling every resource continuously.

## Scope

- Event envelope and schema versioning.
- Subscription and filtering.
- Streaming transport (SSE and/or gRPC streaming, selected by use case).
- Authentication and authorization.
- Resume/reconnect semantics.
- Backpressure and bounded delivery.
- Event retention/replay policy where required.
- Long-running operation updates.

## Non-goals

- Replacing the Observability pipeline or OTLP.
- Guaranteeing durable delivery unless backed by an explicit persistence design.
- Broadcasting every internal trace/log as a management event.
- Using an unbounded in-memory event queue.

## Requirements

- Define a stable event envelope with event ID, type, schema version, timestamp, source/resource identity, and safe payload.
- Distinguish operational state events from telemetry traces and metrics.
- Define event ordering guarantees and their scope.
- Define at-most-once, at-least-once, or best-effort semantics honestly.
- Support filtering by authorized resource/type.
- Authenticate and authorize subscriptions.
- Define reconnect and resume behavior.
- Use bounded queues and explicit slow-consumer behavior.
- Do not let slow clients block Control Plane or Data Plane work.
- Define which events are ephemeral and which require durable replay.
- Avoid exposing secrets or sensitive payloads.
- Support long-running operation progress and completion.

## Tests

- Schema compatibility.
- Authentication and resource authorization.
- Filtering.
- Reconnect and resume.
- Duplicate/out-of-order event handling.
- Slow consumer and queue saturation.
- Disconnect cleanup.
- Long-running operation lifecycle.
- No impact on proxy request path.

## Acceptance

- Event semantics and durability guarantees are explicit.
- Streaming is versioned, authorized, and bounded.
- Slow consumers are isolated.
- SDK integration contract is documented.

## Deliverables

Event schema, streaming endpoints, tests, docs, and client examples.
