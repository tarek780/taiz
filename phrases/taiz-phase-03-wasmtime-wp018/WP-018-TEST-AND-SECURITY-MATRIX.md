# WP-018 — Test and Security Matrix

هذه المصفوفة مكملة للخطة الرئيسية. سجّل الأمر والنتيجة الفعلية لكل اختبار؛ وجود test في source لا يعني نجاحه.

## A. Test matrix

| ID | المجال | السيناريو | الدليل المطلوب |
|---|---|---|---|
| T01 | Manifest | manifest صحيح | parsed + validated |
| T02 | Manifest | version مفقود/غير مدعوم | rejection واضح |
| T03 | Manifest | duplicate extension ID | rejection |
| T04 | ABI | version متوافق | load succeeds |
| T05 | ABI | version غير متوافق | reject before invocation |
| T06 | Runtime | compile/instantiate Wasm حقيقي | Wasmtime execution |
| T07 | Runtime | invoke guest | output صحيح |
| T08 | Capability | capability مسموحة | operation succeeds |
| T09 | Capability | capability غير معلنة | denied |
| T10 | Host API | malformed input | bounded error, no panic |
| T11 | Resources | memory limit exceeded | safe termination |
| T12 | Resources | fuel exhausted | bounded trap/error |
| T13 | Resources | deadline exceeded | interruption verified |
| T14 | Resources | concurrency limit exceeded | bounded rejection |
| T15 | Isolation | guest trap | host remains healthy |
| T16 | Isolation | malformed output | reject safely |
| T17 | Lifecycle | unload with inflight calls | drain semantics |
| T18 | Reload | replacement fails | old version remains active |
| T19 | Reload | replacement succeeds | atomic activation |
| T20 | Concurrency | parallel invocations | no state leakage |
| T21 | Pipeline | real hook integration | observable behavior change |
| T22 | Protocol | extensions disabled | HTTP/1.1 + HTTP/2 regressions |
| T23 | Protocol | HTTP/3 if supported in Phase 02 | HTTP/3 regression |
| T24 | Observability | trap/denial/timeout | trace + metric + redaction |
| T25 | Config | invalid limits/paths | validation rejects |
| T26 | Config | invalid reload | last-known-good preserved |
| T27 | Offline | offline build/test | exact result and blockers |
| T28 | Performance | baseline/no-op/real hook | reproducible measurements |

## B. Security checklist

### Guest isolation
- [ ] No raw pointers or host object references cross ABI.
- [ ] No unrestricted WASI filesystem/network access.
- [ ] No environment/process access by default.
- [ ] No guest-created threads/processes.
- [ ] Guest trap cannot panic host.

### Resource exhaustion
- [ ] Memory cap enforced.
- [ ] Fuel/instruction budget enforced.
- [ ] Deadline interruption verified.
- [ ] Invocation/instance concurrency bounded.
- [ ] Input/output/header sizes bounded.
- [ ] Queues bounded.
- [ ] Compilation/cache resource usage bounded.

### Host API
- [ ] Default-deny capabilities.
- [ ] Authorization checked on every privileged call.
- [ ] No confused-deputy path.
- [ ] No secret exposure by default.
- [ ] No arbitrary logging/telemetry injection.
- [ ] No auth/security policy bypass.

### Supply chain
- [ ] Wasmtime advisories reviewed.
- [ ] Direct/transitive licenses reviewed.
- [ ] Cargo.lock updated.
- [ ] Artifact digest/integrity policy enforced.
- [ ] Signature claims match actual implementation.
- [ ] Path traversal/symlink risks reviewed.
- [ ] Untrusted precompiled artifacts handled safely.
- [ ] unsafe/FFI boundaries reviewed.

### Proxy correctness
- [ ] Header names/values validated.
- [ ] Hop-by-hop headers protected.
- [ ] Protocol framing cannot be changed by unauthorized hooks.
- [ ] Cache key/cacheability effects documented.
- [ ] Trace context cannot forge trusted identity.
- [ ] Extension failure policy cannot weaken authentication.

## C. Required commands

```bash
rustc --version
cargo --version
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo doc --workspace --no-deps
cargo tree -d
cargo tree -i wasmtime
```

If the environment supports offline mode:

```bash
cargo check --workspace --all-targets --offline
cargo test --workspace --offline
```

استخدم اسم crate الفعلي الذي اختاره ADR عند فحص dependency tree. لا تكتب PASS إذا تم skip أو لم ينفذ الأمر.

## D. Severity

- **Critical:** sandbox escape، arbitrary host access، auth bypass، memory unsafety، compromise للـproxy process.
- **High:** resource exhaustion غير محدود، cross-request data leakage، isolation broken، reload يسبب outage.
- **Medium:** lifecycle/error semantics أو telemetry/compatibility defects.
- **Low:** documentation أو diagnostics غير الحرجة.

Critical/High يجب إصلاحها وإعادة اختبارها قبل القبول. Medium تحتاج disposition صريحًا. Low يمكن قبولها فقط مع follow-up موثق.

## E. Final evidence package

قدّم:
1. commit hash وGit dirty status.
2. Phase 02 acceptance report والقرار.
3. Rust/Cargo/Wasmtime versions.
4. مخرجات الأوامر كاملة.
5. mapping لكل T01–T28 إلى test name ونتيجة ودليل.
6. security checklist مع evidence.
7. defect register.
8. benchmark commands/raw results/environment.
9. implemented vs deferred vs unsupported.
10. قرار نهائي: `ACCEPTED` أو `ACCEPTED WITH EXPLICIT LIMITATIONS` أو `REJECTED — FIXES REQUIRED` أو `NOT VERIFIED — ENVIRONMENT BLOCKED`.

لا تعتبر checklist مكتملة بمجرد مراجعة source عندما يكون المطلوب runtime evidence.
