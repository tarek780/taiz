# WP-018A — Wasmtime Capability Coverage and Extension Surface

## 1. الهدف

لا يكفي دمج `wasmtime` وتشغيل `.wasm`. Wasmtime engine يشغل WebAssembly modules/components ويتيح للـhost تعريف وظائف وموارد يراها guest. لكنه لا يعرف تلقائيًا routing أو cache أو LB أو TLS أو resilience في Taiz. ما يستطيع الامتداد تخصيصه تحدده واجهات Taiz التي نصممها.

## 2. الوثائق المرجعية

راجع الوثائق الرسمية للإصدار الذي سيُثبت فعليًا، لا `latest` دون pin:
- Rust embedding API: https://docs.wasmtime.dev/api/wasmtime/
- Wasmtime book: https://docs.wasmtime.dev/
- Wasm proposal support: https://docs.wasmtime.dev/stability-wasm-proposals.html
- Component Model API: https://docs.wasmtime.dev/api/wasmtime/component/
- Component Model guide: https://component-model.bytecodealliance.org/
- WASI: https://wasi.dev/

سجّل الإصدار، MSRV، المنصات المدعومة، Cargo features، advisories، ودرجة استقرار كل ميزة في ADR.

## 3. افصل طبقات القدرات

1. WebAssembly language/runtime proposals: memory, tables, globals, SIMD, threads, exceptions وغيرها.
2. Wasmtime embedding: Engine/Config, Module/Component, Store, Linker, host functions, async, fuel, epoch interruption, pooling, cache, profiling, serialization/AOT.
3. WASI/Component Model: interfaces قياسية للملفات والشبكة والوقت والعشوائية وHTTP حسب النسخة.
4. Taiz Extension API: routing, request/response, LB, cache, auth, resilience, telemetry, config وغيرها.

دعم طبقة لا يعني تلقائيًا دعم الطبقات الأخرى.

## 4. الواجهة الأساسية المقترحة

قيّم واعتمد Component Model + WIT كواجهة plugins الرئيسية إذا اجتازت متطلبات النسخة المثبتة:
- WIT packages/worlds مستقلة ومُرقّمة.
- generated host/guest bindings.
- typed records/enums/results/resources.
- semver للواجهات وإدارة التوافق.
- async/streams/futures فقط حيث تدعمها النسخة المختارة وتحتاجها use cases.

احتفظ بإمكانية Core Wasm Modules كمسار توافق اختياري عند وجود حاجة ecosystem مثبتة. لا تستخدم Rust ABI أو Rust trait objects عبر حد Wasm.

WASI ليس بديلًا عن Taiz API. قيّم WASI Preview 2/3 وفق الدعم الفعلي. لا تفعل filesystem/network/CLI بالكامل افتراضيًا.

Profiles مقترحة:
- `taiz-policy`: لا OS access؛ فقط Taiz APIs.
- `taiz-compute`: حساب CPU محدود بلا OS access.
- `taiz-io-restricted`: WASI preopens/capabilities ضيقة عند وجود use case.
- `taiz-http-component`: فقط إذا أثبتت WASI HTTP ملاءمتها لتكامل proxy streaming/backpressure.

## 5. Taiz customization coverage inventory

على Agent استخراج subsystems الفعلية من repo ومقارنة كل مجال:

| المجال | التخصيص الذي ينبغي دراسته | عقد الامتداد المقترح | القيود |
|---|---|---|---|
| Request lifecycle | inspect method/URI/selected headers | request hook | DTOs لا Pingora objects |
| Response lifecycle | inspect status/headers/metadata | response hook | لا تكسر framing |
| Routing | route hints, policy, rewrite محدود | routing policy | القرار النهائي للـhost |
| Load balancing | custom scoring/backend preference | LB strategy | health/policy يفرضهما host |
| LB feedback | outcome/latency/failure | feedback contract | يدعم adaptive algorithms |
| Resilience | retry/timeout/circuit hints | resilience policy | hard limits لدى host |
| Cache | key/TTL/tags/cacheability hints | cache policy | storage/locking لدى host |
| Authentication | authn/authz decisions | auth policy/provider | لا secrets افتراضيًا |
| Rate limiting | key/limit policy | rate-limit policy | counters/atomicity لدى host |
| Headers | add/remove/replace allowlisted | header API | validation إلزامي |
| Body | bounded inspect/transform/stream | body filter | backpressure وmemory limits |
| TLS | certificate selection/policy hints | TLS policy | private keys host-owned |
| Protocols | negotiation/metadata hooks | protocol contract | parser/framing محميان |
| Observability | structured events/metrics | telemetry API | cardinality/redaction |
| Configuration | extension-scoped typed config | config API | secret handles لا قيم عامة |
| Discovery | metadata/capabilities | manifest API | artifact trust |
| Admin lifecycle | enable/disable/status/reload | control-plane API لاحقًا | ليس تنفيذ WP-018 |
| Services | call named Taiz services | service capability | allowlist/deadlines |
| Background work | scheduled tasks/events | background contract | bounded execution |
| Storage | extension-scoped KV/state | state API | quota/tenant isolation |
| DNS | resolver access | resolver capability | لا raw sockets |
| Secrets | request named secret | secret broker | least privilege |
| Custom algorithms | register strategy by ID | strategy registry | host owns lifecycle |

أنشئ `WP-018-TAIZ-EXTENSION-SURFACE-INVENTORY.md`. صنّف كل صف `IMPLEMENTED`, `MVP`, `PLANNED`, `NOT_APPLICABLE`, أو `BLOCKED`. لكل MVP/implemented اذكر WIT package، host implementation، hook location، tests، limits، docs. أي مجال مؤجل له سبب ومرحلة مستهدفة. لا تعتبره مدعومًا لمجرد إمكانية إضافته نظريًا.

## 6. Wasmtime feature audit

راجع وصنّف هذه الميزات للإصدار المثبت:

| المجال | المطلوب |
|---|---|
| Engine/Config | compiler, target support, Wasm feature flags |
| Cranelift | JIT compiler؛ الخيار الأساسي المرشح |
| Winch | تقييم توفره وفجواته وأدائه |
| Module | Core module compile/instantiate |
| Component | Component Model compile/instantiate |
| Linker | host imports/interfaces |
| Store | per-instance host state/lifecycle |
| Host functions | Rust-defined functions and resources |
| Async embedding | async guest/host calls وربطها بـTokio |
| Component async | async funcs, streams, futures حسب النسخة |
| Fuel | deterministic instruction budget |
| Epoch interruption | deadline/cancellation |
| Memory/table limits | per extension/instance caps |
| Pooling allocator | benchmark قبل اعتماده |
| Compilation cache | secure path/quota/version binding |
| Serialization/AOT | trusted artifacts فقط |
| Profiling/debug info | developer diagnostics |
| Threads/atomics | تقييم الدعم؛ off by default ما لم يلزم |
| SIMD | دعم حسب target/profile |
| GC/reference types/exceptions | status الدقيق والتوافق |
| WASI | interfaces المتاحة وسياسات capability |
| Component Model | WIT, resources, semver, async, streams |
| C API | ليس مطلوبًا للـRust host إلا بمبرر |

لا تفعّل كل feature flags عشوائيًا. أنشئ runtime profiles واكتب trade-offs. الدعم في Wasmtime لا يعني أن الميزة مناسبة للـproxy hot path.

## 7. WIT API domains المقترحة

أسماء design candidates وليست إلزامًا قبل audit:
- `taiz:core/types`
- `taiz:proxy/request`
- `taiz:proxy/response`
- `taiz:proxy/context`
- `taiz:routing/policy`
- `taiz:load-balancing/strategy`
- `taiz:resilience/policy`
- `taiz:cache/policy`
- `taiz:security/auth`
- `taiz:security/tls-policy`
- `taiz:traffic/rate-limit`
- `taiz:observability/telemetry`
- `taiz:config/extension`
- `taiz:services/resolver`
- `taiz:state/kv`

كل API يجب أن توفر typed errors، versioning، bounded payloads، cancellation، deadline، idempotency عند الحاجة، capability checks، deprecation policy، وعدم امتلاك guest لصلاحيات ضمنية.

## 8. Extension profiles

- **Policy:** request/response metadata, route hints, auth/rate decisions؛ بلا OS I/O.
- **Algorithm:** LB/cache/resilience/rate-limit strategies؛ CPU/memory budgets مشددة.
- **Content:** body inspection/transformation؛ streaming فقط بعد إثبات backpressure.
- **Service:** خدمات Taiz المسماة مثل DNS/KV عبر capabilities.
- **Operational:** telemetry/lifecycle events دون تزوير trusted identity.

كل profile يحدد WIT worlds، capabilities، WASI interfaces، resource ceilings، hooks، trust policy، وهل يسمح بالتنفيذ على hot path.

## 9. حدود لا تُفتح تلقائيًا

لا وصول مباشر إلى Pingora structs أو sockets أو TLS private keys أو host memory أو process environment أو filesystem/network عام. لا native `.so` plugins، ولا guest-owned unbounded tasks/streams، ولا تعديل global config مباشرة، ولا تجاوز auth/hard limits.

## 10. Deliverables and acceptance

أضف:
- `WP-018-WASMTIME-FEATURE-AUDIT.md`
- `WP-018-TAIZ-EXTENSION-SURFACE-INVENTORY.md`
- `WP-018-WIT-API-DESIGN.md`
- `WP-018-EXTENSION-PROFILES.md`
- `WP-018-COMPATIBILITY-MATRIX.md`

القبول يتطلب:
1. feature audit على إصدار مثبت وsupport matrix رسمية.
2. inventory يغطي كل subsystems ذات الصلة في repo.
3. كل domain معلن كمدعوم له عقد WIT/host API واختبارات.
4. تمييز implemented/planned/unsupported بوضوح.
5. guest حقيقي يستدعي hook حقيقي.
6. واجهات قابلة للتوسع دون تسريب Wasmtime internals.
7. capabilities وprofiles مفروضة فعليًا.
8. دليل مطور قابل للتنفيذ.
9. لا Critical/High findings مفتوحة.

لا تكتب نسبة تغطية مثل 100% إلا مع تعريف denominator وطريقة الحساب؛ الأفضل status matrix واضحة.
