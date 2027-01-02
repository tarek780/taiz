# Taiz — Phase 03: Wasmtime Extensions

هذه الحزمة تنفذ WP-018 فقط، بعد اعتماد بوابة Phase 02 الخاصة بـHTTP/3.

## شرط البدء
افحص المستودع وGit status وCargo workspace وCargo.lock وتقارير Phase 02. لا تبدأ التنفيذ إذا كانت نتيجة WP-016/017 هي `REJECTED` أو `NOT VERIFIED`، أو توجد عيوب Critical/High تؤثر في سلامة data plane أو security foundations. لا تفترض أسماء crates أو APIs أو أن وجود traits يعني وجود runtime فعلي.

## الملفات
- `WP-018-wasmtime-extension-runtime.md`: خطة التنفيذ التفصيلية.
- `WP-018-TEST-AND-SECURITY-MATRIX.md`: مصفوفة الاختبار والأمن.

## مبدأ أساسي
Wasmtime runtime مستقل خلف adapter. لا تسرب أنواع Wasmtime إلى domain contracts، ولا تمنح Wasm وصولًا مباشرًا إلى filesystem أو network أو environment أو process أو Pingora internals. كل host capability يجب أن تكون صريحة ومحدودة وdefault-deny.

لا تنفذ WP-019 أو Kubernetes أو SDK أو UI أو Marketplace ضمن هذه المرحلة.
