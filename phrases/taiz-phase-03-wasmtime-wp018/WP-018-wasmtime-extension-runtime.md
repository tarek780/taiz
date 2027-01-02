# WP-018 — Wasmtime Extension Runtime and Plugin System

**Phase:** 03  
**الحالة:** خطة تنفيذ — ليست إثباتًا أن الميزة منفذة.

## 1. الهدف

إنشاء runtime فعلي لامتدادات WebAssembly باستخدام Wasmtime، يتيح للمستخدم إضافة سلوك مخصص عبر نقاط توسعة محددة، مع عزل guest code، وحدود موارد وصلاحيات، وABI versioned، وlifecycle واضح. يجب أن يبقى runtime منفصلًا عن Pingora وعن control plane، وألا تنتشر أنواع Wasmtime داخل بقية crates.

### خارج النطاق
- Marketplace أو UI أو Kubernetes integration.
- تحميل native `.so` كامتدادات.
- وصول عام إلى الشبكة أو filesystem.
- تنفيذ جميع hooks الممكنة.
- ادعاء توافق ABI أبدي.

## 2. بوابة ما قبل التنفيذ

قبل كتابة الكود:

1. راجع قرار قبول WP-016/017 وتقارير Phase 02. يجب أن تكون النتيجة `ACCEPTED` أو `ACCEPTED WITH EXPLICIT LIMITATIONS`، وألا تمنع القيود بناء runtime آمنًا. وإلا توقف وأخرج blocker report.
2. افحص المستودع وGit status/history وCargo workspace وCargo.lock وMSRV والـfeature flags.
3. افحص config/hot reload، request pipeline، routing، LB feedback، resilience، cache، auth hooks، tracing/metrics، والـHTTP/1.1 وHTTP/2 وHTTP/3 integration الفعلي.
4. شغّل baseline:
   - `cargo fmt --all -- --check`
   - `cargo check --workspace --all-targets`
   - `cargo test --workspace`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo doc --workspace --no-deps`
5. سجل نسخ Rust/Cargo ونتائج الأوامر في `WP-018-BASELINE-AUDIT.md`.
6. تحقق من توفر Wasmtime dependencies في البيئة. إذا تعذر تنزيلها أو كانت غير موجودة offline، لا تستبدل runtime بمحاكاة ولا تدّعِ التنفيذ؛ أوقف implementation واكتب blocker واضحًا.

## 3. Architecture and crate boundaries

أنشئ crate runtime مستقلًا وفق naming conventions الحالية (الاسم المقترح توضيحي، لا تفرضه إذا كان المشروع يستخدم naming آخر)، مثل `taiz-extensions-wasmtime`.

قسّم المسؤوليات:
- **Domain/contracts:** IDs, versions, manifests, capability declarations, hook DTOs, errors. لا تحتوي `wasmtime::Store/Module/Instance/Caller` أو أنواع runtime.
- **Wasmtime adapter:** Engine, Module/Component, Store, Linker, compilation, instantiation, fuel, memory limits, interruption.
- **Host API:** وظائف ضيقة ومحددة الصلاحيات.
- **Integration adapters:** ربط DTOs بنقاط توسعة Taiz وتحويل النتائج إلى قرارات policy.
- **Control plane:** يظل منفصلًا؛ لا تنشئ API إدارة أو UI في WP-018.
- **Pingora:** لا تمرر Pingora objects أو raw pointers أو borrowed internals إلى guest.

لا تبنِ طبقات abstractions لمجرد التعميم. استخدم traits عند حدود crates التي تحتاج فعلًا إلى فصل أو testing.

## 4. ADR: Wasm execution and ABI

أنشئ `ADR-WASM-RUNTIME-AND-ABI.md` بعد مقارنة موثقة تشمل:
- Wasmtime version وتوافقها مع MSRV وdependency graph.
- Core Wasm modules مقابل Component Model.
- WIT/Component Model مقابل ABI versioned للـcore modules.
- WASI version/capabilities، أو تعطيل WASI في MVP.
- serialization choices وتأثيرها على hot path.
- async guest calls وهل تحتاج فعلًا إلى async support.
- compilation cache/pooling strategy.
- dependency licensing/security advisories.

**الافتراض المبدئي:** Tokio هو async runtime الأساسي. لا تضف دعم runtimes متعددة أو runtime abstraction عامة بلا requirement مثبت. لا تفعل WASI filesystem/network access افتراضيًا. لا تجعل اختيار ABI مبنيًا على سهولة demo فقط؛ قارن الاستقرار، الأداء، tooling، والـcompatibility.

## 5. Manifest and compatibility

صمم manifest versioned، ويفضل TOML بما يتوافق مع المشروع، ويشمل:
- extension ID وversion.
- ABI/API version.
- artifact reference/path وdigest.
- declared capabilities.
- memory/fuel/deadline/concurrency limits.
- hook points المسموح بها.
- configuration schema/version.
- optional name/description/vendor/license.
- integrity/signature metadata فقط إذا نُفذت آلية تحقق حقيقية.

تحقق من manifest قبل compile/instantiate. ارفض ABI غير المدعوم، duplicate IDs، digest غير صالح، unknown mandatory versions، limits غير المنطقية. لا تخزن secrets في manifest.

افصل بين Extension Version وABI Version وTaiz release version. لا تستخدم Rust ABI أو Rust trait objects عبر Wasm boundary. عرّف قواعد التوافق والتفاوض وسلوك الإصدارات الأقدم/الأحدث.

حدّد أحجام payloads والـDTOs، وتحقق من كل input/output. WIT لا يغني عن authorization أو resource limits.

## 6. Hook contracts

بعد audit، اختر hook point واحدة على الأقل قابلة للتنفيذ فعليًا في MVP، ويمكن إضافة ثانية إذا كانت مبررة. أمثلة: request metadata policy، header transformation محدود، response metadata، auth decision محدود، routing hint ضمن policy.

لكل hook وثّق:
- موضع الاستدعاء وترتيبه في pipeline.
- input/output DTOs.
- sync/async semantics.
- timeout/fuel.
- error model.
- fail-open/fail-closed policy.
- headers/status/body المسموح تغييرها.
- أثرها على cache key/cacheability وauth وLB feedback.
- ترتيب التعارضات وإمكانية disable.

لا تسمح للامتداد بتغيير protocol framing أو hop-by-hop headers دون contract صريح.

## 7. Host API and capabilities

ابدأ بواجهة host صغيرة وversioned. أمثلة capabilities ممكنة: قراءة request metadata محددة، قراءة headers بعد redaction، structured diagnostic event، قراءة config غير السرية، طلب عملية host محدودة.

قواعد:
1. Default-deny؛ كل وظيفة host لها capability مستقلة.
2. لا network/filesystem/environment/process access افتراضيًا.
3. لا raw socket أو Pingora session أو host pointers.
4. لا expose secrets افتراضيًا.
5. لا guest-created threads أو subprocesses.
6. تحقق من الصلاحيات عند كل host call، لا عند load فقط.
7. تحقق من أحجام البيانات وصحة القيم.
8. امنع confused-deputy وcross-extension handle sharing.
9. capability denial deterministic ومختبر.
10. لا تسمح للامتداد بتجاوز auth أو security policy.

أضف threat model يغطي malicious/malformed guest، compromised artifact، resource exhaustion، host API abuse، وامتداد يحاول تزوير telemetry أو trace identity.

## 8. Resource governance

نفّذ limits حقيقية enforced by runtime:
- memory per instance/store.
- fuel/instruction budget.
- deadline/interruption.
- max concurrent invocations.
- max instances per extension.
- input/output byte limits.
- bounded queues.
- compilation/instantiation controls عند الحاجة.
- cancellation and graceful shutdown.

اختبر كل حد عمليًا. لا تعتمد على wall-clock timeout وحده لإيقاف guest. افحص Wasmtime interruption/fuel behavior للنسخة المختارة. تجاوز limit يجب ألا يسقط proxy process أو يفسد state لامتدادات أخرى.

## 9. Lifecycle and failure handling

عرّف state machine، مثال:
`Discovered → Validated → Compiled → Ready → Active → Draining → Unloaded`
مع `Rejected`, `Failed`, `Disabled` عند الحاجة.

المتطلبات:
- load failure لا يسقط proxy ولا بقية extensions.
- activation atomically بعد validation/compile/instantiate.
- disable يمنع invocations جديدة وينتظر inflight ضمن deadline.
- timeout في drain يعالج عبر mechanism موثق ويسجل incident.
- update الفاشل لا يزيل النسخة العاملة.
- لا تمسك mutex عبر `.await` بلا ضرورة وتحليل.
- guest trap لا يتحول إلى host panic.
- error taxonomy تشمل validation, compile, link, instantiate, guest trap, fuel exhausted, deadline, capability denied, malformed output, unavailable.

لا تفرض fail-open/fail-closed عالميًا؛ حددها حسب hook مع defaults آمنة. لا تسمح بسياسة امتداد أن تضعف authentication.

## 10. Configuration and reload

أضف config وفق conventions الحالية وTOML preference:
- runtime enable/disable.
- extension discovery/load.
- allowed ABI versions.
- capability allowlist لكل extension.
- resource limits.
- hook binding/order.
- failure policy.
- reload behavior.
- integrity/signature policy إذا كانت مطبقة.

كل config option يجب أن يكون مستخدمًا فعليًا ومختبرًا وموثقًا في Rustdoc. اختبر invalid paths, duplicate IDs, invalid limits, reload atomicity, last-known-good behavior، وعدم تسريب secrets في logs.

لا تضف config شكليًا بلا أثر runtime.

## 11. Taiz pipeline integration

اربط runtime فعليًا بنقطة توسعة واحدة على الأقل. لا تضع Wasmtime internals مباشرة داخل Pingora callbacks؛ استخدم adapter صغيرًا.

تحقق من:
- عدم تغير semantics عند تعطيل extensions.
- عدم كسر HTTP/1.1 وHTTP/2، وHTTP/3 إذا كان التشغيل الفعلي متاحًا من Phase 02.
- header validation ومنع injection.
- حماية hop-by-hop headers.
- تحديد أثر extension على cache/auth/routing/LB feedback.
- trace context propagation دون السماح بتزوير trusted identity.
- spans/metrics تحمل extension ID/version وhook name.
- عدم الاحتفاظ ببيانات request بعد انتهاء عمرها.

اختبار integration يجب أن يشغّل Wasm guest حقيقيًا، لا mock.

## 12. Security and supply chain

- راجع Wasmtime advisories/release notes والإصدار المختار.
- ثبّت dependencies وفق سياسة workspace وحدث Cargo.lock.
- راجع تراخيص direct/transitive dependencies.
- وثق artifact trust model: digest pinning و/أو signature verification إذا نُفذت.
- لا تحمل modules من network في MVP.
- راجع path traversal/symlinks إذا كان هناك filesystem discovery.
- لا تثق بprecompiled artifacts غير موثوقة.
- احمِ compilation cache من الكتابة غير المصرح بها.
- راجع unsafe/FFI boundaries.
- أضف fuzz/property tests للmanifest وDTO decoding حيث يكون عمليًا.
- وضح أن Wasm sandbox لا يجعل host functions آمنة تلقائيًا.

## 13. Observability

استخدم tracing الحالي بدل إنشاء logging system موازٍ:
- load/compile/instantiate/unload events.
- invocation duration/outcome.
- trap/fuel/deadline/capability denial.
- active instances/concurrency/queue metrics.
- extension identity/version/hook.
- redaction للـheaders والـpayloads والـsecrets.

لا تسمح للguest بإرسال arbitrary high-cardinality labels أو traceparent موثوق دون validation.

## 14. Performance

قِس على نفس workload قدر الإمكان:
- baseline بدون runtime.
- runtime enabled بلا extensions.
- no-op guest hook.
- hook يقوم بعمل بسيط.
- cold compile/instantiate وwarm invocation.
- throughput وp50/p95/p99 latency.
- CPU/memory مع concurrency.
- fuel exhaustion/trap behavior.

سجل environment وcommands والنتائج الخام. لا تخترع أرقامًا ولا تفرض thresholds غير مدروسة. وضح تكلفة serialization/copies. يجب ألا يضيف runtime المعطل overhead غير مبرر.

## 15. Documentation and deliverables

أنشئ أو حدّث:
- `WP-018-BASELINE-AUDIT.md`
- `ADR-WASM-RUNTIME-AND-ABI.md`
- `WP-018-IMPLEMENTATION-REPORT.md`
- `WP-018-TEST-EXECUTION-LOG.md`
- `WP-018-SECURITY-REVIEW.md`
- `WP-018-PERFORMANCE-REPORT.md`
- `IMPLEMENTATION_STATUS.md`
- Rustdoc للـpublic APIs وmanifest/config/capabilities/lifecycle/failure semantics.

وثّق example guest extension وتعليمات build/run، مع الفصل بين implemented وplanned وunsupported.

## 16. Acceptance criteria

لا تقبل WP-018 إلا عند تحقق كل ما يلي:
1. Phase 02 acceptance gate موثق ومسموح بالبدء.
2. Wasmtime runtime حقيقي يشغل Wasm guest.
3. Wasmtime types محصورة في runtime adapter.
4. ABI/manifest/version compatibility موثقة ومختبرة.
5. capabilities default-deny enforced.
6. memory/fuel/deadline/concurrency limits enforced ومختبرة.
7. lifecycle، isolation، failure handling تعمل.
8. hook integration حقيقي واحد على الأقل.
9. HTTP/1.1 وHTTP/2 regression pass؛ HTTP/3 regression حسب توفر بيئة Phase 02.
10. tracing/metrics مع redaction.
11. لا Critical/High security findings مفتوحة.
12. dependency/license review مكتمل.
13. fmt/check/test/clippy/doc ناجحة أو blockers موثقة بدقة.
14. performance report قابل لإعادة الإنتاج.
15. docs تميز المنفذ عن المؤجل.

قرار نهائي واحد:
- `ACCEPTED`
- `ACCEPTED WITH EXPLICIT LIMITATIONS`
- `REJECTED — FIXES REQUIRED`
- `NOT VERIFIED — ENVIRONMENT BLOCKED`

لا تبدأ WP-019 ضمن WP-018. لا تعلن Phase 03 مكتملة قبل مراجعة الأدلة والاختبارات.
