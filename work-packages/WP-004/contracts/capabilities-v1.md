# Capability Model Contract v1

## Initial capability areas
HTTP/1.1, HTTP/2, HTTP/3, TLS termination, TLS passthrough, TCP proxy, UDP proxy, graceful shutdown/draining, runtime snapshot replacement and listener reconfiguration. This is a roadmap baseline, not a claim that the first adapter supports all items.

## Support states
Each capability is Supported, Unsupported or Conditional. Conditional support includes typed condition/detail data that can be evaluated deterministically. Human-readable explanation may supplement but cannot replace machine-readable conditions.

## Requirements
A requirement is Required or Optional. Required absence or unmet conditions fail compatibility validation. Optional absence does not block startup.

## Determinism
Negotiation must not depend on insertion order. If multiple requirements fail, return a deterministic ordered collection or a deterministic first failure; document the chosen policy.

## Truthfulness
Report what the selected adapter build and active configuration actually provide. Do not infer support solely from upstream documentation or Cargo feature names.

## Extensibility
Adding capabilities must not require changing domain models or leaking engine-specific types. Avoid an unbounded stringly-typed registry in v1.
