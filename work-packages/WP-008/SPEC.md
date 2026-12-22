# WP-008 Specification — Load Balancing Engine

## 1. Objective
Implement an engine-neutral, extensible backend-selection subsystem. Given a request context and the immutable backend candidates from WP-007, select exactly one backend according to a configured algorithm and return a typed result.

Adding or replacing algorithms must not require changing WP-006, WP-007, or the Pingora adapter.

## 2. Prerequisites
Before implementation, inspect the actual repository and verify:
- WP-001 through WP-007 are accepted in the repository.
- WP-007's actual candidate-set contract and implementation.
- WP-003's request-pinned snapshot and generation semantics.
- The actual configuration representation and available stable IDs.
- The planned WP-009 eligibility seam, if present.

Do not invent APIs from package descriptions. If a prerequisite is missing or incompatible, record a blocker and propose the smallest contract change.

## 3. Scope

### 3.1 Selection boundary
Input:
- immutable `UpstreamCandidates` from WP-007;
- stable upstream-group identity;
- typed algorithm identity and validated configuration;
- only request attributes explicitly required by the algorithm (for example, a stable hash key);
- request-pinned runtime generation/snapshot identity;
- algorithm state handle where required.

Output:
- selected `BackendId` and corresponding candidate;
- algorithm identity and optional bounded diagnostic metadata;
- typed failure for empty/no-eligible candidates or invalid input/configuration.

Do not clone the full runtime snapshot or reconstruct candidates from configuration.

### 3.2 Algorithm architecture
Provide a product-owned algorithm abstraction and static registry/factory:
- stable algorithm ID;
- validated typed configuration;
- explicit stateless/stateful/request-key requirements;
- selection operation over WP-007 candidates;
- typed errors.

Static Rust registration is sufficient initially. Do not implement dynamic loading, WASM, Marketplace, or a speculative plugin framework.

State ownership must be explicit. Do not use one global mutable cursor for unrelated upstream groups. Prefer per-upstream-group/per-algorithm-instance state. Do not hide state in Pingora session objects.

### 3.3 Initial built-in algorithms

**Required baseline**
1. **Round Robin:** cycle deterministically through the current ordered candidate set.
2. **Weighted Round Robin:** honor configured positive weights; document the exact algorithm and behavior when candidate sets or weights change.
3. **Random:** select from candidates using a production-appropriate random source, with an injectable deterministic source for tests.

**Optional only with accepted input contracts**
4. **Consistent Hash:** only with an explicit stable request-key contract and documented hash/ring compatibility.
5. **Least Connections:** only if trustworthy active-connection accounting and lifecycle updates already exist in accepted contracts.
6. **Least Response Time / latency-aware / adaptive:** defer until measurement quality, sampling, stale-data policy, and observability contracts are defined.

Do not claim an algorithm is supported merely because an enum variant exists.

### 3.4 Candidate eligibility
WP-007 supplies configured candidates. WP-008 selects among candidates it receives.
- WP-009 owns health and resilience eligibility.
- If WP-009 is not integrated, treat all supplied candidates as selectable; do not invent health checks.
- An empty candidate set returns a typed error.
- If WP-009 supplies an already-filtered empty set, do not silently restore excluded candidates.
- WP-008 does not implement retries, failover, circuit breakers, or probes.

### 3.5 Determinism and runtime generations
- Never depend on HashMap iteration order.
- Round Robin is deterministic for a fixed ordered candidate set and known initial state.
- Weighted behavior is deterministic for fixed state/configuration.
- Random tests inject a deterministic source; do not use flaky statistical assertions as correctness tests.
- Define state behavior when candidate membership/order/weights change between runtime generations.
- Do not reuse incompatible algorithm state across generations.
- In-flight requests must use the algorithm configuration/state view consistent with their pinned generation, according to WP-003.
- New generations may create fresh algorithm instances/state. Any migration requires explicit justification and tests.

### 3.6 Concurrency and performance
- Concurrent selections must be memory-safe and must not deadlock.
- Avoid one coarse lock across unrelated upstream groups.
- Do not promise strict fairness unless proven by tests.
- Keep selection bounded and free of blocking I/O.
- No DNS, network calls, connection creation, or Pingora calls.
- Benchmark before introducing lock-free structures, sharding, or complex state stores.

### 3.7 Extensibility
Adding a built-in algorithm should require implementing the contract, validating its configuration, registering it, and passing shared conformance tests. It must not require changes to WP-006 request execution or WP-007 route matching.

## 4. Errors
Use product-owned typed errors consistent with WP-002. Cover as applicable:
- no candidates / no eligible candidates;
- unknown algorithm;
- invalid configuration or weight;
- missing required request key;
- incompatible state/generation;
- internal algorithm failure.

Do not expose Pingora, Tokio, RNG-crate, or lock implementation errors publicly.

## 5. Non-goals
- Health checks, health state, circuit breakers, retries, failover (WP-009).
- DNS, TLS, sockets, connection pools, connection establishment (WP-010).
- Route matching and upstream group resolution (WP-007).
- HTTP parsing/forwarding (WP-006).
- Traffic splitting, mirroring, A/B, geo/header/cookie policies (later traffic-policy scope).
- WASM or external plugins.
- UI, AI, control-plane API, distributed coordination.
- Least-connections/latency algorithms without accepted source-data contracts.

## 6. Dependencies
No new dependency is expected for Round Robin and Weighted Round Robin. For Random or hashing, inspect existing workspace/std options first. Any new crate requires exact version, alternatives, license and relevant transitive license review, maintenance/security review, and a Decision Proposal.

## 7. Deliverables
1. Algorithm abstraction and static registry/factory.
2. Typed selection input/result/error contracts.
3. Round Robin, Weighted Round Robin, and Random.
4. Validated configuration and explicit state ownership.
5. Shared algorithm conformance tests.
6. WP-007 and WP-009 integration seams.
7. Benchmark results or a documented reason to defer.
8. Complete handoff.

## 8. Acceptance criteria
- Prerequisites verified from repository source.
- WP-007 candidate contract consumed without duplicate domain models.
- All three baseline algorithms pass conformance tests.
- Invalid/zero/overflowing weights handled as documented.
- Random tests deterministic and non-flaky.
- Candidate/generation changes do not reuse invalid state.
- Concurrent selection tests pass.
- No health, retry, failover, DNS, connection, or Pingora behavior leaks into WP-008.
- No dependency added without review and approval.
- API/docs/fmt/clippy/unit/integration/workspace CI pass.
- Architecture review and handoff complete.
