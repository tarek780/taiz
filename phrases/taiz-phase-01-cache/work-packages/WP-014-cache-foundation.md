# WP-014 — Cache Foundation

**Phase:** 01 — Cache Platform  
**Depends on:** WP-001..WP-013 (خصوصاً domain, network, runtime, resilience, observability, config)  
**Status on entry:** Not started / must be verified from repository  
**Goal:** تأسيس Cache subsystem قابل للتوسعة وآمن وصحيح دلالياً، مع تنفيذ L1 memory cache فعلياً وربطه بمسار HTTP بطريقة لا تفسد semantics ولا تعطل proxy عند فشل cache.

---

## 1. Agent mission

ابدأ بتدقيق المستودع كما هو. لا تعتبر أي تقرير سابق دليلاً على وجود تنفيذ فعلي. افحص:
- workspace/crate graph وواجهات `taiz-domain`, `taiz-network`, `taiz-config`, `taiz-resilience`, `taiz-observability`, وPingora engine adapter.
- إصدار Pingora وميزات cache المتاحة فعلاً في النسخة المقفلة، بما في ذلك APIs ذات الصلة بالتخزين المؤقت إن وجدت.
- HTTP request/response pipeline الحالي: أين يتم استقبال الطلب، اختيار route/upstream، إرسال الطلب، قراءة response، وإرجاعه.
- إعدادات config الحالية، error model، generation/hot reload، metrics/tracing.
- أي cache code أو traits أو placeholders موجودة بالفعل.

اكتب `docs/architecture/WP-014-CACHE-AUDIT.md` قبل التنفيذ، يتضمن الموجود، الناقص، نقاط الدمج، مخاطر semantics، وقرار reuse مقابل implementation. لا تعدّل API عام قبل هذا التدقيق.

## 2. Scope

### 2.1 Cache crate boundary

أنشئ crate مستقلاً باسم مناسب مثل `taiz-cache` (تحقق من naming الحالي أولاً)، وأضفه إلى workspace، ثم أعد تصديره من الواجهة العليا عند ملاءمة نمط المشروع.

افصل الوحدات على الأقل إلى:
- `key.rs` — تمثيل cache key ومكونات التطبيع.
- `policy.rs` — cache policy وقرار التخزين/التجاوز.
- `metadata.rs` — metadata وtimestamps وvalidators.
- `entry.rs` — cache entry وbody representation.
- `store.rs` — store contract.
- `memory.rs` — L1 in-memory implementation.
- `lookup.rs` — lookup outcomes.
- `invalidation.rs` — purge/invalidation contracts.
- `errors.rs` — typed errors وstable error codes.
- `metrics.rs` — bounded cache metrics integration.
- `lib.rs` — exports فقط، دون تجميع منطق التنفيذ.

يمكن تغيير التقسيم إذا كان المستودع لديه نمط أفضل، لكن يمنع وضع النظام كله في `lib.rs` أو `mod.rs`.

### 2.2 Protocol semantics

التزم بدلالات HTTP caching القياسية، ولا تنفذ cache عامًّا لكل response بشكل أعمى. راجع RFC 9111 وRFC 9110 وRFC 5861 عند الحاجة.

يجب أن تغطي العقود والاختبارات:
- `GET` و`HEAD` فقط كخط أساس قابل للتخزين؛ لا تخزّن unsafe methods.
- status codes القابلة للتخزين وفق policy صريحة.
- `Cache-Control`: `no-store`, `no-cache`, `private`, `public`, `max-age`, `s-maxage`, `must-revalidate`, `proxy-revalidate`, `immutable`.
- `Expires`, `Date`, `Age`, `ETag`, `Last-Modified`, `If-None-Match`, `If-Modified-Since`.
- `Vary` و`Vary: *`، مع منع خلط variants.
- `Authorization` و`Cookie` وطلبات المستخدمين: لا تخزّن responses الخاصة أو المحمية إلا إذا سمحت الدلالات والسياسة صراحةً وبطريقة آمنة.
- لا تخزّن partial responses أو range responses في المرحلة الأساسية إلا إذا نُفذت semantics كاملة؛ الأفضل bypass موثق.
- التعامل مع `Set-Cookie` وفق قواعد HTTP cache وعدم تسريب بيانات جلسات بين المستخدمين.
- عدم تخزين استجابة upstream غير مكتملة أو body فاسد.
- request directives وresponse directives.
- freshness lifetime وcurrent age وحساب stale state.
- احترام `no-store` و`private` وعدم تحويلهما إلى cacheable بسبب إعداد محلي عام.

لا تبتكر parser يدويًا إذا كانت هناك مكتبة موثوقة متوافقة ومسموح بها؛ قيّم إعادة الاستخدام أولاً.

### 2.3 Cache key

صمّم cache key بطريقة تمنع collisions والتسريب:
- يتضمن scheme/authority/method/target URI وفق سياسة موثقة.
- يراعي host normalization دون إسقاط فروقات مؤثرة.
- يراعي `Vary` request headers عند بناء variant key.
- لا يخزن secrets أو authorization/cookie values في logs.
- استخدم hashing مناسباً عند الحاجة، مع فصل representation الداخلي عن debug/display.
- اختبر collision resistance على مستوى تصميم key، وvariant isolation.

لا تضف tenant identity إلا إذا كان multi-tenancy موجوداً في العقود الحالية؛ إذا كان مطلوباً، اجعله جزءاً صريحاً من key scope.

### 2.4 L1 memory store

نفّذ L1 فعلياً:
- bounded capacity بحدود bytes و/أو entries.
- eviction policy واضحة (ابدأ بـ LRU أو سياسة بسيطة موثقة؛ لا تدّعِ optimality).
- concurrent access آمن دون قفل عالمي طويل أثناء body I/O.
- منع unbounded allocation؛ حد أقصى لحجم object وbody.
- تخزين metadata منفصل عن body قدر الإمكان.
- eviction وexpiration لا يسببان panic ولا deadlock.
- cancellation-safe operations.
- لا تحتفظ بمراجع غير محدودة للـ request/response.
- دعم atomic replace/update للـ entry.
- أظهر سلوك واضح عند full capacity: evict أو bypass أو reject حسب السياسة.

استخدم مكتبة معروفة إذا كانت مناسبة ومسموحاً بها؛ لا تنفذ lock-free cache من الصفر.

### 2.5 Single-flight / request coalescing

ضع عقداً واضحاً لمنع stampede:
- requests المتزامنة لنفس key يمكن أن تشترك في fetch واحد.
- لا تجعل فشل fetch الأول يعلق المنتظرين.
- cancellation لمنتظر واحد لا يلغي العملية المشتركة للجميع.
- timeout وcleanup للـ in-flight state.
- حد أقصى للطلبات المنتظرة لكل key أو global bound.
- اختبر race conditions وpanic/failure cleanup.

إن كان تنفيذ single-flight يحتاج مزوداً/مرحلة لاحقة، قدّم abstraction واختبار contract فقط، وصرّح أنه ليس production feature بعد. لا تدّعِ اكتماله.

### 2.6 Cache decision engine

أنشئ قراراً صريحاً مثل:
- `Hit`
- `Miss`
- `Bypass(reason)`
- `Revalidated`
- `Stale`
- `Store`
- `NotStorable(reason)`

يجب أن تكون الأسباب typed وقابلة للقياس. افصل قرار cache عن تنفيذ التخزين وعن adapter الخاص بـPingora.

### 2.7 Configuration

وسّع `taiz-config` بإعدادات موثقة، مع defaults آمنة، مثلاً:
- enabled (default false أو حسب سياسة المشروع الحالية).
- max entries / max bytes.
- max object size.
- default TTL إن كان مسموحاً ولا يتجاوز HTTP directives.
- eviction policy.
- cacheable methods/statuses.
- excluded paths/headers.
- stale behavior.
- single-flight limits.
- provider selection (L1 only في WP-014).

يجب أن ترفض validation القيم المتناقضة، وأن تحافظ على hot-reload classification الصحيح. لا تجعل تغييراً يتطلب restart hot-reloadable دون تحقق.

### 2.8 Pingora integration

افحص أولاً ما يوفره Pingora فعلاً. استخدم ميزاته الجاهزة حيث تناسب، ولا تنشئ adapter موازيًا بلا داعٍ. إذا كانت API لا تلائم متطلبات Taiz أو لا توفر semantics المطلوبة، وثّق السبب في ADR.

التكامل يكون في adapter crate/module مستقل:
- يربط request/response pipeline بقرار cache.
- لا يخلط routing أو load balancing أو resilience داخل cache.
- لا يجعل Pingora dependency جزءاً من core cache contracts.
- لا يخزن response قبل اكتمال التحقق من status/headers/body.
- cache failure يجب أن يتحول إلى bypass/fail-open افتراضياً، ما لم توجد سياسة fail-closed صريحة لحالة خاصة.
- لا يسمح بتسريب response بين مستخدمين أو variants.
- يجب أن يكون تعطيل cache واضحاً ولا يغير سلوك proxy الأساسي.

إذا لم تكن واجهات Pingora الحالية كافية، اترك integration boundary موثقاً ولا تختلق API أو تدّعِ أن caching حي.

## 3. Resilience and observability

- cache backend error لا ينبغي أن يوقف proxy افتراضياً.
- اربط أخطاء cache بـ`taiz-resilience` فقط عبر عقود مناسبة؛ لا تجعل cache يعتمد على تفاصيل داخلية من resilience.
- أضف tracing spans/events ذات أسماء ثابتة وحقول منخفضة cardinality.
- لا تسجل URL كامل أو cache key أو cookies أو auth headers.
- أضف metrics: hits, misses, bypasses, stores, evictions, expired, revalidations, backend errors, coalesced requests, bytes served/stored.
- labels محدودة مثل provider/outcome/reason؛ لا تستخدم per-key labels.
- لا تهيئ global tracing subscriber داخل المكتبة.

## 4. Testing requirements

أنشئ unit وintegration وcontract tests تشمل على الأقل:

### HTTP correctness
1. `no-store` لا يخزن.
2. `private` لا يخزن في shared cache.
3. `s-maxage` يتقدم على `max-age` في shared cache.
4. `Vary: Accept-Encoding` ينشئ variants مستقلة.
5. `Vary: *` يمنع إعادة الاستخدام.
6. `ETag` conditional request يعيد 304 بالشكل الصحيح عند تحقق الشروط.
7. `Last-Modified` و`If-Modified-Since`.
8. `HEAD` يتعامل مع metadata دون body غير متوافق.
9. `Authorization` و`Cookie` لا ينتجان cross-user leakage.
10. `Set-Cookie` يتبع سياسة آمنة.
11. request `no-cache` يؤدي إلى revalidation أو bypass، لا hit غير صالح.
12. expired entry لا يقدم كـfresh.

### Storage correctness
13. L1 capacity limits محترمة.
14. oversized object bypass/reject حسب policy.
15. eviction deterministic تحت test clock.
16. concurrent get/put لا يفسدان entry.
17. expiry cleanup آمن.
18. single-flight coalesces concurrent requests (إذا تم تنفيذه).
19. failed fetch يحرر جميع المنتظرين.
20. cancellation لا يسبب stuck state.
21. corrupt/partial body لا يخزن.
22. memory bounds لا تتجاوز limits المعلنة وفق model الاختبار.

### Integration
23. cache disabled يحافظ على proxy behavior.
24. cache hit لا يستدعي upstream (مع mock upstream).
25. miss يستدعي upstream مرة واحدة ثم يخزن إن كان صالحاً.
26. backend error fail-open يعمل كما هو موثق.
27. config validation وreload يطبقان الإعدادات المتوقعة.
28. telemetry لا يحتوي secrets ولا high-cardinality labels.

استخدم deterministic clock وfake store/mock upstream للاختبارات الحتمية. أضف اختبارات حقيقية فقط حيث تضيف قيمة؛ لا تجعل الاختبارات تعتمد على الإنترنت.

## 5. Performance and security

- أضف benchmarks لعمليات get/put/evict وhit/miss تحت concurrency مع أحجام objects متنوعة.
- قارن baseline مع cache disabled؛ لا تدّعِ تحسناً دون قياس.
- اختبر memory pressure وoversized objects وadversarial key patterns.
- راجع DoS vectors: unbounded keys, stampede, huge headers/body, pathological Vary.
- اختبر عدم تسرب بيانات المستخدمين.
- لا تستخدم unsafe إلا باستثناء موثق ومراجع؛ سياسة workspace الحالية `unsafe_code = forbid` تبقى فعالة.

## 6. Deliverables

- crate implementation وPingora adapter إن كان مدعوماً فعلياً.
- `WP-014-CACHE-AUDIT.md`.
- `WP-014-ADR-CACHE-ARCHITECTURE.md`.
- `WP-014-TEST-MATRIX.md`.
- `WP-014-IMPLEMENTATION-REPORT.md`.
- تحديث config example وrustdoc و`IMPLEMENTATION_STATUS.md`.
- dependency/license review في `DEPENDENCY_REGISTRY.md`.

## 7. Acceptance criteria

لا تقبل WP-014 إلا إذا:
- L1 memory cache يعمل فعلياً، وليس mock.
- HTTP caching semantics الأساسية مغطاة باختبارات.
- لا يوجد cross-user/variant leakage.
- memory bounds والـeviction موثقان ومختبران.
- cache disabled لا يغير مسار proxy.
- Pingora reuse decision موثق ومدعوم بمراجعة API الفعلية.
- telemetry آمن ومنخفض cardinality.
- `cargo fmt --all -- --check`, `cargo check --workspace --all-features`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features`, و`cargo doc --workspace --no-deps` ناجحة.
- أي فحص غير ممكن في offline mode يذكر بوضوح، ولا يستبدل بادعاء نجاح.

**لا تبدأ WP-015 قبل مراجعة وقبول هذه المعايير.**
