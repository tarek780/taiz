

# Taiz — Work Packages 014–033
## Advanced Data Plane, Cloud-Native, Management API, SDKs & UI

**Document type:** Master Implementation Specification  
**Project:** Taiz  
**Implementation language:** Rust  
**Default Async Runtime:** Tokio  
**Primary Proxy Engine:** Pingora  
**Target platform:** Linux-first  
**Architecture:** Modular, provider-based, engine-neutral public contracts

---

# 0. تعليمات إلزامية لجميع الـAgents

هذه التعليمات تنطبق على جميع Work Packages من WP-014 إلى WP-033، ولا يجوز لأي Agent تجاوزها.

## 0.1 Repository Audit Before Implementation

قبل تعديل أي كود:

1. افحص بنية Workspace بالكامل.
2. اقرأ `Cargo.toml` و`Cargo.lock`.
3. افحص Crates الموجودة بالفعل.
4. اقرأ العقود العامة في `taiz-domain`.
5. اقرأ Runtime Lifecycle وRuntimeStore.
6. اقرأ Proxy Engine Abstraction.
7. اقرأ Pingora Integration.
8. اقرأ Routing وLoad Balancing وHealth وResilience.
9. اقرأ Configuration وHot Reload.
10. اقرأ Observability ونتائج WP-013.
11. ابحث عن تنفيذ سابق للميزة المطلوبة، بما في ذلك التنفيذ الجزئي والـMocks والـAdapters.
12. حدّد ما إذا كانت الميزة موجودة بالفعل أو تحتاج إكمالًا أو إعادة تصميم.

لا تنشئ Crate أو Trait أو Service جديدة قبل التأكد من عدم وجود ما يؤدي الوظيفة نفسها.

## 0.2 Dependency Evaluation

لكل اعتماد جديد، يجب توثيق:

- اسم المكتبة والإصدار الفعلي.
- آخر إصدار مناسب للمشروع.
- حالة الصيانة والنشاط.
- توافقها مع إصدار Rust المستخدم.
- توافقها مع Tokio.
- توافقها مع Pingora عند الحاجة.
- التراخيص المباشرة والانتقالية.
- مخاطر الاعتماد الأمني.
- الأداء واستهلاك الذاكرة.
- إمكانية استبدالها لاحقًا.
- سبب اختيارها بدل البدائل.

يُحدّث `DEPENDENCY_REGISTRY.md` مع كل تغيير.

لا تستخدم مكتبة لأن اسمها معروف فقط؛ افحص API الفعلي في الإصدار المختار، ولا تفترض وجود ميزات لمجرد وجودها في إصدار أحدث.

## 0.3 Reuse Before Reimplementation

الأولوية:

1. إمكانات Pingora الجاهزة.
2. مكتبات Rust الناضجة والمختبرة.
3. Adapter فوق مكتبة جاهزة.
4. تنفيذ Taiz خاص فقط عند غياب حل مناسب أو وجود سبب معماري موثق.

لا تنشئ نسخة خاصة من:

- TLS cryptography.
- QUIC protocol.
- HTTP/3 protocol.
- QPACK.
- Kubernetes API client.
- WebAssembly runtime.
- OpenTelemetry protocol.
- Redis protocol.
- HTTP parser.

إذا احتجنا سلوكًا خاصًا بـTaiz، نضيفه في طبقة تكامل واضحة فوق المكتبة.

## 0.4 Architecture Boundaries

يجب الحفاظ على الحدود التالية:

| الطبقة | المسؤولية |
|---|---|
| Domain | العقود والأنواع المستقلة عن التنفيذ |
| Configuration | قراءة الإعدادات والتحقق منها وتحويلها إلى نموذج قابل للتشغيل |
| Runtime Lifecycle | نشر الأجيال وإدارة دورة حياة الإعدادات |
| Execution Integration | إدارة المهام والـLifecycle والـShutdown |
| Proxy Engine | واجهة محرك الـProxy |
| Pingora Adapter | تكامل Pingora |
| Cache | سياسات وتخزين واسترجاع Cache |
| Network | DNS وTCP وTLS وQUIC والاتصالات |
| Extensions | تشغيل الإضافات وعزلها |
| Kubernetes Adapter | تحويل موارد Kubernetes إلى Desired State |
| Security | سياسات الحماية والتحقق |
| Traffic Policy | التحكم في حركة المرور |
| Control Plane | منطق الإدارة |
| Management API | واجهات النقل الخارجية |
| SDK | عملاء API |
| UI | واجهة المستخدم فقط |

لا تسمح بتسرب أنواع Pingora أو Tokio أو Wasmtime أو Kubernetes Client إلى Domain أو Public SDK إلا إذا كان هناك سبب موثق ومقصود.

## 0.5 Runtime Architecture

اعتمد القواعد التالية:

- Tokio هو الـDefault Async Runtime.
- لا ندعم عدة Async Runtimes في النواة حاليًا.
- لا ننشئ Tokio Runtime جديدًا داخل كل Crate.
- يجب تحديد مالك إنشاء Runtime وتشغيله وإيقافه.
- لا تستخدم `tokio::spawn` بصورة عشوائية في جميع أجزاء المشروع.
- اجمع إدارة المهام في آلية واضحة تدعم supervision وshutdown وcancellation.
- لا تجعل Domain يعتمد على `tokio::JoinHandle` أو `tokio::runtime::Handle`.
- لا تخلط بين Tokio Runtime وTaiz Runtime Generations.
- لا تخلط بين Tokio Runtime وWasmtime Runtime.
- لا تفترض أن Pingora يمكن تشغيله داخل أي Runtime دون فحص آلية التشغيل في الإصدار المستخدم.

قبل WP-014، أضف Runtime Architecture ADR يحدد:

1. ملكية Runtime.
2. Startup وShutdown.
3. Task supervision.
4. Cancellation propagation.
5. Timeouts.
6. Backpressure.
7. التعامل مع المكتبات التي تحتاج إلى تكامل Runtime خاص.
8. كيفية اختبار هذه الحدود.

لا تجعل إنشاء طبقة تجريد عامة لكل Tokio API هدفًا بحد ذاته.

## 0.6 Error Handling

- استخدم أخطاء Domain مستقلة عن أخطاء المكتبات.
- حافظ على مصدر الخطأ عند التحويل.
- استخدم أخطاء typed بدل النصوص الحرة في العقود.
- لا تكشف تفاصيل داخلية أو أسرارًا في رسائل API.
- لا تتجاهل أخطاء Shutdown أو Resource Cleanup.
- ميّز بين retryable وnon-retryable errors.
- ميّز بين فشل مزود خارجي وفشل منطق Taiz.

## 0.7 Observability

كل WP يجب أن يحدد:

- Metrics.
- Structured logs.
- Traces.
- Error categories.
- Resource usage.
- Failure reasons.
- Latency.
- Backpressure indicators.

استخدم `tracing` وعقود Observability الموجودة بالفعل.

لا تجعل فشل OTLP أو Prometheus أو أي Exporter يؤدي إلى تعطيل Data Plane.

لا تسجل:

- Credentials.
- Tokens.
- Private keys.
- Secrets.
- بيانات حساسة غير ضرورية.
- محتوى الطلبات الكامل افتراضيًا.

## 0.8 Testing Rules

كل ميزة يجب أن تتضمن ما يناسبها من:

- Unit tests.
- Contract tests.
- Integration tests.
- Failure tests.
- Concurrency tests.
- Cancellation tests.
- Resource cleanup tests.
- Security tests.
- Performance benchmarks.
- Compatibility tests.

لا تعتبر Mock test دليلًا على دعم Provider حقيقي.

إذا لم يمكن اختبار تكامل خارجي بسبب غياب الاعتماد أو البيئة، وثّق ذلك بوضوح، ولا تصف الاختبار بأنه ناجح.

## 0.9 Required WP Handoff Report

عند الانتهاء من أي WP، يجب أن يقدم Agent تقريرًا يتضمن:

1. ما الذي فحصه قبل التنفيذ؟
2. ما الذي كان موجودًا مسبقًا؟
3. ما الملفات وCrates التي أنشأها أو عدّلها؟
4. ما القرارات المعمارية التي اتخذها؟
5. ما المكتبات التي أضافها ولماذا؟
6. ما الاختبارات التي نفذها؟
7. الأوامر الفعلية ونتائجها.
8. الميزات الحقيقية مقابل العقود والـMocks.
9. ما الذي لم يُنفذ؟
10. المخاطر المعروفة.
11. هل توجد تغييرات Breaking؟
12. هل يحتاج WP لاحق إلى تعديل؟
13. هل توجد وثائق docs.rs كافية؟
14. هل اكتملت معايير القبول؟

الحالة النهائية يجب أن تكون واحدة من:

- `Implemented`
- `Implemented - Review Required`
- `Partially Implemented`
- `Blocked`
- `Accepted`

لا تستخدم `Accepted` إلا بعد مراجعة الأدلة والاختبارات.

---

# PHASE 1 — ADVANCED DATA PLANE

# WP-014: Cache Engine Foundation

## 1. Objective

إنشاء أساس Cache Engine مستقل في Taiz، يدعم تخزين واسترجاع HTTP Responses، مع إمكانية إضافة Storage Providers مختلفة دون ربط Domain أو Cache Policy بمحرك Pingora.

الهدف ليس إنشاء Cache شكلي أو مجرد Trait؛ المطلوب تأسيس مسار حقيقي يمكن دمجه مع Proxy Pipeline واختباره.

## 2. Prerequisites

- WP-003 Runtime Lifecycle.
- WP-004 Proxy Engine Abstraction.
- WP-005 Pingora Integration.
- WP-006 HTTP Proxy Pipeline.
- WP-007 Routing.
- WP-008 Load Balancing.
- WP-009 Health & Resilience.
- WP-009-O Observability Foundation.
- WP-011 Configuration.

يجب مراجعة WP-013 لمعرفة حدود التكامل الحالية.

## 3. Mandatory Audit

افحص:

1. إمكانات Cache الموجودة في إصدار Pingora المعتمد.
2. أي Cache interfaces أو providers موجودة بالفعل.
3. إمكانية الاستفادة من Pingora Cache دون نسخ منطقها.
4. توافق Cache مع HTTP pipeline.
5. طريقة التعامل مع streaming bodies.
6. تأثير Cache على Runtime Generations.
7. آلية الإعداد الحالية.
8. أي Cache contracts أو telemetry موجودة.

اكتب ADR يشرح ما سنستخدمه من Pingora وما سيبقى ملكًا لـTaiz.

## 4. Scope

### 4.1 Cache Domain

إنشاء أو إكمال عقود مستقلة تشمل:

- CacheKey.
- CacheEntry.
- CacheMetadata.
- CachePolicy.
- CacheDecision.
- CacheLookup.
- CacheStore.
- CacheProvider.
- CacheError.
- CacheStatus.
- CacheContext.

يجب ألا تعتمد هذه العقود على Pingora types.

### 4.2 Cache Eligibility

تحديد قواعد قبول الطلب للتخزين.

يجب دراسة:

- HTTP methods.
- Request Cache-Control.
- Response Cache-Control.
- Authorization.
- Cookie.
- Set-Cookie.
- Vary.
- Status code.
- Request headers.
- Response headers.
- Explicit bypass policies.

لا تخزن Response خاصة أو حساسة بصورة غير آمنة.

### 4.3 Cache Key

دعم بناء Cache Key بطريقة محددة وقابلة للاختبار.

يجب أن تراعي:

- Scheme.
- Authority/Host.
- Path.
- Query.
- Method عند الحاجة.
- Vary headers.
- Tenant أو namespace عند الحاجة.
- Policy-specific dimensions.

يجب منع Cache Key ambiguity وCache poisoning الناتج عن اختلاف تفسير الطلب.

### 4.4 HTTP Semantics

دعم ما يلزم من:

- Cache-Control.
- Expires.
- ETag.
- Last-Modified.
- If-None-Match.
- If-Modified-Since.
- Age.
- Vary.
- No-Store.
- No-Cache.
- Private.
- Public.
- Must-Revalidate.

لا تنفذ سلوكًا مخالفًا لمعيار HTTP لمجرد تبسيط التنفيذ.

### 4.5 Providers

ابدأ بتقييم Memory وDisk providers.

لا تفرض تنفيذهما معًا إذا كانت هناك عوائق حقيقية في المكتبات أو تكامل Pingora.

#### Memory Provider

- Memory limits.
- Entry limits.
- TTL.
- Eviction.
- Concurrent access.
- Entry replacement.
- Memory accounting.

#### Disk Provider

- Directory management.
- File lifecycle.
- Safe file naming.
- Atomic writes.
- Corruption detection.
- Cleanup.
- Disk limits.
- Permission handling.
- Crash recovery.

لا تستخدم مسارات أو أسماء ملفات مبنية مباشرة على Request input.

### 4.6 Cache Stampede

ضع سياسة لمنع مئات الطلبات من تنفيذ نفس upstream fetch عند انتهاء Cache Entry.

ادرس:

- Per-key locking.
- Request coalescing.
- Lock timeout.
- Cancellation.
- Failed refresh behavior.

لا تجعل إلغاء طلب واحد يلغي عملية مشتركة يحتاجها باقي العملاء.

### 4.7 Streaming

يجب دراسة العلاقة بين:

- Streaming responses.
- Buffered responses.
- Cache body storage.
- Memory pressure.
- Backpressure.
- Partial body failures.

لا تفترض إمكانية تخزين كل Response دون buffering.

حدد بوضوح حدود دعم streaming caching في الإصدار الأول.

## 5. Configuration

أضف إعدادات موثقة تشمل ما يلزم من:

- Enabled.
- Provider.
- Storage path.
- Maximum size.
- Maximum entry size.
- Default TTL.
- Maximum TTL.
- Allowed methods.
- Allowed status codes.
- Cache key policy.
- Bypass rules.
- Negative caching policy عند دعمها.
- Stale policy عند دعمها.

يجب رفض الإعدادات غير الصالحة قبل نشر Runtime Generation.

## 6. Integration

- ربط Cache بالـHTTP Proxy Pipeline.
- احترام Runtime Generation.
- عدم جعل Cache Provider يعتمد مباشرة على Pingora.
- عدم تكرار Routing أو LB.
- دمج Cache decisions مع Observability.
- تحديد سلوك Cache عند Provider failure.

يجب أن يكون فشل Cache قابلًا للتعامل دون إسقاط Proxy بالكامل، حسب السياسة المحددة.

## 7. Testing

اختبر:

1. Cache hit.
2. Cache miss.
3. Expired entry.
4. No-store.
5. Private responses.
6. Authorization behavior.
7. Vary correctness.
8. ETag revalidation.
9. Concurrent identical requests.
10. Stampede prevention.
11. Provider failure.
12. Disk corruption.
13. Memory exhaustion.
14. Cancellation.
15. Restart behavior.
16. Runtime Generation replacement.
17. Cache key poisoning cases.
18. Streaming behavior.

أضف benchmarks للـhit latency وmemory overhead.

## 8. Acceptance Criteria

- Cache contracts مستقلة.
- يوجد Provider حقيقي واحد على الأقل متكامل ومختبر.
- Cache يعمل فعليًا ضمن Proxy Pipeline.
- قواعد HTTP موثقة.
- لا يوجد تخزين غير آمن لطلبات حساسة.
- Cache failure لا يؤدي تلقائيًا إلى انهيار Data Plane.
- الاختبارات تثبت السلوك الحقيقي.
- لا توجد نسختان من Cache logic في Pingora وTaiz دون سبب موثق.

## 9. Deliverables

- Cache architecture ADR.
- Cache contracts.
- Provider implementation.
- Proxy integration.
- Configuration reference.
- Tests.
- Benchmarks.
- docs.rs documentation.
- Dependency registry update.

---

# WP-015: Advanced Cache, Distributed Cache & Custom Providers

## 1. Objective

توسيع Cache Engine ليصبح قابلًا للاستخدام في بيئات Production متعددة، مع دعم Distributed Cache وCustom Providers وCache invalidation وRevalidation.

## 2. Prerequisites

WP-014 يجب أن يكون مقبولًا، أو يجب توثيق أي جزء غير مقبول وتأثيره قبل التنفيذ.

## 3. Scope

### 3.1 Custom Cache Provider API

أنشئ واجهة مستقرة تسمح للمطورين بإنشاء Cache Provider خاص بهم.

يجب تحديد:

- Provider lifecycle.
- Initialization.
- Lookup.
- Store.
- Delete.
- Purge.
- Expiration.
- Metadata.
- Error mapping.
- Health reporting.
- Shutdown.
- Concurrency expectations.

يجب ألا يتطلب إنشاء Provider معرفة Pingora الداخلية.

### 3.2 Distributed Cache

قيّم Redis ومكتبات Rust المناسبة.

لا تجعل Redis شرطًا إلزاميًا لتشغيل Taiz.

يجب دراسة:

- TTL.
- Atomic operations.
- Key namespaces.
- Serialization format.
- Network failures.
- Timeouts.
- Connection pooling.
- Authentication.
- TLS.
- Cluster behavior.
- Partial outages.

### 3.3 Multi-Tier Cache

صمم قابلية دعم:

- L1: Memory.
- L2: Local Disk أو Distributed Cache حسب التنفيذ.
- L3: External Storage عند الحاجة.

لا تفرض جميع الطبقات على كل Deployment.

وثّق:

- Lookup order.
- Write policy.
- Eviction.
- Invalidation.
- Failure behavior.
- Consistency guarantees.

لا تدّعِ Strong Consistency ما لم تكن مضمونة فعليًا.

### 3.4 Invalidation

دعم:

- Purge by key.
- Purge by URL.
- Purge by tags إذا كانت مدعومة.
- Namespace invalidation.
- Administrative invalidation.
- Tenant isolation.

ضع حماية من Purge غير المصرح به.

### 3.5 Revalidation and Stale Content

ادرس:

- Stale-while-revalidate.
- Stale-if-error.
- Background refresh.
- Conditional requests.
- Revalidation concurrency.
- Failure fallback.

يجب تحديد السلوك بدقة، وعدم تقديم stale content إذا كانت السياسة تمنعه.

### 3.6 Cache Security

- منع Cache poisoning.
- منع cross-tenant leakage.
- حماية Authorization.
- حماية Cookies.
- عدم تسريب أسرار ضمن Cache Keys.
- التحقق من Vary.
- ضبط صلاحيات التخزين.
- حماية Redis credentials.
- تحديد حدود عمليات Purge.

## 4. Observability

أضف:

- Hit ratio.
- Miss ratio.
- Evictions.
- Stored bytes.
- Entries.
- Provider latency.
- Revalidation results.
- Purge counts.
- Backend errors.
- Stampede events.

## 5. Testing

- Real Redis integration tests.
- Provider contract tests.
- Multi-tier behavior.
- Invalidation propagation.
- Concurrent writes.
- Distributed failure.
- Timeout.
- Recovery.
- Tenant isolation.
- Revalidation.
- Cache poisoning.
- Benchmarks.

استخدم Testcontainers أو بيئة اختبار مناسبة إذا كانت متاحة ومبررة، ولا تجعل الاختبارات الحقيقية تعتمد على خدمة عامة غير مضمونة.

## 6. Acceptance Criteria

- Custom Provider API موثق ومختبر.
- Distributed Provider حقيقي عند اعتماد Redis أو البديل.
- لا يوجد ادعاء دعم Multi-tier دون تنفيذ حقيقي.
- سلوك الاتساق موثق.
- Purge آمن.
- لا يوجد cross-tenant leakage في الاختبارات.
- Provider failure له سلوك معروف.

## 7. Deliverables

- Custom Provider API.
- Distributed provider.
- Multi-tier design.
- Purge/revalidation implementation.
- Security tests.
- Operational documentation.
- Benchmarks.
- ADRs.

---

# WP-016: HTTP/3 & QUIC Foundation

## 1. Objective

إضافة دعم HTTP/3 الحقيقي في Taiz دون انتظار دعم Pingora الأصلي، مع الحفاظ على فصل QUIC Transport عن HTTP Pipeline.

الهدف الأول هو دعم استقبال HTTP/3 (Inbound HTTP/3) بصورة فعلية.

## 2. Prerequisites

- WP-004 Proxy Engine Abstraction.
- WP-005 Pingora Integration.
- WP-006 HTTP Proxy Pipeline.
- WP-010 Network Management.
- Runtime Architecture ADR.

## 3. Mandatory Technology Evaluation

يجب مقارنة الخيارات الفعلية التالية، مع التحقق من حالتها وإصداراتها الحالية:

- Quinn + h3 + h3-quinn.
- Cloudflare quiche.
- s2n-quic مع تكامل HTTP/3 مناسب.
- أي خيار ناضج آخر يثبت توافقه.

لا تختَر مكتبة بناءً على التفضيل الشخصي فقط.

قيّم:

- Maturity.
- Maintenance.
- Tokio compatibility.
- QUIC support.
- HTTP/3 support.
- TLS 1.3.
- QPACK.
- Flow control.
- Streaming.
- Connection migration.
- API stability.
- Performance.
- License.
- Operational complexity.

أنشئ ADR يشرح القرار والبدائل.

## 4. Scope

### 4.1 QUIC Transport

دعم:

- UDP socket lifecycle.
- QUIC connection lifecycle.
- Connection IDs.
- Stream lifecycle.
- Flow control.
- Congestion control حسب المكتبة.
- Timeouts.
- Idle timeout.
- Connection termination.
- Graceful shutdown.

### 4.2 HTTP/3

دعم HTTP/3 عبر مكتبة فعلية.

يجب تغطية:

- Request handling.
- Response handling.
- Multiple streams.
- Header compression via QPACK.
- Flow control.
- Backpressure.
- Cancellation.
- Streaming bodies.
- Error mapping.

لا تنفذ QPACK أو QUIC بنفسك.

### 4.3 TLS

HTTP/3 يتطلب TLS 1.3 عبر QUIC.

يجب التحقق من:

- Certificate validation.
- SNI.
- ALPN.
- Certificate rotation.
- Private key handling.
- TLS error mapping.

### 4.4 Proxy Integration

أنشئ HTTP/3 ingress adapter يربط طلبات HTTP/3 بعقود HTTP Pipeline المشتركة.

لا تكرر منطق:

- Routing.
- Authentication hooks.
- Cache.
- Resilience.
- Observability.
- Response policies.

يجب أن يعاد استخدام المنطق المشترك حيث يسمح التصميم بذلك.

### 4.5 0-RTT

لا تفعّل 0-RTT افتراضيًا.

إذا تمت دراسته، يجب توثيق مخاطر Replay وتحديد السياسات التي تسمح به والطلبات التي تمنعه.

## 5. Runtime and Resource Management

- استخدم Tokio وفق Runtime Architecture ADR.
- لا تنشئ Runtime ثانيًا بلا ضرورة مثبتة.
- افصل UDP listener lifecycle عن HTTP request lifecycle.
- حدد حدود الاتصالات والـstreams.
- ضع backpressure limits.
- امنع تسرب الموارد عند cancellation.
- دعم graceful shutdown.

## 6. Testing

- HTTP/3 real client interoperability.
- TLS certificate validation.
- Invalid certificates.
- ALPN negotiation.
- Multiple concurrent streams.
- Streaming.
- Large payloads.
- Flow control.
- Client disconnect.
- Server shutdown.
- Connection timeout.
- Malformed requests.
- Resource exhaustion.
- HTTP/2 and HTTP/3 coexistence.
- Benchmarks.

لا يكفي اختبار Mock أو اختبار إنشاء QUIC connection فقط.

## 7. Acceptance Criteria

- HTTP/3 inbound حقيقي.
- مكتبة مختارة عبر ADR.
- TLS 1.3 يعمل عبر QUIC.
- HTTP/3 client حقيقي ينجح في الاتصال والطلبات.
- Streaming وcancellation يعملان.
- Proxy Pipeline يعاد استخدامه.
- لا توجد إعادة كتابة للبروتوكول.

## 8. Deliverables

- HTTP/3 ADR.
- QUIC adapter.
- HTTP/3 ingress implementation.
- Configuration.
- Interoperability tests.
- Performance benchmarks.
- Security notes.
- docs.rs documentation.

---

# WP-017: Advanced Protocol & Transport Integration

## 1. Objective

استكمال طبقة البروتوكولات والنقل لتصبح HTTP/1.1 وHTTP/2 وHTTP/3 وTLS وmTLS متكاملة ضمن بنية موحدة، مع دعم HTTP/3 upstream عند ملاءمته.

## 2. Prerequisites

- WP-010.
- WP-016.
- WP-005 وWP-006.
- Runtime ADR.

## 3. Scope

### 3.1 Inbound and Outbound Separation

افصل بين:

- Inbound protocol handling.
- Outbound upstream protocol handling.

لا تفترض أن دعم HTTP/3 inbound يعني دعم HTTP/3 outbound.

### 3.2 Outbound HTTP/3

ادرس إمكانية الاتصال بـHTTP/3 upstream.

يجب أن يدعم التصميم:

- Protocol negotiation.
- TLS validation.
- ALPN.
- Connection reuse.
- Timeouts.
- Stream cancellation.
- Retry safety.
- Failure mapping.

إذا لم يكن outbound HTTP/3 جاهزًا للاستخدام الإنتاجي، فوثّق أنه غير مدعوم بدل تقديمه على أنه مكتمل.

### 3.3 TLS and mTLS

استكمل:

- TLS 1.2/1.3 حسب البروتوكول والمكتبة.
- Server certificates.
- Client certificates.
- CA configuration.
- Certificate rotation.
- SNI.
- ALPN.
- Client identity extraction.
- Certificate validation.
- Revocation strategy عند الحاجة.

لا تكتب TLS cryptography بنفسك.

### 3.4 Protocol Translation

ادرس سيناريوهات:

- HTTP/3 client -> HTTP/1.1 upstream.
- HTTP/3 client -> HTTP/2 upstream.
- HTTP/2 client -> HTTP/1.1 upstream.
- HTTP/1.1 client -> HTTP/2 upstream.

حدد القيود المتعلقة بـheaders وtrailers وstreaming وconnection semantics.

### 3.5 Connection Lifecycle

- Pooling.
- Reuse.
- Idle connections.
- Draining.
- Connection limits.
- Graceful shutdown.
- TLS session behavior.
- QUIC migration support إذا كانت المكتبة تدعمه.

لا تعِد تنفيذ connection pool موجود في Pingora إذا كان مناسبًا.

## 4. Testing

- Real TLS and mTLS.
- Certificate rotation.
- Invalid CA.
- SNI.
- ALPN.
- Protocol translation.
- Upstream failures.
- Connection reuse.
- HTTP/3 outbound interoperability.
- Graceful drain.
- Concurrent traffic.
- Load and stress tests.

## 5. Acceptance Criteria

- Inbound/outbound capabilities موثقة بصورة منفصلة.
- TLS/mTLS يعملان فعليًا.
- HTTP protocol interoperability مختبر.
- لا يوجد تضارب في connection pooling.
- جميع القيود موثقة.

---

# WP-018: Wasmtime Extension Runtime

## 1. Objective

إضافة Extension Runtime يسمح للمستخدمين بتوسيع Taiz باستخدام WebAssembly دون الحاجة إلى تعديل النواة أو إعادة بناء Taiz لكل إضافة.

يجب أن يبقى Wasmtime معزولًا عن Domain وProxy Engine.

## 2. Prerequisites

- Domain contracts مستقرة.
- Runtime Lifecycle.
- Observability.
- Configuration.
- Proxy Pipeline.
- Security architecture foundation.

## 3. Mandatory Evaluation

افحص:

- Wasmtime.
- WASI.
- Component Model.
- WIT.
- Async support.
- Host function model.
- Fuel.
- Memory limits.
- Store lifecycle.
- Module caching.
- Compilation caching.
- Version compatibility.

استخدم Wasmtime بدل بناء WASM runtime خاص.

## 4. Extension Architecture

قسّم النظام إلى:

1. Extension Registry.
2. Extension Metadata.
3. Extension Loader.
4. Extension Validator.
5. Wasmtime Runtime Adapter.
6. Host Capability Manager.
7. Extension Instance Manager.
8. Extension Lifecycle.
9. Extension Observability.

يجب أن تكون إدارة الإضافات منفصلة عن تشغيلها أثناء الطلبات.

## 5. Extension ABI

حدد ABI versioned ومستقرًا.

قيّم WIT وComponent Model بدل اختراع serialization format خاص دون حاجة.

يجب تحديد:

- ABI version.
- Extension identity.
- Version.
- Capabilities.
- Input types.
- Output types.
- Error types.
- Compatibility.
- Lifecycle hooks.

لا تسمح بتسرب أنواع Rust الداخلية أو Pingora إلى ABI.

## 6. Supported Extension Points

صمم نقاط التوسعة تدريجيًا:

- Request inspection.
- Request modification ضمن صلاحيات محددة.
- Response inspection.
- Response modification ضمن صلاحيات محددة.
- Routing policy.
- Authentication policy.
- Authorization policy.
- Load balancing policy.
- Cache policy.
- Traffic policy.
- Custom metadata.

لا تجعل كل Extension تعمل تلقائيًا على كل Request.

يجب تحديد مكان التنفيذ ووقت استدعاء الإضافة وتكلفته.

## 7. Sandbox and Security

إلزامي:

- Fuel limits.
- Memory limits.
- Execution timeout.
- Cancellation.
- Concurrency limits.
- Host capability permissions.
- No filesystem access by default.
- No network access by default.
- No raw OS access.
- No unrestricted process spawning.
- No unrestricted shared-state access.
- Error isolation.

لا يمكن للإضافة تجاوز Mandatory Security Controls.

يجب منع Extension من تعطيل سياسات الحماية الأساسية أو الوصول إلى أسرار لا تملك صلاحية الوصول إليها.

## 8. Performance

- Compile/cache modules appropriately.
- Reuse instances عند سلامة التصميم.
- لا تعِد compile لكل Request.
- لا تنشئ instance بلا حدود.
- ضع quotas.
- قس overhead لكل Extension.
- قارن Rust-native policy مع WASM policy.
- ادعم تعطيل Extension دون تعطيل Taiz.

## 9. Lifecycle

دعم:

- Install.
- Validate.
- Load.
- Enable.
- Disable.
- Reload.
- Unload.
- Version update.
- Rollback.
- Failure handling.

يجب أن يكون نشر Extension متوافقًا مع Runtime Generations.

## 10. Testing

- Valid and invalid modules.
- ABI compatibility.
- Fuel exhaustion.
- Memory exhaustion.
- Timeout.
- Cancellation.
- Host capability denial.
- Filesystem/network access denial.
- Panic/trap isolation.
- Concurrent invocations.
- Module reload.
- Version incompatibility.
- Performance overhead.
- Security regression.

## 11. Acceptance Criteria

- Wasmtime يعمل فعليًا.
- ABI موثق ومختبر.
- Sandbox limits حقيقية.
- Extension لا تستطيع الوصول إلى صلاحيات غير ممنوحة.
- Runtime failure لا يؤدي إلى انهيار Proxy.
- لا يوجد WASM runtime مخصص من Taiz.
- Extension lifecycle واضح.

## 12. Deliverables

- Extension architecture ADR.
- ABI/WIT definitions.
- Wasmtime adapter.
- Capability system.
- Extension lifecycle.
- Configuration.
- Security tests.
- Benchmarks.
- Developer documentation.

---

# PHASE 2 — CLOUD-NATIVE

# WP-019: Kubernetes Gateway API Integration

## 1. Objective

جعل Taiz يعمل بصورة أصلية في Kubernetes عبر دعم Kubernetes Gateway API، دون جعل Kubernetes شرطًا لتشغيل Taiz.

يجب أن يظل Standalone deployment مدعومًا بالكامل.

## 2. Prerequisites

- Configuration.
- Runtime Generations.
- Routing.
- Proxy Engine.
- TLS.
- HTTP/2.
- HTTP/3 عند الحاجة.
- Health and Observability.

## 3. Mandatory Audit

افحص:

- `kube-rs`.
- Kubernetes client ecosystem.
- Gateway API specifications.
- Available Rust controller libraries.
- Watch/reconciliation patterns.
- CRD version compatibility.

لا تنشئ Kubernetes API client خاصًا.

## 4. Gateway API Resources

ادرس دعم الموارد الرسمية:

- GatewayClass.
- Gateway.
- HTTPRoute.
- GRPCRoute.
- TLSRoute عند دعمها.
- ReferenceGrant.
- Backend references.
- Parent references.
- Listener configuration.

لا تدّعِ دعم Resource لم تنفذه واختبرته.

يجب توثيق أي Gateway API versions مدعومة.

## 5. Controller Architecture

أنشئ Kubernetes Adapter منفصلًا عن Core.

مسؤولياته:

1. Watch Kubernetes resources.
2. Parse desired resources.
3. Validate references.
4. Resolve dependencies.
5. Detect conflicts.
6. Build Taiz configuration model.
7. Publish Runtime Generation.
8. Update Kubernetes Status Conditions.

لا تجعل Kubernetes controller يكتب مباشرة في Pingora internals.

## 6. Reconciliation

يجب أن تكون العملية:

- Idempotent.
- Retryable.
- Observable.
- Safe under duplicate events.
- Safe under out-of-order events.
- Safe under partial resource updates.

ادعم:

- Exponential backoff.
- Bounded queues.
- Cancellation.
- Reconciliation concurrency limits.
- Dependency tracking.

## 7. Status and Conditions

يجب تحديث Status بصدق.

استخدم Conditions التي تحددها Gateway API قدر الإمكان.

يجب توضيح:

- Accepted.
- Programmed.
- ResolvedRefs.
- Conflicted.
- Invalid configuration.
- Pending dependencies.

لا تعرض Resource على أنها Programmed قبل نجاح نشر Runtime Generation فعليًا.

## 8. Security and RBAC

- Least privilege.
- Namespace isolation.
- ReferenceGrant validation.
- Secret access restrictions.
- Avoid broad cluster permissions.
- Protect cross-namespace references.

## 9. Testing

- Real Kubernetes API integration.
- CRD compatibility.
- Resource create/update/delete.
- Out-of-order events.
- Missing references.
- Invalid references.
- Conflict handling.
- Status updates.
- Reconciliation retry.
- Controller restart.
- Runtime publish failure.
- Namespace isolation.
- RBAC tests.

## 10. Acceptance Criteria

- Gateway API resources المدعومة تعمل فعليًا.
- Reconciliation صحيح وقابل لإعادة المحاولة.
- Status يعكس الحالة الحقيقية.
- لا توجد صلاحيات Kubernetes أوسع من الحاجة.
- Kubernetes Adapter مستقل.
- Standalone لا يتأثر.

---

# WP-020: Cloud-Native Operations & Deployment

## 1. Objective

تحويل Taiz إلى منتج قابل للتشغيل والإدارة في Kubernetes وDocker وLinux production environments.

## 2. Scope

### 2.1 Deployment

توفير:

- Container image.
- Kubernetes manifests.
- Helm chart.
- Standalone deployment instructions.
- Docker deployment.
- Configuration examples.

### 2.2 Container Security

- Non-root execution where possible.
- Read-only filesystem where possible.
- Minimal Linux capabilities.
- Resource limits.
- Secure secret mounting.
- Image scanning.
- Reproducible builds.
- SBOM.
- Image provenance/signing strategy.

### 2.3 Kubernetes Operations

- Readiness probes.
- Liveness probes.
- Startup probes.
- Graceful termination.
- Pod disruption behavior.
- Rolling upgrade.
- Resource requests/limits.
- Service exposure.
- Certificate management integration.

### 2.4 Shutdown and Upgrade

يجب تحديد ترتيب:

1. Stop accepting new connections where appropriate.
2. Mark instance as draining.
3. Stop or reduce new routing.
4. Allow in-flight requests to finish.
5. Enforce maximum drain timeout.
6. Release resources.
7. Exit cleanly.

لا تفترض أن كل اتصالات QUIC وHTTP يمكن إنهاؤها بنفس طريقة TCP.

### 2.5 Multi-Instance Operation

- Instance identity.
- Health.
- Readiness.
- Discovery integration.
- Load distribution.
- Rolling upgrades.
- Failure detection.

لا تنفذ Distributed Control Plane كاملًا هنا؛ ذلك ضمن WP-023.

## 3. Testing

- Container startup.
- Non-root behavior.
- Resource limits.
- Pod restart.
- Rolling upgrade.
- Graceful shutdown.
- Readiness/liveness.
- Certificate rotation.
- Traffic draining.
- Configuration persistence.
- Failure recovery.

## 4. Acceptance Criteria

- تشغيل قابل للتكرار.
- Helm chart يعمل في بيئة اختبار.
- Shutdown آمن.
- Readiness يعكس القدرة الفعلية على استقبال الطلبات.
- الوثائق لا تعتمد على إعدادات غير موجودة.

---

# PHASE 3 — SECURITY & TRAFFIC MANAGEMENT

# WP-021: Security Engine Foundation

## 1. Objective

بناء Security Engine مستقل يوفّر سياسات حماية موحدة لطلبات Taiz، دون ربط منطق الحماية بمحرك Pingora أو أي Proxy Engine معين.

## 2. Scope

### 2.1 Security Domain

العقود الأساسية:

- SecurityContext.
- SecurityDecision.
- SecurityPolicy.
- SecurityRule.
- Identity.
- Principal.
- AuthenticationResult.
- AuthorizationResult.
- SecurityError.

### 2.2 Authentication

ادرس دعم:

- JWT validation.
- OIDC integration.
- mTLS identity.
- External authentication.
- API keys عند الحاجة.
- Identity provider adapters.

لا تبنِ Identity Provider كاملًا من الصفر إذا كانت هناك حلول مناسبة.

### 2.3 Authorization

- Route-based authorization.
- Resource-based authorization.
- Role-based policies.
- Attribute-based policies عند الحاجة.
- Tenant-aware policies.
- Default-deny options.

### 2.4 Request Validation

- Header validation.
- Request size limits.
- Method restrictions.
- Host validation.
- Path normalization.
- Invalid framing rejection.
- Content-length consistency.
- Suspicious input controls.

يجب عدم إنشاء Parser ثانٍ لمجرد تنفيذ فحوص HTTP.

### 2.5 WAF Foundation

ضع أساسًا قابلًا للتوسعة لـWAF policies.

لا تدّعِ وجود WAF كامل بمجرد إضافة مجموعة قواعد بسيطة.

افصل:

- Rule definitions.
- Rule execution.
- Rule matching.
- Rule actions.
- False-positive handling.
- Rule versioning.

### 2.6 Integration

يجب تحديد موضع Security Engine في HTTP Pipeline وترتيب تنفيذه بالنسبة إلى:

- Authentication.
- Authorization.
- Routing.
- Cache.
- Upstream selection.
- Extensions.

لا تسمح لـCache بإرجاع محتوى خاص قبل التحقق من صلاحية المستخدم وسياسة Cache.

## 3. Security Requirements

- Secure defaults.
- Secret redaction.
- Constant-time comparisons عند الحاجة.
- Token expiry validation.
- Issuer/audience validation.
- Key rotation.
- Replay protections حيث يلزم.
- Bounded external auth calls.
- Fail-open/fail-closed configurable only where safe and explicit.

## 4. Testing

- Valid/invalid JWT.
- Expired token.
- Wrong issuer/audience.
- Key rotation.
- mTLS identity.
- Unauthorized access.
- Tenant isolation.
- Invalid headers.
- Request size.
- External auth timeout.
- External auth outage.
- Policy conflicts.
- Cache/security interaction.

## 5. Acceptance Criteria

- Security contracts مستقلة.
- Authentication وAuthorization منفصلان.
- لا توجد صلاحيات افتراضية واسعة.
- Security Engine متكامل مع Pipeline.
- جميع قرارات fail-open/fail-closed موثقة.

---

# WP-022: Traffic Policies, Rate Limiting & Traffic Shaping

## 1. Objective

إنشاء Traffic Policy Engine يسمح بالتحكم في الطلبات والحصص والسرعات والأولوية، مع عدم تكرار مسؤوليات Resilience.

## 2. Scope

### 2.1 Policy Model

دعم سياسات قابلة للتطبيق على:

- Global.
- Tenant.
- Listener.
- Route.
- Client identity.
- IP/network.
- Upstream group.
- API key.

### 2.2 Rate Limiting

قيّم:

- Token Bucket.
- Leaky Bucket.
- Sliding Window.
- Fixed Window.

اختر الخوارزميات وفق الدقة والأداء والذاكرة.

لا تنفذ جميع الخوارزميات دون حاجة عملية.

### 2.3 Quotas

دعم:

- Request quotas.
- Time-based quotas.
- Burst limits.
- Per-tenant limits.
- Per-route limits.

### 2.4 Traffic Shaping

ادرس:

- Request scheduling.
- Priority classes.
- Concurrency limits.
- Bandwidth limits.
- Queue limits.
- Fairness.

### 2.5 Distributed Rate Limiting

قيّم Redis أو Provider آخر.

يجب توثيق consistency وlatency والتعامل مع outage.

### 2.6 Separation from Resilience

- Rate limiting: حماية الموارد وتطبيق سياسات الاستهلاك.
- Resilience: التعامل مع فشل upstream ومحاولات الإعادة وtimeouts وcircuit breaking.

لا تدمج المسؤوليتين في Coordinator واحد.

## 3. Testing

- Token bucket correctness.
- Concurrent requests.
- Burst behavior.
- Quota reset.
- Tenant isolation.
- Distributed state.
- Backend outage.
- Queue saturation.
- Cancellation.
- Policy priority.
- Performance.

## 4. Acceptance Criteria

- سياسات مستقلة.
- لا تكرر Resilience.
- يوجد سلوك واضح عند فشل التخزين الموزع.
- لا توجد memory growth غير محدودة.
- نتائج الاختبارات تثبت حدود الاستهلاك.

---

# WP-023: Multi-Tenant & Distributed Management Foundation

## 1. Objective

وضع الأساس الذي يسمح بإدارة عدة Tenants وعدة Taiz Instances، مع إمكانية اختيار الإدارة المركزية أو اللامركزية دون فرض نموذج واحد على جميع العملاء.

هذه الحزمة ليست تنفيذ Management API كاملًا.

## 2. Scope

### 2.1 Tenant Model

- Tenant identity.
- Tenant namespace.
- Resource ownership.
- Tenant quotas.
- Isolation boundaries.
- Tenant-aware configuration.
- Tenant-aware Cache.
- Tenant-aware Security.

يجب ألا يؤدي Tenant ID collision إلى مشاركة موارد بين العملاء.

### 2.2 Instance Identity

كل Instance تحتاج إلى:

- Stable identity.
- Runtime state.
- Health state.
- Version information.
- Capabilities.
- Last heartbeat.
- Desired configuration reference.
- Observed generation.

### 2.3 Desired and Observed State

افصل:

- Desired state.
- Applied state.
- Observed state.

يجب أن تكون حالة كل Instance قابلة للتفسير.

### 2.4 Centralized and Decentralized Modes

ادعم تصميمًا يسمح بـ:

**Centralized Mode**
- مصدر مركزي للحالة المطلوبة.
- توزيع التغييرات على Instances.
- متابعة حالة التطبيق.

**Decentralized Mode**
- كل Instance أو مجموعة تدير نطاقها.
- تنسيق محدود عند الحاجة.
- عدم الاعتماد على Control Plane مركزي في مسار الطلبات.

لا تفرض Distributed Consensus معقدًا على MVP.

### 2.5 Communication

ادرس gRPC مع mTLS للاتصال الداخلي.

يجب أن تحدد:

- Identity.
- Authentication.
- Authorization.
- Version compatibility.
- Message schemas.
- Timeouts.
- Retry policy.
- Backpressure.
- Heartbeat behavior.

### 2.6 Failure Handling

- Controller outage.
- Instance outage.
- Network partition.
- Stale configuration.
- Duplicate commands.
- Delayed messages.
- Reconnection.

يجب ألا يؤدي انقطاع Control Plane إلى توقف Data Plane عن خدمة آخر إعداد صالح.

## 3. Testing

- Tenant isolation.
- Instance registration.
- Heartbeats.
- Stale state.
- Duplicate updates.
- Network interruption.
- Reconnection.
- Version mismatch.
- Centralized mode.
- Decentralized mode.
- Failure recovery.

## 4. Acceptance Criteria

- Tenant isolation موثق ومختبر.
- Instance identity واضحة.
- Desired/Observed state منفصلان.
- الاتصال الداخلي آمن.
- لا توجد ضرورة لوجود Control Plane مركزي كي يعمل Data Plane.

---

# WP-024: Final Production Validation & Acceptance

## 1. Objective

تنفيذ مراجعة شاملة للنظام بعد إضافة Cache وHTTP/3 وWasmtime وKubernetes وSecurity وTraffic Policies.

WP-013 يظل Baseline Integration Validation، ولا يُعتبر بديلًا عن القبول الإنتاجي النهائي.

## 2. Mandatory Audit

راجع جميع WPs من 001 إلى 023.

أنشئ جدولًا يصنف كل ميزة إلى:

- Real implementation.
- Partial implementation.
- Contract only.
- Mock only.
- Not implemented.
- Blocked.

لا تخلط بينها.

## 3. End-to-End Scenarios

اختبر:

1. HTTP/1.1 request.
2. HTTP/2 request.
3. HTTP/3 request.
4. TLS and mTLS.
5. Routing.
6. Load balancing.
7. Health checking.
8. Resilience.
9. Cache hit/miss.
10. Cache provider failure.
11. Wasmtime extension execution.
12. Extension timeout.
13. Security policy enforcement.
14. Rate limiting.
15. Kubernetes reconciliation.
16. Configuration reload.
17. Runtime generation switch.
18. Graceful shutdown.
19. Observability export outage.
20. Instance restart.

## 4. Performance

قياس:

- Throughput.
- p50/p95/p99 latency.
- CPU.
- Memory.
- Connection count.
- Cache overhead.
- HTTP/3 overhead.
- Extension overhead.
- Security policy overhead.
- Rate limiting overhead.

قارن الأداء مع Baseline ثابت، واذكر Hardware وOS وConfiguration.

لا تنشر أرقامًا غير قابلة لإعادة الإنتاج.

## 5. Reliability

اختبر:

- Upstream outage.
- DNS failure.
- Cache outage.
- Redis outage.
- OTLP outage.
- Kubernetes API outage.
- Extension trap.
- Memory pressure.
- Connection exhaustion.
- Shutdown under load.

## 6. Security Validation

- Dependency audit.
- License audit.
- Secret leakage.
- Tenant isolation.
- Cache isolation.
- Plugin sandbox.
- TLS validation.
- Management access boundaries.
- Container security.

## 7. Acceptance Criteria

- كل ميزة مصنفة بصدق.
- جميع الاختبارات الحرجة موثقة.
- لا توجد أخطاء حرجة غير معالجة.
- توجد Performance Baseline.
- توجد Reliability Report.
- توجد Security Report.
- توجد Known Limitations.
- لا يبدأ بناء Management API قبل فهم قدرات النظام الفعلية.

---

# PHASE 4 — MANAGEMENT CONTROL PLANE & API

# WP-025: Management Control Plane Core

## 1. Objective

إنشاء Control Plane مستقل منطقيًا عن Data Plane، يملك منطق الإدارة وإدارة الموارد وتنسيق التغييرات، دون ربطه بواجهة REST أو gRPC معينة.

## 2. Prerequisites

WP-024 يجب أن يثبت قدرات النظام الفعلية.

## 3. Architecture

افصل:

- Management Domain.
- Application Services.
- Resource Registry.
- Configuration Management.
- Runtime Bridge.
- Instance Registry.
- Capability Registry.
- Event Publication.
- Persistence interfaces.

لا تجعل Control Plane يعتمد مباشرة على Pingora.

## 4. Management Services

أنشئ خدمات إدارية بحسب القدرات الموجودة فعلًا:

- Configuration Management.
- Listener Management.
- Route Management.
- Upstream Management.
- Load Balancing Management.
- Health Management.
- Resilience Management.
- Cache Management.
- Network Management.
- Extension Management.
- Security Management.
- Traffic Policy Management.
- Kubernetes Status/Integration.
- Instance Management.

لا تضف API لإدارة ميزة غير منفذة.

## 5. Runtime Bridge

يجب أن يربط Control Plane بـRuntime Lifecycle عبر عقود واضحة.

يدعم:

- Validate.
- Prepare.
- Publish.
- Observe.
- Rollback.
- Generation tracking.
- Failure reporting.

لا تجعل Management Service تعد العميل بنجاح التغيير قبل معرفة نتيجة نشر Runtime Generation.

## 6. Concurrency and Consistency

- Optimistic concurrency.
- Expected generation.
- Conflict detection.
- Idempotency.
- Transaction boundaries.
- Rollback semantics.

لا تفترض أن كل التغييرات قابلة للتراجع بعد تطبيقها على موارد النظام.

## 7. Persistence

حدد ما الذي يحتاج Persistence وما الذي يمكن إعادة بنائه.

لا تضف قاعدة بيانات إلزامية دون مبرر.

ادرس:

- Embedded persistence.
- External database.
- Kubernetes as desired-state source.
- File-based standalone configuration.

## 8. Testing

- Service unit tests.
- Runtime bridge integration.
- Generation conflicts.
- Concurrent updates.
- Rollback.
- Partial failures.
- Persistence recovery.
- Multi-instance behavior.

## 9. Acceptance Criteria

- Control Plane مستقل عن Transport.
- لا يعتمد على Pingora internals.
- لا يعلن نجاح نشر لم يحدث.
- إدارة الموارد مبنية على قدرات حقيقية.
- العقود جاهزة لتعرض عبر REST وgRPC.

---

# WP-026: Management API — REST & gRPC

## 1. Objective

إنشاء Management API متكاملة تمكّن أي عميل خارجي من إدارة Taiz، وتكون الأساس الذي سيعتمد عليه Rust SDK وTypeScript SDK وCLI وواجهات UI.

## 2. Prerequisites

- WP-024.
- WP-025.
- Management Domain contracts.
- Security foundation.

## 3. API Architecture

افصل:

1. Management Application Services.
2. REST Transport.
3. gRPC Transport.
4. API Serialization.
5. Authentication integration.
6. Error mapping.
7. Versioning.

استخدم Axum للـREST وTonic للـgRPC بعد فحص الإصدارات والتوافق.

## 4. REST API

اعتمد API versioning واضحًا مثل `/api/v1`.

يجب تحديد موارد الإدارة وعملياتها.

أمثلة مجموعات الموارد:

- System.
- Capabilities.
- Runtime.
- Configurations.
- Listeners.
- Routes.
- Upstreams.
- Load Balancing.
- Health.
- Resilience.
- Cache.
- Network.
- Extensions.
- Security.
- Traffic Policies.
- Instances.
- Kubernetes integration.

هذه أمثلة لمجموعات الموارد وليست تصريحًا بإضافة Endpoints غير مدعومة.

## 5. gRPC API

- Versioned protobuf packages.
- Typed request/response.
- Error mapping.
- Deadlines.
- Cancellation.
- Streaming support عند الحاجة.
- Backward compatibility.

يجب أن يتوافق REST وgRPC في معنى العمليات، لا أن يكون لكل واحد منطق أعمال مستقل.

## 6. API Semantics

يجب دعم:

- Consistent error model.
- Request validation.
- Pagination.
- Filtering.
- Sorting عند الحاجة.
- Idempotency keys.
- ETags.
- If-Match.
- Optimistic concurrency.
- Resource versioning.
- Capability discovery.
- API deprecation policy.

لا تسمح لعمليات التعديل المتزامنة بأن تستبدل إعدادات بعضها دون اكتشاف التعارض.

## 7. OpenAPI and Documentation

استخدم utoipa أو أداة مناسبة بعد التحقق من توافقها.

يجب توفير:

- OpenAPI document.
- API reference.
- Authentication documentation.
- Error reference.
- Examples.
- Versioning policy.

يجب أن تكون المواصفات مطابقة للتنفيذ الفعلي.

## 8. Management Listener Security

- لا تعرض Management API على Public Interface افتراضيًا.
- استخدم Loopback أو إعدادًا آمنًا مناسبًا.
- دعم TLS.
- ربط AuthN/AuthZ.
- Rate limits للعمليات الإدارية.
- حماية العمليات الحساسة.

## 9. Testing

- REST contract tests.
- gRPC contract tests.
- OpenAPI validation.
- Authentication integration.
- Error consistency.
- Pagination.
- Idempotency.
- ETag/If-Match.
- Concurrent updates.
- API compatibility.
- Unauthorized access.

## 10. Acceptance Criteria

- REST API حقيقية.
- gRPC API حقيقية.
- Transport لا يحتوي منطق الأعمال الأساسي.
- OpenAPI مطابق.
- جميع القدرات المنشورة موجودة فعلًا.
- Error model موحد.
- إدارة الموارد آمنة ومتوافقة.

---

# WP-027: Management Authentication, RBAC & Audit

## 1. Objective

حماية Management Plane وتوفير نظام صلاحيات قابل للتوسعة ومناسب للتشغيل الفردي والمؤسسي.

## 2. Scope

### 2.1 Authentication

ادرس:

- OIDC.
- JWT.
- mTLS.
- Local bootstrap credentials.
- External identity providers.

لا تكتب Identity Provider من الصفر.

### 2.2 Authorization

دعم:

- Roles.
- Permissions.
- Scopes.
- Resource-level access.
- Tenant-level access.
- Read-only access.
- Administrative access.

### 2.3 RBAC

أمثلة للأدوار التي يمكن اعتمادها:

- Super Admin.
- Administrator.
- Operator.
- Security Administrator.
- Viewer.
- Tenant Administrator.

يجب أن تكون الأدوار قابلة للتخصيص، ولا تجعل أسماء الأدوار ثابتة داخل كل Business Logic.

### 2.4 Audit Logs

سجل العمليات الإدارية المهمة:

- Actor.
- Action.
- Target resource.
- Timestamp.
- Result.
- Request correlation ID.
- Relevant generation/version.

لا تسجل Secrets أو بيانات حساسة.

### 2.5 Audit Integrity

ادرس:

- Append-only storage.
- Tamper-evident records.
- Retention.
- Export.
- Failure handling.

لا تدّعِ مقاومة التلاعب دون آلية مثبتة.

## 3. Testing

- Unauthorized access.
- Role permissions.
- Tenant isolation.
- Resource access.
- Token expiry.
- Revocation.
- mTLS identity.
- Audit generation.
- Secret redaction.
- Permission changes.
- Privilege escalation tests.

## 4. Acceptance Criteria

- Authentication وAuthorization منفصلان.
- RBAC يعمل فعليًا.
- Default management access آمن.
- العمليات الحساسة مسجلة.
- لا توجد صلاحيات واسعة افتراضيًا.

---

# WP-028: Management Events & Streaming

## 1. Objective

توفير Event System يمكّن العملاء والواجهات من متابعة حالة Taiz والتغييرات والعمليات بصورة مستمرة، دون الحاجة إلى Polling دائم.

## 2. Scope

### 2.1 Event Model

تعريف Events versioned مثل:

- ConfigurationChanged.
- RuntimeGenerationPublished.
- RuntimeGenerationFailed.
- ListenerStateChanged.
- UpstreamHealthChanged.
- CacheProviderStateChanged.
- ExtensionLifecycleChanged.
- SecurityPolicyChanged.
- TrafficPolicyChanged.
- InstanceStateChanged.
- KubernetesReconciliationChanged.

يجب أن تكون Events مستقلة عن Transport.

### 2.2 Transport Options

ادرس:

- Server-Sent Events.
- WebSocket.
- gRPC Streaming.

اختر الاستخدام المناسب لكل نوع.

لا تضف ثلاثة بروتوكولات لمجرد التعدد إذا كان اثنان كافيين.

### 2.3 Event Delivery

حدد:

- At-most-once أو at-least-once semantics.
- Event IDs.
- Ordering guarantees.
- Replay.
- Resume cursor.
- Retention.
- Duplicate handling.
- Backpressure.
- Slow consumer behavior.

لا تدّعِ exactly-once delivery دون آلية تثبتها.

### 2.4 Reliability

- Bounded queues.
- Per-client limits.
- Slow consumer disconnection.
- Event persistence policy.
- Event filtering.
- Tenant isolation.
- Authentication.
- Authorization.

## 3. Testing

- Event ordering.
- Duplicate delivery.
- Reconnect.
- Resume.
- Slow consumers.
- Queue saturation.
- Client cancellation.
- Authorization.
- Tenant isolation.
- Server shutdown.

## 4. Acceptance Criteria

- Event contracts مستقلة.
- Streaming يعمل فعليًا.
- Backpressure محدد.
- لا توجد queues غير محدودة.
- يمكن للعميل استعادة الاتصال وفق الضمانات الموثقة.

---

# PHASE 5 — DEVELOPER ECOSYSTEM

# WP-029: Official Rust SDK

## 1. Objective

بناء Rust SDK رسمي يسمح للمطورين بإنشاء تطبيقات لإدارة Taiz دون التعامل مع HTTP/gRPC internals يدويًا.

## 2. Prerequisites

WP-026 وWP-027 وWP-028.

## 3. SDK Design

افصل:

- Public SDK API.
- REST client.
- gRPC client.
- Authentication.
- Error types.
- Resource models.
- Pagination.
- Streaming.
- Retry policy.

يجب ألا يعتمد SDK على Pingora أو Data Plane internals.

## 4. API Surface

وفّر Clients منطقية مثل:

- SystemClient.
- ConfigurationClient.
- ListenerClient.
- RouteClient.
- UpstreamClient.
- CacheClient.
- ExtensionClient.
- SecurityClient.
- TrafficPolicyClient.
- InstanceClient.
- EventsClient.

لا تنشئ Client لميزة غير موجودة في Management API.

## 5. SDK Features

- Async API.
- Tokio compatibility.
- Configurable endpoints.
- Authentication providers.
- TLS configuration.
- Request timeouts.
- Safe retries.
- Idempotency support.
- Pagination helpers.
- Typed errors.
- Streaming events.
- Cancellation.

لا تعِد إرسال عمليات غير idempotent تلقائيًا دون ضمان مناسب.

## 6. Developer Experience

- Examples.
- API reference.
- Error documentation.
- Connection examples.
- Authentication examples.
- Integration tests.

## 7. Testing

- REST SDK tests.
- gRPC SDK tests.
- Mock server tests.
- Real integration tests.
- Authentication.
- Retry safety.
- Pagination.
- Streaming.
- Compatibility tests.

## 8. Acceptance Criteria

- SDK مستقل عن Taiz internals.
- Typed API.
- Async support.
- وثائق وأمثلة.
- اختبارات REST وgRPC.
- Retry behavior آمن.

---

# WP-030: TypeScript SDK

## 1. Objective

توفير SDK رسمي لـTypeScript يمكّن مطوري الويب وNode.js من إدارة Taiz.

## 2. Prerequisites

- WP-026.
- WP-027.
- WP-028.

## 3. Architecture

ادرس توليد العميل من OpenAPI مع طبقة TypeScript منظمة.

يجب أن تتوافق الأنواع مع API الفعلية.

## 4. Scope

- Typed resource models.
- REST client.
- Authentication.
- Pagination.
- Filtering.
- Errors.
- Idempotency.
- Event streaming.
- Browser compatibility عند دعمها.
- Node.js support.
- Secure token handling.

لا تخزن Tokens الحساسة في localStorage افتراضيًا دون تحذير وتصميم أمني واضح.

## 5. Testing

- Type tests.
- Unit tests.
- REST integration.
- Authentication.
- Pagination.
- Event reconnect.
- Browser compatibility.
- Node.js compatibility.
- API version compatibility.

## 6. Acceptance Criteria

- Types صحيحة.
- API coverage واضحة.
- SDK لا يحتوي Business Logic خاصًا بـTaiz.
- أمثلة عملية.
- اختبارات تكامل.

---

# WP-031: Official CLI

## 1. Objective

إنشاء CLI رسمي لإدارة Taiz وتشخيصه وتشغيله، مبني على Management API وRust SDK قدر الإمكان.

## 2. Scope

### 2.1 CLI Structure

أوامر منطقية:

- `taiz status`
- `taiz config`
- `taiz listener`
- `taiz route`
- `taiz upstream`
- `taiz cache`
- `taiz extension`
- `taiz security`
- `taiz policy`
- `taiz instance`
- `taiz events`
- `taiz doctor`

الأسماء أمثلة أولية ويجب توحيدها مع UX النهائي.

### 2.2 Output

دعم:

- Human-readable output.
- JSON.
- YAML عند الحاجة.
- Quiet mode.
- Verbose mode.
- Exit codes واضحة.

### 2.3 Operations

- Read.
- Create.
- Update.
- Delete.
- Validate.
- Diff.
- Apply.
- Rollback حيث تدعمه API.
- Watch events.

### 2.4 Configuration

- Local endpoint.
- Remote endpoint.
- Authentication.
- TLS.
- Contexts.
- Profiles.

لا تحفظ Secrets بطريقة غير آمنة.

## 3. Testing

- Command tests.
- Exit codes.
- JSON output.
- Error formatting.
- Authentication.
- Remote API integration.
- Context handling.
- Destructive command safeguards.

## 4. Acceptance Criteria

- CLI يعمل عبر SDK/API.
- لا يكرر Business Logic.
- يدعم automation.
- Output ثابت وقابل للمعالجة.
- العمليات الخطرة محمية.

---

# WP-032: Developer Platform & UI Integration Foundation

## 1. Objective

توفير الأساس الذي يسمح لأطراف متعددة ببناء UIs مختلفة لـTaiz دون أن يحتاجوا إلى فهم Data Plane أو إعادة تنفيذ منطق الإدارة.

هذه الحزمة ليست بناء الواجهة الرسمية بعد.

## 2. Scope

### 2.1 API/SDK Contracts

- Stable resource models.
- Capability discovery.
- Version compatibility.
- Event contracts.
- Error model.
- Permission model.
- UI-friendly resource metadata.

### 2.2 UI Integration

وفّر أمثلة لكيفية بناء:

- Web UI.
- Desktop UI.
- Admin Console.
- Read-only Dashboard.
- Custom enterprise UI.

### 2.3 Developer Documentation

- Quick start.
- Authentication.
- Resource lifecycle.
- Configuration management.
- Events.
- Error handling.
- Permission model.
- Extension management.
- Compatibility policy.

### 2.4 Reusable Models

حدد ما يمكن مشاركته بين UI clients:

- Resource schemas.
- Status models.
- Capabilities.
- Error types.
- Event models.

لا تجعل UI models بديلًا عن Domain أو API contracts.

### 2.5 Multiple UI Support

يجب ألا تكون هناك افتراضات تمنع:

- أكثر من Web UI.
- أكثر من Desktop UI.
- Custom Admin UI.
- CLI مع UI في الوقت نفسه.

لا تجعل الواجهة الرسمية المالك الوحيد لعمليات الإدارة.

## 3. Testing

- SDK examples compile.
- OpenAPI validation.
- TypeScript examples.
- Rust examples.
- Event integration.
- Permission behavior.
- Compatibility tests.

## 4. Acceptance Criteria

- يمكن بناء UI مستقل دون الوصول إلى Taiz internals.
- العقود موثقة.
- SDKs تغطي القدرات المطلوبة.
- لا يوجد منطق إدارة خاص بالواجهة.

---

# PHASE 6 — OFFICIAL USER INTERFACE

# WP-033: Official Taiz Management UI

## 1. Objective

بناء الواجهة الرسمية لـTaiz بعد اكتمال النواة والـManagement API والـSDKs.

يجب أن تكون الواجهة عميلًا للـManagement API، وليست مكانًا لتنفيذ منطق الأعمال.

## 2. Prerequisites

- WP-024 Production Acceptance.
- WP-025 Control Plane.
- WP-026 Management API.
- WP-027 RBAC.
- WP-028 Events.
- WP-029 Rust SDK.
- WP-030 TypeScript SDK.
- WP-032 Developer Platform.

## 3. UI Architecture

يجب فصل:

- UI Components.
- API Client.
- State Management.
- Authentication.
- Authorization-aware UI.
- Event subscriptions.
- Resource views.
- Configuration editors.

لا تستدعِ Pingora أو Runtime internals من UI.

## 4. Functional Areas

### 4.1 Overview

- System status.
- Instance health.
- Runtime generation.
- Traffic overview.
- Error overview.
- Cache status.
- Protocol status.

### 4.2 Traffic Management

- Listeners.
- Routes.
- Upstreams.
- Load balancing.
- Health.
- Resilience.

### 4.3 Cache Management

- Providers.
- Cache policies.
- Statistics.
- Purge operations.
- Revalidation status.

### 4.4 Protocol and Network

- HTTP/1.1.
- HTTP/2.
- HTTP/3.
- TLS.
- Certificates.
- Network configuration.

يجب عرض الميزات التي يدعمها النظام فقط.

### 4.5 Extensions

- Installed extensions.
- Version.
- Permissions.
- Enable/disable.
- Lifecycle.
- Runtime status.
- Failure diagnostics.

### 4.6 Security

- Authentication configuration.
- Authorization policies.
- Security rules.
- Audit logs.
- Tenant permissions.

### 4.7 Kubernetes

- GatewayClass.
- Gateways.
- Routes.
- Reconciliation status.
- Resource conditions.
- Reference errors.

### 4.8 Multi-Instance

- Instance registry.
- Instance health.
- Desired vs observed state.
- Generation.
- Version compatibility.

### 4.9 Administration

- Users.
- Roles.
- Permissions.
- Audit.
- API credentials.
- System configuration.

## 5. UX Requirements

- واضح للمستخدمين التقنيين.
- لا يخفي أخطاء Runtime.
- يميز Desired State عن Applied State.
- يوضح التغييرات التي تحتاج Restart.
- يعرض نتائج Validation قبل Apply.
- يدعم rollback حيث تسمح API.
- يعرض capability availability بدل إظهار خيارات غير مدعومة.

## 6. Security

- Secure token handling.
- Session security.
- CSRF protection عند انطباقها.
- RBAC-aware controls.
- No secrets in browser logs.
- Secure transport.
- Audit-sensitive operations.

## 7. Testing

- UI unit tests.
- API integration.
- Authentication.
- Authorization.
- Event streaming.
- Error states.
- Network interruption.
- Large resource lists.
- Configuration validation.
- Accessibility.
- Browser compatibility.

## 8. Acceptance Criteria

- UI لا تنفذ Business Logic مستقلة.
- كل العمليات تمر عبر Management API.
- الصلاحيات محترمة في الواجهة والخادم.
- Desired/Observed state واضحان.
- العمليات الخطرة تحتاج تأكيدًا مناسبًا.
- الواجهة قابلة للتوسع دون تعديل Data Plane.

## 9. Deliverables

- Official UI.
- UI architecture documentation.
- API integration.
- SDK integration.
- UX tests.
- Security tests.
- User documentation.

---

# 10. Cross-Work-Package Architecture Decisions

يجب إنشاء ADR مستقل لكل قرار كبير، وعدم دفن القرار في Pull Request دون توثيق.

القرارات المطلوبة:

| ADR | الموضوع |
|---|---|
| ADR-014-A | Cache architecture and Pingora reuse |
| ADR-014-B | Runtime integration and Tokio ownership |
| ADR-016-A | QUIC/HTTP3 provider selection |
| ADR-017-A | Inbound/outbound protocol model |
| ADR-018-A | Wasmtime ABI and Component Model |
| ADR-019-A | Kubernetes controller architecture |
| ADR-020-A | Deployment and shutdown strategy |
| ADR-021-A | Authentication and authorization architecture |
| ADR-022-A | Traffic policy algorithms |
| ADR-023-A | Multi-instance consistency model |
| ADR-025-A | Management Control Plane architecture |
| ADR-026-A | REST/gRPC API versioning |
| ADR-027-A | RBAC and audit model |
| ADR-028-A | Event delivery semantics |
| ADR-029-A | Rust SDK compatibility |
| ADR-030-A | TypeScript SDK generation |
| ADR-033-A | Official UI architecture |

---

# 11. Global Definition of Done

لا يُقبل أي WP لمجرد أن الكود يترجم.

يجب أن يتحقق الآتي:

## Code

- [ ] لا يوجد تكرار غير مبرر.
- [ ] لا توجد طبقات مترابطة بصورة غير ضرورية.
- [ ] لا توجد public APIs غير موثقة.
- [ ] لا توجد TODOs حرجة مخفية.
- [ ] لا توجد أخطاء يتم تجاهلها دون تفسير.
- [ ] لا توجد موارد غير محدودة.

## Rust Quality

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo check --workspace`
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` أو سياسة المشروع المعتمدة.
- [ ] اختبارات Crate.
- [ ] اختبارات Workspace.
- [ ] `cargo doc --workspace --no-deps` مع سياسة منع أخطاء التوثيق المناسبة.
- [ ] لا توجد تحذيرات جديدة غير مفسرة.

يجب توثيق الأوامر التي لا يمكن تشغيلها بسبب غياب الإنترنت أو اعتماد خارجي.

## Tests

- [ ] Unit.
- [ ] Contract.
- [ ] Integration.
- [ ] Failure.
- [ ] Concurrency.
- [ ] Cancellation.
- [ ] Security عند الحاجة.
- [ ] Performance عند الحاجة.

## Documentation

- [ ] docs.rs comments.
- [ ] Configuration reference.
- [ ] Public API examples.
- [ ] Error documentation.
- [ ] Architecture ADR.
- [ ] Dependency registry.

## Handoff

- [ ] الملفات المعدلة.
- [ ] الاختبارات الفعلية.
- [ ] القيود.
- [ ] ما بقي.
- [ ] المخاطر.
- [ ] حالة WP.
- [ ] أثر التغييرات على WP التالية.

---

# 12. Execution Order and Dependencies

الترتيب الأساسي:

1. WP-014 Cache Foundation.
2. WP-015 Advanced Cache.
3. WP-016 HTTP/3 & QUIC.
4. WP-017 Advanced Protocol & Transport.
5. WP-018 Wasmtime.
6. WP-019 Kubernetes Gateway API.
7. WP-020 Cloud-Native Operations.
8. WP-021 Security Engine.
9. WP-022 Traffic Policies.
10. WP-023 Multi-Tenant & Distributed Foundation.
11. WP-024 Final Production Validation.
12. WP-025 Management Control Plane.
13. WP-026 Management API.
14. WP-027 RBAC & Audit.
15. WP-028 Events & Streaming.
16. WP-029 Rust SDK.
17. WP-030 TypeScript SDK.
18. WP-031 CLI.
19. WP-032 Developer Platform.
20. WP-033 Official UI.

يمكن تنفيذ أعمال مستقلة بالتوازي فقط بعد تثبيت العقود والـADRs التي تعتمد عليها. لا تسمح بالتوازي الذي يؤدي إلى إنشاء عقود متعارضة أو نسخ متكررة من نفس المسؤولية.

# 13. Final Product Principles

1. Taiz يعمل Standalone دون Kubernetes.
2. Kubernetes تكامل أساسي وليس شرط تشغيل.
3. Tokio هو Default Async Runtime.
4. Pingora هو Proxy Engine الحالي، وليس مالك كل معمارية Taiz.
5. HTTP/3 يجب أن يعمل فعليًا عبر مكتبة ناضجة.
6. Cache يجب أن يدعم Providers قابلة للاستبدال.
7. Wasmtime هو Extension Runtime اختياري ومعزول.
8. Security لا يمكن تجاوزه بواسطة Extensions.
9. Control Plane لا يتحكم مباشرة في تفاصيل Pingora.
10. Management API هي نقطة الإدارة الرسمية.
11. SDKs لا تتصل بالـData Plane internals.
12. UI لا تعيد تنفيذ Business Logic.
13. المستخدم يستطيع بناء أكثر من UI.
14. لا توجد Marketplace dependencies في هذه المرحلة.
15. لا يوجد AI داخل المنتج.
16. الأداء والأمان والاعتمادية أهم من كثرة الميزات.
17. لا توجد ميزة معلنة على أنها مدعومة دون اختبار فعلي.

**الهدف النهائي:** بناء منصة Reverse Proxy وAPI Gateway وTraffic Management قوية، قابلة للتوسعة، قابلة للإدارة مركزيًا أو محليًا، وتسمح لمطورين آخرين ببناء أدوات إدارة مستقلة فوق API وSDK مستقرين.

