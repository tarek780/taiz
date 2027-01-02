//! Real Wasmtime sandbox, ABI v1, capability, resource limit, and lifecycle tests (`WP-018`).

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use taiz_extensions_wasmtime::{
    ExtensionErrorCode, ExtensionLifecycleState, ExtensionMetrics, HookAction, HookInput,
    WasmtimeRuntime, parse_manifest_toml, sha256_hex,
};

#[allow(clippy::too_many_arguments)]
fn build_manifest(
    id: &str,
    version: &str,
    abi: u32,
    artifact: &[u8],
    caps: &[&str],
    failure_policy: &str,
    max_mem: usize,
    max_fuel: u64,
    deadline_ms: u64,
) -> String {
    let digest = sha256_hex(artifact);
    let caps_toml = caps
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"
id = "{id}"
version = "{version}"
abi_version = {abi}
sha256 = "{digest}"
capabilities = [{caps_toml}]
hooks = ["on_request_headers"]
failure_policy = "{failure_policy}"

[limits]
max_memory_bytes = {max_mem}
max_fuel = {max_fuel}
deadline_ms = {deadline_ms}
max_concurrent_invocations = 8
"#
    )
}

#[test]
fn t01_t05_manifest_validation_abi_and_digest() {
    let wat = br#"
        (module
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param i32 i32) (result i32) (i32.const 0))
        )
    "#;
    // Valid manifest
    let m = parse_manifest_toml(&build_manifest(
        "ok-ext",
        "1.0.0",
        1,
        wat,
        &["log_emit"],
        "fail_open",
        1_048_576,
        100_000,
        50,
    ))
    .unwrap();
    assert_eq!(m.id.as_str(), "ok-ext");

    // Unsupported ABI
    let err = parse_manifest_toml(&build_manifest(
        "bad-abi",
        "1.0.0",
        99,
        wat,
        &[],
        "fail_open",
        1_048_576,
        100_000,
        50,
    ))
    .unwrap_err();
    assert_eq!(err.code, ExtensionErrorCode::UnsupportedAbi);

    // Forbidden capability (e.g. filesystem/network)
    let err = parse_manifest_toml(&build_manifest(
        "fs-ext",
        "1.0.0",
        1,
        wat,
        &["fs_read"],
        "fail_open",
        1_048_576,
        100_000,
        50,
    ))
    .unwrap_err();
    assert_eq!(err.code, ExtensionErrorCode::CapabilityDenied);

    // Digest mismatch rejected before compile
    let rt = WasmtimeRuntime::new(ExtensionMetrics::new()).unwrap();
    let bad = parse_manifest_toml(&build_manifest(
        "bad-dig",
        "1.0.0",
        1,
        b"different",
        &[],
        "fail_open",
        1_048_576,
        100_000,
        50,
    ))
    .unwrap();
    let err = rt.load_and_activate(bad, wat).unwrap_err();
    assert_eq!(err.code, ExtensionErrorCode::DigestMismatch);
}

#[test]
fn t06_t09_real_guest_headers_capability_denial_and_injection_guard() {
    // Guest writes header "x-taiz-ext: active" via host API (allowed) and also attempts
    // forbidden header "connection: close" (rejected by host header guard).
    let wat = br#"
        (module
            (import "taiz_host_v1" "set_response_header"
                (func $set_resp (param i32 i32 i32 i32) (result i32)))
            (import "taiz_host_v1" "set_request_header"
                (func $set_req (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "x-taiz-ext")
            (data (i32.const 16) "active")
            (data (i32.const 32) "connection")
            (data (i32.const 48) "close")
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param $method i32) (param $path_len i32) (result i32)
                ;; Allowed response header if capability granted
                (drop (call $set_resp (i32.const 0) (i32.const 10) (i32.const 16) (i32.const 6)))
                ;; Forbidden hop-by-hop header must be rejected
                (drop (call $set_resp (i32.const 32) (i32.const 10) (i32.const 48) (i32.const 5)))
                ;; Undeclared request header capability must be denied
                (drop (call $set_req (i32.const 0) (i32.const 10) (i32.const 16) (i32.const 6)))
                ;; Reject POST (method code 3) with 403
                (if (i32.eq (local.get $method) (i32.const 3))
                    (then (return (i32.const 403))))
                (i32.const 0)
            )
        )
    "#;
    let metrics = ExtensionMetrics::new();
    let rt = WasmtimeRuntime::new(metrics.clone()).unwrap();
    let m = parse_manifest_toml(&build_manifest(
        "header-ext",
        "1.0.0",
        1,
        wat,
        &["set_response_header"],
        "fail_closed",
        1_048_576,
        500_000,
        50,
    ))
    .unwrap();
    rt.load_and_activate(m, wat).unwrap();
    assert_eq!(rt.status().unwrap().1, ExtensionLifecycleState::Active);

    let d_get = rt
        .invoke_on_request_headers(&HookInput {
            method: "GET",
            path: "/ok",
        })
        .unwrap();
    assert_eq!(d_get.action, HookAction::Continue);
    assert_eq!(
        d_get.set_response_headers,
        vec![("x-taiz-ext".to_owned(), "active".to_owned())]
    );
    assert!(d_get.set_request_headers.is_empty());

    let d_post = rt
        .invoke_on_request_headers(&HookInput {
            method: "POST",
            path: "/blocked",
        })
        .unwrap();
    assert_eq!(d_post.action, HookAction::Reject { status: 403 });

    let snap = metrics.snapshot();
    assert_eq!(snap.capability_denials, 2);
    assert_eq!(snap.malformed_outputs, 2);
}

#[test]
fn t11_t12_t15_t16_fuel_memory_trap_and_malformed_output_isolation() {
    // 1. Infinite loop stopped deterministically by instruction fuel budget.
    let loop_wat = br#"
        (module
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param i32 i32) (result i32)
                (loop $l (br $l))
                (i32.const 0)
            )
        )
    "#;
    let metrics = ExtensionMetrics::new();
    let rt = WasmtimeRuntime::new(metrics.clone()).unwrap();
    let m_fuel = parse_manifest_toml(&build_manifest(
        "fuel-hog",
        "1.0.0",
        1,
        loop_wat,
        &[],
        "fail_closed",
        1_048_576,
        5_000,
        500,
    ))
    .unwrap();
    rt.load_and_activate(m_fuel, loop_wat).unwrap();
    let err = rt
        .invoke_on_request_headers(&HookInput {
            method: "GET",
            path: "/",
        })
        .unwrap_err();
    assert_eq!(err.code, ExtensionErrorCode::FuelExhausted);
    assert_eq!(metrics.snapshot().fuel_exhausted, 1);

    // 2. Guest trap isolated (fail_open allows request through).
    let trap_wat = br#"
        (module
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param i32 i32) (result i32)
                (unreachable)
            )
        )
    "#;
    let m_trap = parse_manifest_toml(&build_manifest(
        "trapper",
        "1.0.0",
        1,
        trap_wat,
        &[],
        "fail_open",
        1_048_576,
        50_000,
        50,
    ))
    .unwrap();
    rt.load_and_activate(m_trap, trap_wat).unwrap();
    assert_eq!(
        rt.invoke_on_request_headers(&HookInput {
            method: "GET",
            path: "/",
        })
        .unwrap()
        .action,
        HookAction::Continue
    );
    assert_eq!(metrics.snapshot().traps, 1);

    // 3. Malformed return code (999) rejected under fail_closed.
    let bad_ret_wat = br#"
        (module
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param i32 i32) (result i32)
                (i32.const 999)
            )
        )
    "#;
    let m_bad = parse_manifest_toml(&build_manifest(
        "bad-ret",
        "1.0.0",
        1,
        bad_ret_wat,
        &[],
        "fail_closed",
        1_048_576,
        50_000,
        50,
    ))
    .unwrap();
    rt.load_and_activate(m_bad, bad_ret_wat).unwrap();
    let err = rt
        .invoke_on_request_headers(&HookInput {
            method: "GET",
            path: "/",
        })
        .unwrap_err();
    assert_eq!(err.code, ExtensionErrorCode::MalformedOutput);

    // 4. Memory limit exceeded (tries to grow memory beyond 1 page = 64 KiB).
    let mem_wat = br#"
        (module
            (memory 1)
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param i32 i32) (result i32)
                (drop (memory.grow (i32.const 8)))
                (i32.const 0)
            )
        )
    "#;
    let m_mem = parse_manifest_toml(&build_manifest(
        "mem-hog",
        "1.0.0",
        1,
        mem_wat,
        &[],
        "fail_closed",
        65_536,
        50_000,
        50,
    ))
    .unwrap();
    rt.load_and_activate(m_mem, mem_wat).unwrap();
    let err = rt
        .invoke_on_request_headers(&HookInput {
            method: "GET",
            path: "/",
        })
        .unwrap_err();
    assert!(matches!(
        err.code,
        ExtensionErrorCode::MemoryLimitExceeded | ExtensionErrorCode::GuestTrap
    ));
}

#[test]
fn t17_t20_atomic_reload_lkg_parallel_calls_and_graceful_drain() {
    let good_wat = br#"
        (module
            (func (export "taiz_abi_version") (result i32) (i32.const 1))
            (func (export "taiz_on_request_headers") (param i32 i32) (result i32) (i32.const 0))
        )
    "#;
    let rt = Arc::new(WasmtimeRuntime::new(ExtensionMetrics::new()).unwrap());
    let m_v1 = parse_manifest_toml(&build_manifest(
        "rel-ext",
        "1.0.0",
        1,
        good_wat,
        &[],
        "fail_closed",
        1_048_576,
        50_000,
        50,
    ))
    .unwrap();
    rt.load_and_activate(m_v1, good_wat).unwrap();

    // Failed reload leaves v1 active (LKG).
    let broken_wat = b"(module invalid";
    let m_bad = parse_manifest_toml(&build_manifest(
        "rel-ext",
        "2.0.0",
        1,
        broken_wat,
        &[],
        "fail_closed",
        1_048_576,
        50_000,
        50,
    ))
    .unwrap();
    assert!(rt.load_and_activate(m_bad, broken_wat).is_err());
    assert_eq!(rt.status().unwrap().0.as_str(), "rel-ext");

    // Concurrent invocations share zero mutable guest state.
    let mut handles = Vec::new();
    for _ in 0..4 {
        let rt_c = Arc::clone(&rt);
        handles.push(thread::spawn(move || {
            for _ in 0..10 {
                assert_eq!(
                    rt_c.invoke_on_request_headers(&HookInput {
                        method: "GET",
                        path: "/parallel",
                    })
                    .unwrap()
                    .action,
                    HookAction::Continue
                );
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    assert!(rt.unload_with_drain(Duration::from_secs(1)));
    assert!(rt.status().is_none());
}
