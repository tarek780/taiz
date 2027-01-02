# WP-018 Addendum — Wasmtime Capability Coverage & Usage

هذه إضافة إلزامية إلى Phase 03 / WP-018 السابقة. أرفقها معها للـAgent، واعتبرها جزءًا من شروط القبول.

الهدف: منع اختزال Wasmtime إلى مجرد تشغيل ملف `.wasm`. المطلوب جرد قدرات Wasmtime وWebAssembly وWASI وComponent Model، ثم بناء واجهات Taiz التي تتيح تخصيص أنظمة المشروع قدر الإمكان.

الملفات:
- `WP-018A-WASMTIME-CAPABILITY-COVERAGE.md`: جرد القدرات ومصفوفة تغطية أنظمة Taiz.
- `WP-018B-EXTENSION-DEVELOPER-GUIDE.md`: شرح بناء الامتداد واستخدامه وتطويره.

قاعدة حاسمة: Wasmtime محرك تشغيل وEmbedding API؛ لا يوفر تلقائيًا تخصيص routing/cache/LB/auth داخل Taiz. هذه القدرات يجب أن يصممها Taiz كـWIT/host interfaces. نريد توسعة واسعة، لكن بصلاحيات محددة وdefault-deny، لا وصولًا شاملًا وغير آمن.
