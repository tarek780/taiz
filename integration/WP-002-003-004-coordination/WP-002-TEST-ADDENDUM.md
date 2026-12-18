# WP-002 — Additional requirements and test addendum

The original WP-002 specification and test plan remain authoritative. The user previously supplied a broad Rust test suite covering IDs, generation, hosts/endpoints, routes, groups, snapshots, and errors. Preserve it; do not rewrite or delete it. This addendum closes likely gaps and clarifies acceptance.

## Additional requirements to verify

1. **ID type safety:** each ID type is a distinct public type. A RouteId must not be accepted where an UpstreamGroupId is required. Prefer compile-fail doctests for representative misuse; use `trybuild` only if the repository already uses it or a decision justifies the dependency.
2. **Generation boundaries:** generation is immutable and totally ordered; any `next`/increment operation has explicit overflow behavior and never wraps.
3. **Host representation:** IPv4 and IPv6 parsing must not misclassify DNS names. DNS validation must define ASCII/IDNA policy explicitly. Do not silently claim full IDNA support unless implemented and tested. No DNS lookup is permitted.
4. **Endpoint parsing:** reject userinfo, fragments, unexpected path/query components, missing/zero/out-of-range ports, malformed bracketed IPv6, and unsupported schemes if the API accepts a URI-like input. If construction uses separate fields, test the field constructor contract instead of inventing a URL parser requirement.
5. **PathPrefix:** preserve configured bytes and document validation only. Do not percent-decode, collapse slashes, or infer HTTP request matching semantics in this package.
6. **Method tokens:** validate according to the documented token grammar; preserve case if the contract says methods are case-sensitive. Empty method set means unrestricted only if that remains the documented contract.
7. **Route ambiguity:** test conflicts across host specificity, path length, method-specific versus unrestricted rules, identical rules, and overlapping method sets. Reject only conflicts that truly share precedence and can match the same request; do not over-reject distinct routes.
8. **Snapshot aggregate:** duplicate route IDs and group IDs are rejected; backend ID uniqueness is scoped to each group as documented; every route target resolves; output/iteration ordering is deterministic if promised by the API.
9. **Error stability:** test typed variants or stable codes directly, including uniqueness if codes are promised unique. Never identify an error by parsing `Display` text.
10. **Public API boundary:** domain public API and normal dependency tree contain no Pingora, Tokio, Hyper, or runtime synchronization dependencies.

## Required test groups

- Existing user's submitted tests: retain and rerun.
- Compile-time ID separation: compile-fail doctest or existing compile-fail harness.
- Host and endpoint boundary/property cases for documented grammar.
- Route precedence/conflict matrix with explicit expected accepted/rejected pairs.
- Snapshot aggregate reference and duplicate validation.
- Error variant/code assertions.
- Public API/dependency boundary review.

## Acceptance note

Do not add property-testing or compile-fail dependencies automatically. First check existing workspace tools. Any new dependency requires a short justification and license/transitive review. WP-002 is Accepted only when implementation and both v1 contract documents agree.
