//! Private Wasmtime execution adapter, epoch watchdog, default-deny linker, and lifecycle (`WP-018`).
//!
//! Strictly zero `wasmtime` types appear in any public function signature or struct field.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use wasmtime::{
    Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, Trap,
};

use crate::contracts::{
    ExtensionCapability, ExtensionId, ExtensionLifecycleState, ExtensionManifest, FailurePolicy,
    HookAction, HookDecision, HookInput, HookPoint, SUPPORTED_ABI_VERSION,
};
use crate::errors::{ExtensionError, ExtensionErrorCode};
use crate::host_api::{check_capability, validate_header_mutation};
use crate::manifest::verify_artifact_digest;
use crate::metrics::ExtensionMetrics;

const HOST_MODULE: &str = "taiz_host_v1";
const EPOCH_TICK_INTERVAL: Duration = Duration::from_millis(5);
const MAX_HOST_STR_READ: usize = 4096;

struct GuestStoreState {
    extension_id: String,
    capabilities: BTreeSet<ExtensionCapability>,
    limits: crate::contracts::ResourceLimits,
    store_limits: StoreLimits,
    set_request_headers: Vec<(String, String)>,
    set_response_headers: Vec<(String, String)>,
    metrics: Arc<ExtensionMetrics>,
}

struct ActiveExtension {
    manifest: ExtensionManifest,
    module: Module,
    state: ExtensionLifecycleState,
    inflight: AtomicUsize,
    draining: AtomicBool,
}

/// Thread-safe, sandboxed Wasmtime runtime managing one or more versioned extensions.
///
/// Zero `wasmtime` types escape this struct's public API.
pub struct WasmtimeRuntime {
    engine: Engine,
    linker: Linker<GuestStoreState>,
    active: ArcSwap<Option<Arc<ActiveExtension>>>,
    metrics: Arc<ExtensionMetrics>,
    watchdog_stop: Arc<AtomicBool>,
    watchdog_handle: Option<JoinHandle<()>>,
}

impl WasmtimeRuntime {
    /// Initializes a sandboxed Wasmtime engine with fuel metering and epoch interruption.
    pub fn new(metrics: Arc<ExtensionMetrics>) -> Result<Self, ExtensionError> {
        let mut cfg = Config::new();
        cfg.consume_fuel(true);
        cfg.epoch_interruption(true);
        cfg.cranelift_nan_canonicalization(true);

        let engine = Engine::new(&cfg).map_err(|err| {
            ExtensionError::new(
                ExtensionErrorCode::CompileFailed,
                format!("failed to initialize Wasmtime engine: {err}"),
            )
        })?;

        let mut linker = Linker::new(&engine);
        register_host_functions(&mut linker)?;

        // Bounded background epoch-ticker driving hard non-cooperative deadline interruption.
        let watchdog_stop = Arc::new(AtomicBool::new(false));
        let stop_c = Arc::clone(&watchdog_stop);
        let engine_c = engine.clone();
        let watchdog_handle = thread::Builder::new()
            .name("taiz-wasm-epoch".into())
            .spawn(move || {
                while !stop_c.load(Ordering::Acquire) {
                    thread::sleep(EPOCH_TICK_INTERVAL);
                    engine_c.increment_epoch();
                }
            })
            .map_err(|err| {
                ExtensionError::new(
                    ExtensionErrorCode::InstantiateFailed,
                    format!("failed to spawn Wasm epoch watchdog: {err}"),
                )
            })?;

        Ok(Self {
            engine,
            linker,
            active: ArcSwap::from_pointee(None),
            metrics,
            watchdog_stop,
            watchdog_handle: Some(watchdog_handle),
        })
    }

    /// Returns the shared bounded [`ExtensionMetrics`] handle.
    #[must_use]
    pub fn metrics(&self) -> &Arc<ExtensionMetrics> {
        &self.metrics
    }

    /// Returns the current active extension ID and lifecycle state, if loaded.
    #[must_use]
    pub fn status(&self) -> Option<(ExtensionId, ExtensionLifecycleState)> {
        self.active
            .load()
            .as_ref()
            .as_ref()
            .map(|ext| (ext.manifest.id.clone(), ext.state))
    }

    /// Validates, compiles, verifies ABI v1 exports, and atomically activates `artifact_bytes`.
    ///
    /// If validation or compilation fails, any previously active extension remains untouched (LKG).
    pub fn load_and_activate(
        &self,
        manifest: ExtensionManifest,
        artifact_bytes: &[u8],
    ) -> Result<(), ExtensionError> {
        manifest.limits.validate()?;
        if !manifest.abi_version.is_supported() {
            return Err(ExtensionError::new(
                ExtensionErrorCode::UnsupportedAbi,
                "unsupported extension ABI version",
            ));
        }
        verify_artifact_digest(artifact_bytes, &manifest.sha256_digest)?;

        let module = Module::new(&self.engine, artifact_bytes).map_err(|err| {
            ExtensionError::new(
                ExtensionErrorCode::CompileFailed,
                format!("Wasm compilation failed: {err}"),
            )
        })?;

        // Verify ABI negotiation before activating.
        let mut probe_store = self.build_store(&manifest)?;
        let probe_instance = self
            .linker
            .instantiate(&mut probe_store, &module)
            .map_err(|err| {
                ExtensionError::new(
                    ExtensionErrorCode::LinkFailed,
                    format!("Wasm link/instantiate failed: {err}"),
                )
            })?;
        let abi_fn = probe_instance
            .get_typed_func::<(), i32>(&mut probe_store, "taiz_abi_version")
            .map_err(|_| {
                ExtensionError::new(
                    ExtensionErrorCode::UnsupportedAbi,
                    "guest missing required export 'taiz_abi_version() -> i32'",
                )
            })?;
        let reported_abi = abi_fn.call(&mut probe_store, ()).map_err(|err| {
            ExtensionError::new(
                ExtensionErrorCode::GuestTrap,
                format!("guest trapped during ABI probe: {err}"),
            )
        })?;
        if reported_abi as u32 != SUPPORTED_ABI_VERSION {
            return Err(ExtensionError::new(
                ExtensionErrorCode::UnsupportedAbi,
                format!("guest reported ABI {reported_abi}, expected {SUPPORTED_ABI_VERSION}"),
            ));
        }
        // Verify hook export exists if declared.
        if manifest.hooks.contains(&HookPoint::OnRequestHeaders) {
            let _ = probe_instance
                .get_typed_func::<(i32, i32), i32>(&mut probe_store, "taiz_on_request_headers")
                .map_err(|_| {
                    ExtensionError::new(
                        ExtensionErrorCode::UnsupportedAbi,
                        "guest missing export 'taiz_on_request_headers(i32, i32) -> i32'",
                    )
                })?;
        }

        let new_ext = Arc::new(ActiveExtension {
            manifest,
            module,
            state: ExtensionLifecycleState::Active,
            inflight: AtomicUsize::new(0),
            draining: AtomicBool::new(false),
        });
        let id_str = new_ext.manifest.id.as_str().to_owned();
        let ver_str = new_ext.manifest.version.0.clone();
        self.active.store(Arc::new(Some(new_ext)));
        self.metrics.inc_loads();
        tracing::info!(
            subsystem = "extensions",
            extension_id = %id_str,
            extension_version = %ver_str,
            "activated sandboxed Wasmtime extension"
        );
        Ok(())
    }

    /// Invokes `on_request_headers` on the active extension, enforcing fuel, memory,
    /// epoch deadline, concurrency cap, default-deny host capabilities, and failure policy.
    pub fn invoke_on_request_headers(
        &self,
        input: &HookInput<'_>,
    ) -> Result<HookDecision, ExtensionError> {
        let loaded = self.active.load();
        let Some(ref ext) = **loaded else {
            return Ok(HookDecision::pass());
        };
        if ext.draining.load(Ordering::Acquire) {
            return Ok(HookDecision::pass());
        }

        // Enforce bounded concurrency per extension.
        let prev = ext.inflight.fetch_add(1, Ordering::AcqRel);
        if prev >= ext.manifest.limits.max_concurrent_invocations {
            ext.inflight.fetch_sub(1, Ordering::AcqRel);
            self.metrics.inc_concurrency_rejected();
            return Err(ExtensionError::new(
                ExtensionErrorCode::ConcurrencyLimitExceeded,
                "extension max_concurrent_invocations exceeded",
            ));
        }

        let result = self.run_request_hook(ext, input);
        ext.inflight.fetch_sub(1, Ordering::AcqRel);

        match result {
            Ok(decision) => Ok(decision),
            Err(err) => {
                tracing::warn!(
                    subsystem = "extensions",
                    extension_id = %ext.manifest.id,
                    hook = "on_request_headers",
                    error_code = err.code.as_str(),
                    "extension invocation failed"
                );
                match ext.manifest.failure_policy {
                    FailurePolicy::FailOpen => Ok(HookDecision::pass()),
                    FailurePolicy::FailClosed => Err(err),
                }
            }
        }
    }

    /// Begins draining the active extension, waiting up to `drain_timeout` for in-flight calls.
    /// Returns `true` if drained cleanly before the deadline.
    pub fn unload_with_drain(&self, drain_timeout: Duration) -> bool {
        let prev = self.active.swap(Arc::new(None));
        let Some(ext) = prev.as_ref().as_ref() else {
            return true;
        };
        ext.draining.store(true, Ordering::Release);
        let deadline = Instant::now() + drain_timeout;
        while ext.inflight.load(Ordering::Acquire) > 0 {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
        true
    }

    fn build_store(
        &self,
        manifest: &ExtensionManifest,
    ) -> Result<Store<GuestStoreState>, ExtensionError> {
        let store_limits = StoreLimitsBuilder::new()
            .memory_size(manifest.limits.max_memory_bytes)
            .trap_on_grow_failure(true)
            .build();
        let state = GuestStoreState {
            extension_id: manifest.id.as_str().to_owned(),
            capabilities: manifest.capabilities.clone(),
            limits: manifest.limits,
            store_limits,
            set_request_headers: Vec::new(),
            set_response_headers: Vec::new(),
            metrics: Arc::clone(&self.metrics),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.store_limits);
        store.set_fuel(manifest.limits.max_fuel).map_err(|err| {
            ExtensionError::new(
                ExtensionErrorCode::InstantiateFailed,
                format!("failed to set fuel: {err}"),
            )
        })?;
        let ticks =
            (manifest.limits.deadline.as_millis() / EPOCH_TICK_INTERVAL.as_millis()).max(1) as u64;
        store.set_epoch_deadline(ticks);
        Ok(store)
    }

    fn run_request_hook(
        &self,
        ext: &ActiveExtension,
        input: &HookInput<'_>,
    ) -> Result<HookDecision, ExtensionError> {
        self.metrics.inc_invocations();
        let mut store = self.build_store(&ext.manifest)?;
        let instance = self
            .linker
            .instantiate(&mut store, &ext.module)
            .map_err(|err| self.classify_wasmtime_err(err))?;

        let func = instance
            .get_typed_func::<(i32, i32), i32>(&mut store, "taiz_on_request_headers")
            .map_err(|_| {
                ExtensionError::new(
                    ExtensionErrorCode::UnsupportedAbi,
                    "missing taiz_on_request_headers export",
                )
            })?;

        let method_code = method_to_code(input.method);
        let path_len = input.path.len().min(i32::MAX as usize) as i32;
        let code = func
            .call(&mut store, (method_code, path_len))
            .map_err(|err| self.classify_wasmtime_err(err))?;

        let action = match code {
            0 => HookAction::Continue,
            400..=599 => HookAction::Reject {
                status: code as u16,
            },
            _ => {
                self.metrics.inc_malformed_outputs();
                return Err(ExtensionError::new(
                    ExtensionErrorCode::MalformedOutput,
                    format!("guest returned invalid hook status code {code}"),
                ));
            }
        };

        let st = store.data();
        Ok(HookDecision {
            action,
            set_request_headers: st.set_request_headers.clone(),
            set_response_headers: st.set_response_headers.clone(),
        })
    }

    fn classify_wasmtime_err(&self, err: wasmtime::Error) -> ExtensionError {
        if let Some(trap) = err.downcast_ref::<Trap>() {
            return match trap {
                Trap::OutOfFuel => {
                    self.metrics.inc_fuel_exhausted();
                    ExtensionError::new(
                        ExtensionErrorCode::FuelExhausted,
                        "guest exhausted instruction fuel budget",
                    )
                }
                Trap::Interrupt => {
                    self.metrics.inc_deadlines();
                    ExtensionError::new(
                        ExtensionErrorCode::DeadlineExceeded,
                        "guest exceeded wall-clock deadline",
                    )
                }
                other => {
                    self.metrics.inc_traps();
                    ExtensionError::new(
                        ExtensionErrorCode::GuestTrap,
                        format!("guest trapped: {other}"),
                    )
                }
            };
        }
        let msg = err.to_string();
        if msg.contains("capability") {
            ExtensionError::new(ExtensionErrorCode::CapabilityDenied, msg)
        } else if msg.contains("memory") {
            ExtensionError::new(ExtensionErrorCode::MemoryLimitExceeded, msg)
        } else {
            self.metrics.inc_traps();
            ExtensionError::new(ExtensionErrorCode::GuestTrap, msg)
        }
    }
}

impl Drop for WasmtimeRuntime {
    fn drop(&mut self) {
        self.watchdog_stop.store(true, Ordering::Release);
        if let Some(h) = self.watchdog_handle.take() {
            let _ = h.join();
        }
    }
}

fn register_host_functions(linker: &mut Linker<GuestStoreState>) -> Result<(), ExtensionError> {
    // 1. log_emit(ptr, len) -> i32 (requires LogEmit capability)
    linker
        .func_wrap(
            HOST_MODULE,
            "log_emit",
            |mut caller: Caller<'_, GuestStoreState>, ptr: i32, len: i32| -> i32 {
                if check_capability(&caller.data().capabilities, ExtensionCapability::LogEmit)
                    .is_err()
                {
                    caller.data().metrics.inc_capability_denials();
                    return -1;
                }
                let Some(msg) = read_guest_str(&mut caller, ptr, len) else {
                    return -2;
                };
                tracing::info!(
                    subsystem = "extensions",
                    extension_id = %caller.data().extension_id,
                    guest_msg = %msg,
                    "extension diagnostic event"
                );
                0
            },
        )
        .map_err(|e| ExtensionError::new(ExtensionErrorCode::LinkFailed, e.to_string()))?;

    // 2. set_response_header(name_ptr, name_len, val_ptr, val_len) -> i32
    linker
        .func_wrap(
            HOST_MODULE,
            "set_response_header",
            |mut caller: Caller<'_, GuestStoreState>, np: i32, nl: i32, vp: i32, vl: i32| -> i32 {
                if check_capability(
                    &caller.data().capabilities,
                    ExtensionCapability::SetResponseHeader,
                )
                .is_err()
                {
                    caller.data().metrics.inc_capability_denials();
                    return -1;
                }
                if caller.data().set_response_headers.len()
                    >= caller.data().limits.max_header_mutations
                {
                    caller.data().metrics.inc_malformed_outputs();
                    return -3;
                }
                let Some(name) = read_guest_str(&mut caller, np, nl) else {
                    return -2;
                };
                let Some(val) = read_guest_str(&mut caller, vp, vl) else {
                    return -2;
                };
                match validate_header_mutation(&name, &val, &caller.data().limits) {
                    Ok(pair) => {
                        caller.data_mut().set_response_headers.push(pair);
                        0
                    }
                    Err(_) => {
                        caller.data().metrics.inc_malformed_outputs();
                        -4
                    }
                }
            },
        )
        .map_err(|e| ExtensionError::new(ExtensionErrorCode::LinkFailed, e.to_string()))?;

    // 3. set_request_header(name_ptr, name_len, val_ptr, val_len) -> i32
    linker
        .func_wrap(
            HOST_MODULE,
            "set_request_header",
            |mut caller: Caller<'_, GuestStoreState>, np: i32, nl: i32, vp: i32, vl: i32| -> i32 {
                if check_capability(
                    &caller.data().capabilities,
                    ExtensionCapability::SetRequestHeader,
                )
                .is_err()
                {
                    caller.data().metrics.inc_capability_denials();
                    return -1;
                }
                if caller.data().set_request_headers.len()
                    >= caller.data().limits.max_header_mutations
                {
                    caller.data().metrics.inc_malformed_outputs();
                    return -3;
                }
                let Some(name) = read_guest_str(&mut caller, np, nl) else {
                    return -2;
                };
                let Some(val) = read_guest_str(&mut caller, vp, vl) else {
                    return -2;
                };
                match validate_header_mutation(&name, &val, &caller.data().limits) {
                    Ok(pair) => {
                        caller.data_mut().set_request_headers.push(pair);
                        0
                    }
                    Err(_) => {
                        caller.data().metrics.inc_malformed_outputs();
                        -4
                    }
                }
            },
        )
        .map_err(|e| ExtensionError::new(ExtensionErrorCode::LinkFailed, e.to_string()))?;

    Ok(())
}

fn read_guest_str(caller: &mut Caller<'_, GuestStoreState>, ptr: i32, len: i32) -> Option<String> {
    if ptr < 0 || len < 0 || len as usize > MAX_HOST_STR_READ {
        return None;
    }
    let mem = caller.get_export("memory")?.into_memory()?;
    let data = mem.data(caller);
    let start = ptr as usize;
    let end = start.checked_add(len as usize)?;
    let slice = data.get(start..end)?;
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn method_to_code(method: &str) -> i32 {
    match method.to_ascii_uppercase().as_str() {
        "GET" => 1,
        "HEAD" => 2,
        "POST" => 3,
        "PUT" => 4,
        "DELETE" => 5,
        "PATCH" => 6,
        "OPTIONS" => 7,
        _ => 0,
    }
}
