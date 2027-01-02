# WP-018B — Taiz Extension Developer Guide

## 1. النموذج الذهني

- **Host:** Taiz Rust process؛ يملك Pingora وsockets وrouting وcache وTLS والموارد والصلاحيات.
- **Guest:** extension يُبنى إلى WebAssembly Component؛ لا يرى إلا WIT interfaces التي يعلنها Taiz ويمنحها له.

التدفق:
1. المطور يكتب extension بلغة تدعم Component Model.
2. يستخدم WIT packages التي يوفرها Taiz.
3. يبني component artifact.
4. يرفق manifest: ABI version, capabilities, limits.
5. Taiz يتحقق من artifact والـmanifest والسياسة.
6. Wasmtime يحمّل component داخل Store ويصل host interfaces المسموحة.
7. Taiz يستدعي hook في نقطة محددة من pipeline.
8. guest يعيد typed result.
9. Taiz يتحقق من النتيجة وينفذها ضمن policy.
10. Taiz يسجل telemetry ويفرض fuel/deadline/memory/concurrency.
11. عند update/disable يتم drain/unload.

## 2. ما الذي يراه الامتداد؟

DTOs typed ومحدودة مثل method/normalized URI/selected headers/status/route IDs/config غير السرية وtrace context المنقح. لا يرى `pingora::Session` أو `ProxyHttp` أو sockets أو TLS private keys أو raw host pointers.

لكل field يجب توثيق الحساسية والحجم وهل هو read-only أو mutable.

## 3. Developer workflow

يجب أن يوفر المشروع أوامر حقيقية بعد تثبيت toolchain وversions:
1. Install documented guest target/toolchain.
2. Obtain Taiz WIT packages.
3. Implement generated guest bindings.
4. Build WebAssembly component.
5. Validate component imports/exports.
6. Create Taiz manifest and digest.
7. Run local extension harness.
8. Load it into a Taiz test instance.
9. Inspect traces, metrics, errors and resource use.

لا تفترض أن `cargo-component`, `wasm-tools`, أو `wit-bindgen` متوافقة قبل اختيار versions وتجربة build. الوثائق النهائية يجب أن تحتوي أوامر copy/paste تم اختبارها.

## 4. مثال توضيحي لتدفق hook

هذا pseudocode مفاهيمي وليس ABI نهائيًا:

```text
interface request-policy {
    record request-context {
        method: string,
        path: string,
        selected-headers: list<header>,
        route-candidate: option<route-id>,
    }

    variant decision {
        allow,
        deny(string),
        set-route-hint(route-id),
    }

    evaluate: func(ctx: request-context) -> result<decision, policy-error>;
}
```

Taiz يبني context بعد normalization، يستدعي guest ضمن deadline/fuel، يتحقق من route hint، ثم ينفذ القرار. guest لا يفتح socket ولا يختار عنوانًا arbitrary.

الـAgent يجب أن يستبدل المثال بWIT files حقيقية وgenerated bindings وguest sample واختبار integration.

## 5. مثال كامل مطلوب

يجب أن يتضمن repository:
- WIT package source.
- Rust host generated bindings.
- Host trait/interface implementation.
- Guest Rust implementation.
- build command and resulting component.
- manifest + digest.
- test invokes component.
- expected output and failure cases.

ويثبت: capability مسموحة، capability مرفوضة، fuel/deadline failure، malformed output rejection، guest trap isolation.

## 6. كيف تضيف domain جديدًا؟

1. حدد subsystem وhook location.
2. اكتب domain-neutral contract بلا Wasmtime types.
3. صمم WIT interface typed/versioned.
4. حدد inputs/outputs/errors/cancellation.
5. عرّف capabilities وruntime profile.
6. اكتب host adapter بين Taiz domain وWIT.
7. أضف host-side validation/policy.
8. أضف guest example.
9. أضف integration/security/protocol regression tests.
10. وثّق compatibility/deprecation.
11. لا تفتح API عامة قبل review.

## 7. أمثلة extensions التي يجب أن يخطط لها المشروع

- `hello-extension`: lifecycle.
- `request-policy`: allow/deny.
- `header-policy`: تعديل headers ضمن allowlist.
- `route-hint`: اختيار candidate ضمن policy.
- `lb-policy`: custom scoring/selection hint مع host validation.
- `cache-policy`: key/TTL/cacheability hints؛ التخزين host-owned.
- `resilience-policy`: retry/timeout/circuit hints ضمن hard limits.
- `telemetry-extension`: structured diagnostic event.
- `body-filter`: streaming فقط بعد إثبات backpressure وbounded memory.

ليس مطلوبًا تنفيذ كل الأمثلة في MVP، لكن inventory يحدد status وWP المستهدف لكل واحدة.

## 8. Manifest and permissions

اشرح manifest فعليًا: id/version/ABI/component artifact/digest/allowed worlds/capabilities/profile/fuel/memory/deadline/concurrency/hook/config schema/integrity policy. اشرح منح ورفض الصلاحيات، disable/status/error/metrics. لا secrets في manifest.

## 9. Local test harness

وفّر harness لاختبار guest دون proxy كامل، وWIT compatibility، ثم integration مع pipeline. يجب دعم fault injection لـfuel exhaustion/trap/deadline، capability denial، tracing/metrics، inspect imports/exports، وreproducible builds. لا تستبدل runtime الحقيقي بـmocks في acceptance tests.

## 10. Debugging and profiling

وثّق debug components/symbols، backtraces/source locations المتاحة، Wasmtime profiling، التفريق بين host latency وguest execution time، قراءة fuel/memory/concurrency metrics، وما يجب إخفاؤه في production.

## 11. Versioning

اشرح الفرق بين Taiz release وextension version وWIT/ABI version، semver، supported range، deprecation، migration، unknown imports، older SDK compatibility، downgrade/rollback.

## 12. ما الذي لا يستطيع الامتداد فعله تلقائيًا؟

لا يستطيع استخدام أي Rust crate أو host library مباشرة، أو الوصول إلى كل الملفات والشبكات، أو استدعاء كل functions في Taiz، أو قراءة secrets بلا capability، أو لمس Pingora internals، أو تنفيذ عمل غير محدود، أو تجاوز host policy. تُضاف القدرات الجديدة بإصدار WIT/host APIs جديدة ومراجعتها.

## 13. شرط القبول

لا تقبل WP-018 إذا لم يستطع مطور مستقل بناء extension حقيقي، تحميله، تشغيله داخل hook موثق، اختبار صلاحياته وحدوده، وفهم ما يمكنه وما لا يمكنه تخصيصه.
