# WP-015 — Advanced Cache Providers, Distributed Cache & Operations

**Phase:** 01 — Cache Platform  
**Depends on:** WP-014 accepted  
**Goal:** توسيع Cache Platform بمزودات L2/L3 اختيارية، كاش موزع، custom providers، invalidation/revalidation متقدمة، وعمليات تشغيل وإدارة آمنة، مع إبقاء L1 والـcore contracts مستقلين عن مزود بعينه.

---

## 1. Pre-implementation audit

راجع WP-014 implementation ونتائج اختباره. لا تكرر العقود ولا تنشئ abstraction ثانية. اكتب `WP-015-CACHE-PROVIDER-AUDIT.md` يحدد:
- ما الذي ينفذ فعلياً في WP-014.
- أي provider APIs أو Pingora capabilities قابلة لإعادة الاستخدام.
- توافق Redis clients المرشحة مع Tokio والإصدارات المثبتة.
- خيارات disk persistence (مثل embedded KV/SQLite/rocksdb أو بدائل أخرى) حسب الترخيص والصيانة والـoperational cost.
- consistency model وfailure model.
- ما إذا كان distributed cache يستحق وجوده في data path أم يقتصر على coordination/metadata.
- benchmark plan ومخاطر latency.

لا تضف عدة backends لمجرد العدد. يجب أن يكون لكل backend use case وقرار موثق.

## 2. Provider architecture

حافظ على عقود مستقرة من WP-014، مع provider interface يغطي العمليات اللازمة فعلاً:
- get/read entry.
- put/write entry.
- delete/invalidate.
- batch invalidation عند الحاجة.
- metadata/TTL.
- health/capabilities.
- graceful close/shutdown.
- cancellation and timeout behavior.

لا تجعل trait ضخماً يجمع كل الاحتمالات. استخدم capability interfaces أو extension traits عند اختلاف القدرات. عرّف بوضوح:
- atomicity guarantees.
- ordering guarantees.
- TTL precision.
- maximum object size.
- whether body streaming is supported.
- whether provider is local/distributed/persistent.
- behavior on partial failures.

يجب أن تكون الأخطاء typed، مع تمييز transient/permanent/timeout/capacity/corruption/unavailable.

## 3. L2 distributed provider

نفّذ Redis provider فقط بعد تثبيت ADR يبرر الاختيار. استخدم client ناضجاً متوافقاً مع Tokio وراجع الترخيص والصيانة.

المتطلبات:
- key namespace/versioning لتجنب تصادم مشاريع أو tenants.
- TTL حقيقي على مستوى Redis.
- bounded payload size.
- serialization format versioned.
- حماية من cache poisoning وuntrusted payloads.
- timeout لكل operation وpool limits.
- reconnect/backoff bounded دون retry storm.
- TLS وcredential support عبر secret references من config، لا نصوص صريحة.
- لا تسجل connection strings أو credentials أو raw keys.
- circuit-breaker integration عبر الحدود الموجودة في `taiz-resilience` دون coupling داخلي.
- graceful degradation: عند Redis outage، يقرر policy هل bypass إلى upstream أو استخدام L1 stale data.
- منع stampede باستخدام آلية موزعة فقط إذا أثبتت الحاجة؛ leases/locks يجب أن تكون bounded ولها expiry، ولا تعتمد على lock دائم.
- وضّح هل L1 read-through يعمل مع L2، وكيف يتم promotion وinvalidation.
- لا تعد بأن L1/L2 متسقان تماماً إذا كانت semantics eventual.

لا تجعل Redis شرطاً لتشغيل Taiz؛ يجب أن يعمل المشروع بدون Redis.

## 4. L3 persistent/local provider

قيّم L3 disk-backed provider. لا تنفذه إلا إذا كانت هناك حاجة واضحة ونتائج benchmark تبرر تعقيده.

إذا نُفذ:
- حدد directory ownership وpermissions.
- تعامل مع disk-full وI/O errors وcorrupt entries.
- atomic write/rename حيث يلزم.
- versioned metadata and serialization.
- bounded disk quota وeviction.
- startup recovery لا يوقف proxy بسبب entry فاسد.
- cleanup آمن وshutdown flush policy.
- لا تفترض أن disk cache مشترك بين عدة processes دون locking/coordination موثق.
- لا تخزن secrets أو private responses.
- اختبر restart recovery وcorruption وdisk-full باستخدام filesystem test fixtures.

إذا لم يبرر القرار التنفيذ، وثّق سبب التأجيل ولا تضع provider وهمياً.

## 5. Custom provider SDK contract

صمم نقطة توسعة للمطورين لإضافة provider دون تعديل core:
- public, documented provider traits.
- capabilities discovery.
- lifecycle hooks.
- typed errors.
- config schema/validation integration.
- compatibility/version policy.
- examples لمزود in-memory test provider ومزود تجريبي واضح أنه غير production.
- conformance test suite قابلة لإعادة الاستخدام من implementers.

لا تخلط هذا مع Wasmtime plugin ABI؛ WP-018 مسؤول عن WASM extension runtime. Custom Rust provider contract لا يعني تحميل dynamic native libraries عشوائياً.

## 6. Invalidation and operations

أضف قدرات purge/invalidation:
- invalidate exact key.
- invalidate URL/variant family وفق semantics موثقة.
- invalidate by configured namespace/tag إذا كان مدعوماً.
- bounded bulk purge مع pagination/rate limit.
- dry-run/count preview إن كانت عملية purge إدارية.
- generation/version namespace strategy لتفادي مسح واسع synchronous.
- audit event لكل عملية إدارية دون تسجيل أسرار أو raw sensitive keys.

أضف stale/revalidation behavior:
- `stale-while-revalidate` وفق RFC 5861.
- `stale-if-error` وفق RFC 5861.
- background revalidation bounded ومحدود التزامن.
- conditional upstream requests باستخدام validators.
- حماية من revalidation stampede.
- لا تقدم stale response إذا كانت directives تمنع ذلك أو إذا كانت البيانات حساسة.
- وضح failure policy عند انتهاء stale window.

## 7. Tiering and policy

دعم ترتيب L1/L2/L3 بصورة صريحة:
- read path order.
- promotion rules.
- write-through/write-back/read-through policy إذا كانت مطلوبة.
- invalidation propagation.
- behavior when one tier is down.
- per-route/per-upstream cache policy.
- cache bypass rules and precedence.

لا تضف adaptive policies معقدة دون metrics وbenchmarks. اجعل السياسات deterministic وقابلة للاختبار.

## 8. Configuration and lifecycle

وسّع config بطريقة versioned ومتوافقة:
- provider kind and provider-specific config.
- L1/L2/L3 enablement.
- Redis endpoints/TLS/credentials by secret reference.
- pool size/timeouts/retry budgets.
- quotas and object limits.
- stale/revalidation controls.
- namespace and key version.
- health thresholds.

تحقق من:
- unknown provider.
- invalid limits.
- conflicting tier settings.
- missing secret references.
- unsupported capability-policy combinations.
- hot reload vs staged reconfiguration vs restart classification.

Provider lifecycle يجب أن يدعم prepare → validate → activate → drain/retire. لا تقطع connections أو تفقد cache handles أثناء reload. عند فشل إعداد provider الجديد، احتفظ بالجيل السابق (LKG) وفق سلوك `taiz-config`.

## 9. Observability

أضف metrics منخفضة cardinality:
- per-provider operation count/latency/outcome.
- tier hit/miss/promotion.
- invalidation counts and failures.
- revalidation outcome.
- stale served.
- provider health and reconnect counts.

أضف tracing spans للعمليات البطيئة والفاشلة مع redaction. لا تسجل keys أو URLs كاملة أو credentials. لا تجعل exporter failure يعطل cache أو proxy.

## 10. Testing matrix

### Provider conformance
1. كل provider يجتاز shared conformance suite.
2. TTL expiration.
3. overwrite/update semantics.
4. delete/invalidate semantics.
5. cancellation.
6. timeout.
7. unavailable provider.
8. malformed/corrupt payload.
9. max payload enforcement.
10. graceful shutdown.

### Redis integration (إذا نُفذ)
11. Redis online get/put/delete/TTL.
12. Redis unavailable at startup.
13. Redis disconnect during operation.
14. reconnect/backoff bounded.
15. TLS/auth configuration (integration environment).
16. namespace isolation.
17. serialization compatibility/version rejection.
18. concurrent writes and invalidation races.
19. L1/L2 promotion behavior.
20. bounded distributed lock/lease expiry (if implemented).

### Disk integration (إذا نُفذ)
21. restart recovery.
22. corrupt entry recovery.
23. disk full/quota.
24. concurrent process behavior as documented.
25. permission errors.
26. atomicity after interrupted write.

### Invalidation/revalidation
27. exact key invalidation.
28. bulk purge bounds.
29. stale-while-revalidate.
30. stale-if-error.
31. no stale on forbidden directives.
32. conditional revalidation 304.
33. revalidation stampede prevention.
34. reload provider transition and rollback.

### Security and performance
35. secret redaction in logs/traces/errors.
36. no cross-namespace leakage.
37. no high-cardinality metrics.
38. provider outage does not hang data plane.
39. benchmark tier hit/miss and provider latency.
40. verify quotas and memory/disk bounds.

Use deterministic tests and testcontainers/local service only where supported; do not make ordinary unit tests require external services. Mark environment-dependent integration tests explicitly.

## 11. Deliverables

- Provider implementation(s) justified by ADR.
- Custom provider contract and conformance test suite.
- Redis/disk provider only if decision supports it.
- `WP-015-CACHE-PROVIDER-AUDIT.md`.
- `WP-015-ADR-CACHE-PROVIDERS.md`.
- `WP-015-TEST-MATRIX.md`.
- `WP-015-OPERATIONS.md` covering deployment, outage, purge, recovery.
- `WP-015-IMPLEMENTATION-REPORT.md`.
- Updated examples, rustdoc, dependency registry and implementation status.

## 12. Acceptance criteria

WP-015 is accepted only if:
- L2 provider works against a real service if claimed as implemented.
- L3 provider is either genuinely implemented and tested or explicitly deferred with rationale.
- Redis is optional; proxy starts and serves traffic without it.
- provider conformance tests pass.
- custom provider contract is usable and documented.
- tier failure behavior is deterministic and bounded.
- purge/revalidation semantics are correct and security reviewed.
- reload does not corrupt in-flight requests or lose active provider handles.
- telemetry is useful, redacted, and bounded.
- all workspace fmt/check/clippy/test/doc gates pass; external-service tests are reported separately and honestly.

**Do not begin HTTP/3, Wasmtime, Kubernetes, Management API, SDK, or UI work as part of WP-015. Those belong to later phase archives.**
