//! Comprehensive tests for WP-007 Routing & Upstream Registry (`routing-upstream-v1`).

use std::error::Error;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use taiz::domain::{
    Backend, BackendId, DomainError, DomainErrorCode, DomainSnapshot, Host, HttpMethod, PathPrefix,
    Port, Route, RouteId, RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup,
    UpstreamGroupId,
};
use taiz::engine::pingora::{PingoraConfig, PingoraEngine};
use taiz::engine::{EngineState, ProxyEngine};
use taiz::pipeline::{BodyStreamState, HeaderMetadata, PipelineErrorCode, RequestDescription};
use taiz::routing::{
    BackendCandidate, BackendSelector, RouteDecision, RouteMatchOutcome, RouteMatcher,
    RoutedDispatcher, RoutingError, RoutingErrorCode, RoutingInput, SnapshotRouter,
    UpstreamCandidates, UpstreamRegistry,
};
use taiz::runtime::RuntimeStore;

const IO_TIMEOUT: Duration = Duration::from_secs(3);

fn endpoint(port: u16) -> Result<UpstreamEndpoint, Box<dyn Error>> {
    Ok(UpstreamEndpoint::new(
        Scheme::Http,
        Host::parse("127.0.0.1")?,
        Port::new(port)?,
    ))
}

fn make_group(group_id: &str, backends: &[(&str, u16)]) -> Result<UpstreamGroup, Box<dyn Error>> {
    let mut built = Vec::with_capacity(backends.len());
    for (id, port) in backends {
        built.push(Backend::new(BackendId::new(*id)?, endpoint(*port)?));
    }
    Ok(UpstreamGroup::new(UpstreamGroupId::new(group_id)?, built)?)
}

#[derive(Debug, Clone, Copy)]
struct FirstCandidateSelector;

impl BackendSelector for FirstCandidateSelector {
    fn select(
        &self,
        _decision: &RouteDecision,
        candidates: &UpstreamCandidates,
    ) -> Result<BackendCandidate, RoutingError> {
        candidates.candidates().first().cloned().ok_or_else(|| {
            RoutingError::InternalRegistryInconsistency {
                reason: Arc::from("empty candidates"),
            }
        })
    }
}

#[derive(Debug, Clone)]
struct FixedSecondSelector;

impl BackendSelector for FixedSecondSelector {
    fn select(
        &self,
        _decision: &RouteDecision,
        candidates: &UpstreamCandidates,
    ) -> Result<BackendCandidate, RoutingError> {
        candidates
            .candidates()
            .get(1)
            .or_else(|| candidates.candidates().first())
            .cloned()
            .ok_or_else(|| RoutingError::InternalRegistryInconsistency {
                reason: Arc::from("empty candidates"),
            })
    }
}

#[derive(Debug, Clone)]
struct RogueSelector;

impl BackendSelector for RogueSelector {
    fn select(
        &self,
        _decision: &RouteDecision,
        _candidates: &UpstreamCandidates,
    ) -> Result<BackendCandidate, RoutingError> {
        let id =
            BackendId::new("rogue").map_err(|e| RoutingError::InternalRegistryInconsistency {
                reason: Arc::from(e.to_string()),
            })?;
        let ep = UpstreamEndpoint::parse("http://127.0.0.1:19999").map_err(|e| {
            RoutingError::InternalRegistryInconsistency {
                reason: Arc::from(e.to_string()),
            }
        })?;
        Ok(BackendCandidate::new(id, ep))
    }
}

struct LoopbackHttpServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl LoopbackHttpServer {
    fn start<F>(handler: F) -> Result<Self, Box<dyn Error>>
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handler = Arc::new(handler);

        let join = thread::spawn(move || {
            while !stop_flag.load(AtomicOrdering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        let h = Arc::clone(&handler);
                        thread::spawn(move || h(stream));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            addr,
            stop,
            join: Some(join),
        })
    }

    fn port(&self) -> u16 {
        self.addr.port()
    }
}

impl Drop for LoopbackHttpServer {
    fn drop(&mut self) {
        self.stop.store(true, AtomicOrdering::Release);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(100));
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn send_raw_and_read_all(addr: SocketAddr, req: &[u8]) -> Result<String, Box<dyn Error>> {
    let mut stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(req)?;
    stream.flush()?;
    let mut out = Vec::new();
    stream.read_to_end(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn read_request_head(stream: &mut TcpStream) -> String {
    let mut buf = [0_u8; 4096];
    let mut data = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if data.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

#[test]
fn route_matching_precedence_boundaries_and_order_invariance() -> Result<(), Box<dyn Error>> {
    let g_root = make_group("g-root", &[("b-root", 8081)])?;
    let g_any_api = make_group("g-any-api", &[("b-any-api", 8082)])?;
    let g_any_api_post = make_group("g-any-api-post", &[("b-post", 8083)])?;
    let g_any_api_slash = make_group("g-any-api-slash", &[("b-slash", 8084)])?;
    let g_host_root = make_group("g-host-root", &[("b-host-root", 8085)])?;
    let g_host_api_v1 = make_group("g-host-api-v1", &[("b-host-v1", 8086)])?;
    let g_case_upper = make_group("g-case-upper", &[("b-upper", 8087)])?;
    let g_pct = make_group("g-pct", &[("b-pct", 8088)])?;
    let g_v6 = make_group("g-v6", &[("b-v6", 8089)])?;

    let routes_forward = vec![
        Route::new(
            RouteId::new("any-root")?,
            None,
            PathPrefix::root(),
            [],
            UpstreamGroupId::new("g-root")?,
        ),
        Route::new(
            RouteId::new("any-api-any")?,
            None,
            PathPrefix::new("/api")?,
            [],
            UpstreamGroupId::new("g-any-api")?,
        ),
        Route::new(
            RouteId::new("any-api-post")?,
            None,
            PathPrefix::new("/api")?,
            [HttpMethod::POST],
            UpstreamGroupId::new("g-any-api-post")?,
        ),
        Route::new(
            RouteId::new("any-api-slash")?,
            None,
            PathPrefix::new("/api/")?,
            [],
            UpstreamGroupId::new("g-any-api-slash")?,
        ),
        Route::new(
            RouteId::new("host-root")?,
            Some(Host::parse("api.service.internal.invalid")?),
            PathPrefix::root(),
            [],
            UpstreamGroupId::new("g-host-root")?,
        ),
        Route::new(
            RouteId::new("host-api-v1")?,
            Some(Host::parse("api.service.internal.invalid")?),
            PathPrefix::new("/api/v1")?,
            [HttpMethod::GET],
            UpstreamGroupId::new("g-host-api-v1")?,
        ),
        Route::new(
            RouteId::new("host-upper-case")?,
            Some(Host::parse("case.invalid")?),
            PathPrefix::new("/API")?,
            [],
            UpstreamGroupId::new("g-case-upper")?,
        ),
        Route::new(
            RouteId::new("host-pct")?,
            Some(Host::parse("pct.invalid")?),
            PathPrefix::new("/items%2Fraw")?,
            [],
            UpstreamGroupId::new("g-pct")?,
        ),
        Route::new(
            RouteId::new("v6-api")?,
            Some(Host::parse("::1")?),
            PathPrefix::new("/v6")?,
            [HttpMethod::new("get")?],
            UpstreamGroupId::new("g-v6")?,
        ),
    ];

    let mut routes_reversed = routes_forward.clone();
    routes_reversed.reverse();

    let groups = [
        g_root,
        g_any_api,
        g_any_api_post,
        g_any_api_slash,
        g_host_root,
        g_host_api_v1,
        g_case_upper,
        g_pct,
        g_v6,
    ];

    let snap_fwd = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        routes_forward,
        groups.iter().cloned(),
    )?;
    let snap_rev = DomainSnapshot::new(RuntimeGeneration::new(1), routes_reversed, groups)?;
    assert_eq!(snap_fwd.routes(), snap_rev.routes());

    let h_fwd = RuntimeStore::new(snap_fwd).acquire();
    let h_rev = RuntimeStore::new(snap_rev).acquire();
    let router = SnapshotRouter::new();

    let cases = [
        // Specific host beats longer any-host prefix, and host port + uppercase + trailing dot normalize cleanly.
        (
            HttpMethod::GET,
            Some("API.Service.Internal.INVALID.:8443"),
            "/api",
            "host-root",
        ),
        // Specific host + longer prefix + explicit method GET.
        (
            HttpMethod::GET,
            Some("api.service.internal.invalid"),
            "/api/v1/orders",
            "host-api-v1",
        ),
        // Same host/path with POST misses host-api-v1 (GET-only) and falls back to host-root (longer host precedence over any-host).
        (
            HttpMethod::POST,
            Some("api.service.internal.invalid"),
            "/api/v1/orders",
            "host-root",
        ),
        // Any-host: /api/ beats /api because byte length 5 > 4.
        (
            HttpMethod::GET,
            Some("other.invalid"),
            "/api/users",
            "any-api-slash",
        ),
        // Repeated slash inside path after `/api`: /api//v1 matches `/api/` (bytes start with `/api/`), not collapsed.
        (
            HttpMethod::GET,
            Some("other.invalid"),
            "/api//v1",
            "any-api-slash",
        ),
        // Trailing-slash route `/api/` does NOT match `/api`; `/api` matches, POST wins over any-method.
        (
            HttpMethod::POST,
            Some("other.invalid"),
            "/api",
            "any-api-post",
        ),
        // Explicit GET on `/api` falls back to any-method `any-api-any`.
        (
            HttpMethod::GET,
            Some("other.invalid"),
            "/api",
            "any-api-any",
        ),
        // Segment boundary: `/apix` must NOT match `/api`; falls back to root.
        (HttpMethod::GET, Some("other.invalid"), "/apix", "any-root"),
        // Leading repeated slash `//api` does NOT collapse to `/api`; matches `/`.
        (HttpMethod::GET, Some("other.invalid"), "//api", "any-root"),
        // Case sensitivity: `/API` matches host-upper-case, `/api` does not.
        (
            HttpMethod::GET,
            Some("case.invalid"),
            "/API/x",
            "host-upper-case",
        ),
        // Percent-encoding verbatim: `%2F` does not decode to `/`.
        (
            HttpMethod::GET,
            Some("pct.invalid"),
            "/items%2Fraw/1",
            "host-pct",
        ),
        // Bracketed IPv6 host + port and case-sensitive custom lowercase method `get`.
        (
            HttpMethod::new("get")?,
            Some("[::1]:8080"),
            "/v6/info",
            "v6-api",
        ),
        // Method comparison is case-sensitive (`GET` does not match `get`-only `/v6` route -> hits `any-root`).
        (HttpMethod::GET, Some("[::1]:8080"), "/v6/info", "any-root"),
        // Unbracketed IPv6 without port also normalizes cleanly.
        (HttpMethod::new("get")?, Some("::1"), "/v6", "v6-api"),
        // Request with None authority matches any-host routes.
        (HttpMethod::POST, None, "/api", "any-api-post"),
    ];

    for (method, authority, path, expected_route) in cases {
        let in_fwd = RoutingInput::new(method.clone(), authority, path, h_fwd.clone())?;
        let in_rev = RoutingInput::new(method, authority, path, h_rev.clone())?;
        let out_fwd = router.match_route(&in_fwd)?;
        let out_rev = router.match_route(&in_rev)?;
        assert_eq!(out_fwd, out_rev, "permutation order affected {path}");
        let decision = out_fwd
            .decision()
            .ok_or_else(|| format!("expected match for {path}"))?;
        assert_eq!(decision.route_id().as_str(), expected_route);
        assert_eq!(decision.generation(), RuntimeGeneration::new(1));
    }

    // Snapshot with empty routes returns typed NoRoute (never panics).
    let empty_snap = DomainSnapshot::new(RuntimeGeneration::new(2), [], [g_root_copy()?])?;
    let empty_handle = RuntimeStore::new(empty_snap).acquire();
    let empty_in = RoutingInput::new(HttpMethod::GET, Some("example.invalid"), "/x", empty_handle)?;
    assert_eq!(
        router.match_route(&empty_in)?,
        RouteMatchOutcome::NoRoute {
            generation: RuntimeGeneration::new(2)
        }
    );

    // Explicit host-specific snapshot without any-host fallback also returns typed NoRoute on unknown host.
    let g_only = g_root_copy()?;
    let host_only = Route::new(
        RouteId::new("only-specific")?,
        Some(Host::parse("only.invalid")?),
        PathPrefix::root(),
        [],
        g_only.id().clone(),
    );
    let specific_snap = DomainSnapshot::new(RuntimeGeneration::new(3), [host_only], [g_only])?;
    let specific_handle = RuntimeStore::new(specific_snap).acquire();
    let miss_in = RoutingInput::new(HttpMethod::GET, Some("miss.invalid"), "/", specific_handle)?;
    assert_eq!(
        router.match_route(&miss_in)?,
        RouteMatchOutcome::NoRoute {
            generation: RuntimeGeneration::new(3)
        }
    );

    Ok(())
}

fn g_root_copy() -> Result<UpstreamGroup, Box<dyn Error>> {
    make_group("g-root", &[("b-root", 8081)])
}

#[test]
fn upstream_group_resolution_and_canonical_order() -> Result<(), Box<dyn Error>> {
    // Distinct BackendIds sharing the exact same endpoint must stay distinct,
    // and candidate ordering must follow canonical BackendId ascending order regardless of input slice order.
    let ep_shared = endpoint(9001)?;
    let ep_other = endpoint(9002)?;
    let group_id = UpstreamGroupId::new("canonical-group")?;

    let group_unordered = UpstreamGroup::new(
        group_id.clone(),
        [
            Backend::new(BackendId::new("b-zeta")?, ep_shared.clone()),
            Backend::new(BackendId::new("b-alpha")?, ep_other.clone()),
            Backend::new(BackendId::new("b-beta")?, ep_shared),
        ],
    )?;
    let route = Route::new(
        RouteId::new("r1")?,
        None,
        PathPrefix::root(),
        [],
        group_id.clone(),
    );
    let snap = DomainSnapshot::new(RuntimeGeneration::new(10), [route], [group_unordered])?;
    let handle = RuntimeStore::new(snap).acquire();

    let router = SnapshotRouter::new();
    let input = RoutingInput::new(HttpMethod::GET, None, "/test", handle.clone())?;
    let resolved = router
        .resolve(&input)?
        .ok_or("expected route match for canonical-group")?;

    assert_eq!(resolved.decision().upstream_group_id(), &group_id);
    assert_eq!(resolved.decision().generation(), RuntimeGeneration::new(10));
    assert_eq!(resolved.candidates().group_id(), &group_id);
    assert_eq!(
        resolved.candidates().generation(),
        RuntimeGeneration::new(10)
    );

    let ids: Vec<&str> = resolved
        .candidates()
        .candidates()
        .iter()
        .map(|c| c.id().as_str())
        .collect();
    assert_eq!(ids, vec!["b-alpha", "b-beta", "b-zeta"]);
    // Duplicate endpoint preserved on b-beta and b-zeta.
    assert_eq!(
        resolved.candidates().candidates()[1].endpoint(),
        resolved.candidates().candidates()[2].endpoint()
    );
    assert_eq!(resolved.candidates().len(), 3);
    assert!(!resolved.candidates().is_empty());

    // Missing upstream group yields typed consistency error.
    let missing_id = UpstreamGroupId::new("does-not-exist")?;
    let missing_err = router
        .resolve_group(&missing_id, &handle)
        .err()
        .ok_or("expected MissingUpstreamGroup")?;
    assert_eq!(missing_err.code(), RoutingErrorCode::MissingUpstreamGroup);
    assert!(matches!(
        missing_err,
        RoutingError::MissingUpstreamGroup {
            route_id: None,
            generation,
            ..
        } if generation == RuntimeGeneration::new(10)
    ));

    // Resolving a RouteDecision pointing to missing group attaches route_id.
    let bogus_decision =
        RouteDecision::new(RouteId::new("r1")?, missing_id, RuntimeGeneration::new(10));
    let missing_for_decision = router
        .resolve_for_decision(&bogus_decision, &handle)
        .err()
        .ok_or("expected MissingUpstreamGroup for decision")?;
    assert!(matches!(
        missing_for_decision,
        RoutingError::MissingUpstreamGroup {
            route_id: Some(ref r),
            ..
        } if r.as_str() == "r1"
    ));

    // Empty UpstreamGroup rejected by WP-002 policy.
    let empty_err = UpstreamGroup::new(UpstreamGroupId::new("empty-g")?, [])
        .err()
        .ok_or("expected EmptyUpstreamGroup")?;
    assert_eq!(empty_err.code(), DomainErrorCode::EmptyUpstreamGroup);
    assert!(matches!(empty_err, DomainError::EmptyUpstreamGroup { .. }));

    Ok(())
}

#[test]
fn snapshot_and_generation_isolation_under_concurrency() -> Result<(), Box<dyn Error>> {
    let build_gen_snapshot =
        |generation: u64, port: u16| -> Result<DomainSnapshot, Box<dyn Error>> {
            let gid = UpstreamGroupId::new(format!("g-{generation}"))?;
            let group = UpstreamGroup::new(
                gid.clone(),
                [Backend::new(
                    BackendId::new(format!("b-{generation}"))?,
                    endpoint(port)?,
                )],
            )?;
            let route = Route::new(
                RouteId::new(format!("r-{generation}"))?,
                Some(Host::parse("pinned.invalid")?),
                PathPrefix::new("/svc")?,
                [],
                gid,
            );
            Ok(DomainSnapshot::new(
                RuntimeGeneration::new(generation),
                [route],
                [group],
            )?)
        };

    let store = RuntimeStore::new(build_gen_snapshot(1, 9101)?);
    let router = SnapshotRouter::new();

    // Pin generation 1 handle before publishing generation 2.
    let req1_handle = store.acquire();
    let req1_input = RoutingInput::new(
        HttpMethod::GET,
        Some("pinned.invalid"),
        "/svc/items",
        req1_handle.clone(),
    )?;
    let req1_decision = router
        .match_route(&req1_input)?
        .decision()
        .cloned()
        .ok_or("expected match on gen 1")?;
    assert_eq!(req1_decision.generation(), RuntimeGeneration::new(1));
    assert_eq!(req1_decision.route_id().as_str(), "r-1");

    // Publish generation 2 AFTER matching, BEFORE upstream resolution on req1!
    store.publish(build_gen_snapshot(2, 9202)?)?;

    // Request 1 still resolves against generation 1 (`g-1`, `b-1`, port 9101).
    let req1_candidates = router.resolve_for_decision(&req1_decision, &req1_handle)?;
    assert_eq!(req1_candidates.generation(), RuntimeGeneration::new(1));
    assert_eq!(req1_candidates.group_id().as_str(), "g-1");
    assert_eq!(req1_candidates.candidates()[0].id().as_str(), "b-1");
    assert_eq!(
        req1_candidates.candidates()[0].endpoint().port().get(),
        9101
    );

    // Passing req1's decision with a newly acquired gen-2 handle fails explicitly instead of mixing generations.
    let req2_handle = store.acquire();
    let mix_err = router
        .resolve_for_decision(&req1_decision, &req2_handle)
        .err()
        .ok_or("expected GenerationMismatch")?;
    assert_eq!(mix_err.code(), RoutingErrorCode::GenerationMismatch);

    // New request on generation 2 observes `r-2` -> `g-2` -> `b-2`.
    let req2_input = RoutingInput::new(
        HttpMethod::GET,
        Some("pinned.invalid"),
        "/svc/items",
        req2_handle,
    )?;
    let req2_resolved = router
        .resolve(&req2_input)?
        .ok_or("expected match on gen 2")?;
    assert_eq!(req2_resolved.decision().route_id().as_str(), "r-2");
    assert_eq!(
        req2_resolved.candidates().candidates()[0].id().as_str(),
        "b-2"
    );
    assert_eq!(
        req2_resolved.candidates().candidates()[0]
            .endpoint()
            .port()
            .get(),
        9202
    );

    // Concurrent publisher + readers must always see internally consistent `(gen, route, group, port)`.
    let shared_store = Arc::new(store);
    let stop_readers = Arc::new(AtomicBool::new(false));
    let mut reader_handles = Vec::new();
    for _ in 0..4 {
        let s = Arc::clone(&shared_store);
        let stop = Arc::clone(&stop_readers);
        reader_handles.push(thread::spawn(move || -> Result<(), String> {
            let r = SnapshotRouter::new();
            while !stop.load(AtomicOrdering::Acquire) {
                let h = s.acquire();
                let g = h.generation().value();
                let inp = RoutingInput::new(HttpMethod::GET, Some("pinned.invalid"), "/svc/x", h)
                    .map_err(|e| e.to_string())?;
                let res = r
                    .resolve(&inp)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "missing route".to_string())?;
                let expected_port = if g == 2 { 9202 } else { 9000 + g as u16 };
                if res.decision().generation().value() != g
                    || res.decision().route_id().as_str() != format!("r-{g}")
                    || res.candidates().group_id().as_str() != format!("g-{g}")
                    || res.candidates().candidates()[0].endpoint().port().get() != expected_port
                {
                    return Err(format!("mixed generation observed for {g}: {res:?}"));
                }
            }
            Ok(())
        }));
    }

    for g in 3..=40_u64 {
        shared_store.publish(build_gen_snapshot(g, 9000 + g as u16)?)?;
    }
    stop_readers.store(true, AtomicOrdering::Release);
    for join in reader_handles {
        join.join().map_err(|_| "reader thread panicked")??;
    }

    Ok(())
}

#[test]
fn boundary_validation_and_negative_cases() -> Result<(), Box<dyn Error>> {
    // 1. Verify zero Pingora / Hyper / Tokio / unwrap / expect / unsafe leakage in `crates/taiz/src/routing/`.
    let routing_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/routing");
    for entry in fs::read_dir(&routing_dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let body = fs::read_to_string(&path)?;
            for forbidden in [
                "pingora", "tokio", "hyper", "unsafe", ".unwrap(", ".expect(",
            ] {
                assert!(
                    !body.contains(forbidden),
                    "forbidden token {forbidden:?} found in {}",
                    path.display()
                );
            }
        }
    }

    // 2. Malformed routing inputs yield typed InvalidInput errors (never panics).
    let snap = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [],
        [make_group("g1", &[("b1", 8080)])?],
    )?;
    let handle = RuntimeStore::new(snap).acquire();

    let bad_inputs = [
        (Some("valid.invalid"), ""),
        (Some("valid.invalid"), "relative/path"),
        (Some("valid.invalid"), "/has?query=1"),
        (Some("valid.invalid"), "/has#frag"),
        (Some("valid.invalid"), "/bad\\slash"),
        (Some("valid.invalid"), "/bad\nctrl"),
        (Some(""), "/ok"),
        (Some("   "), "/ok"),
        (Some("user@example.invalid"), "/ok"),
        (Some("bad..host.invalid"), "/ok"),
        (Some("example.invalid:0"), "/ok"),
        (Some("example.invalid:65536"), "/ok"),
        (Some("example.invalid:abc"), "/ok"),
        (Some(":8080"), "/ok"),
        (Some("[::1"), "/ok"),
        (Some("[::1]extra"), "/ok"),
        (Some("bad].invalid"), "/ok"),
        (Some("example.invalid/path"), "/ok"),
    ];
    for (authority, path) in bad_inputs {
        let err = RoutingInput::new(HttpMethod::GET, authority, path, handle.clone())
            .err()
            .ok_or_else(|| format!("expected InvalidInput for ({authority:?}, {path:?})"))?;
        assert_eq!(err.code(), RoutingErrorCode::InvalidInput);
    }

    // 3. Mismatched generation between RequestDescription and RuntimeHandle yields GenerationMismatch.
    let req = RequestDescription::new(
        HttpMethod::GET,
        Some("valid.invalid"),
        "/ok",
        HeaderMetadata::default(),
        BodyStreamState::Empty,
        RuntimeGeneration::new(99),
    )?;
    let gen_err = RoutingInput::from_request(&req, &handle)
        .err()
        .ok_or("expected GenerationMismatch")?;
    assert_eq!(gen_err.code(), RoutingErrorCode::GenerationMismatch);

    // 4. Ambiguous equal-precedence routes are rejected deterministically by DomainSnapshot.
    let g_ambig = make_group("g1", &[("b1", 8080)])?;
    let r_a = Route::new(
        RouteId::new("r-a")?,
        Some(Host::parse("ambig.invalid")?),
        PathPrefix::new("/dup")?,
        [HttpMethod::GET],
        g_ambig.id().clone(),
    );
    let r_b = Route::new(
        RouteId::new("r-b")?,
        Some(Host::parse("ambig.invalid")?),
        PathPrefix::new("/dup")?,
        [HttpMethod::GET, HttpMethod::POST],
        g_ambig.id().clone(),
    );
    let ambig_err = DomainSnapshot::new(RuntimeGeneration::new(2), [r_a, r_b], [g_ambig])
        .err()
        .ok_or("expected AmbiguousRoute")?;
    assert_eq!(ambig_err.code(), DomainErrorCode::AmbiguousRoute);

    Ok(())
}

#[test]
fn end_to_end_wp006_wp007_fake_wp008_and_live_pingora_integration() -> Result<(), Box<dyn Error>> {
    // Two real loopback HTTP/1.1 fixture upstreams (`gen1-api`, `gen2-api`) + `gen1-static`.
    let api_v1_upstream = LoopbackHttpServer::start(|mut stream| {
        let head = read_request_head(&mut stream);
        let body = if head.contains("GET /api/orders") {
            "orders-v1"
        } else {
            "other-v1"
        };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
    })?;

    let api_v2_upstream = LoopbackHttpServer::start(|mut stream| {
        let _ = read_request_head(&mut stream);
        let body = "orders-v2";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
    })?;

    let snap1 = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [Route::new(
            RouteId::new("api-route")?,
            Some(Host::parse("api.taiz.invalid")?),
            PathPrefix::new("/api")?,
            [HttpMethod::GET],
            UpstreamGroupId::new("api-pool")?,
        )],
        [UpstreamGroup::new(
            UpstreamGroupId::new("api-pool")?,
            [
                Backend::new(BackendId::new("b2")?, endpoint(api_v1_upstream.port())?),
                Backend::new(BackendId::new("b1")?, endpoint(api_v1_upstream.port())?),
            ],
        )?],
    )?;

    let store = RuntimeStore::new(snap1);

    // 1. Direct contract check on RoutedDispatcher seam:
    // FixedSecondSelector chooses canonical index 1 (`b2`) out of `[b1, b2]`.
    let dispatcher_contract = RoutedDispatcher::new(FixedSecondSelector);
    let req_desc = RequestDescription::new(
        HttpMethod::GET,
        Some("API.Taiz.INVALID.:8080"),
        "/api/orders?limit=5",
        HeaderMetadata::default(),
        BodyStreamState::Empty,
        RuntimeGeneration::new(1),
    )?;
    let plan =
        taiz::pipeline::RequestDispatcher::plan(&dispatcher_contract, &req_desc, &store.acquire())?;
    assert_eq!(plan.route_id().map(|r| r.as_str()), Some("api-route"));
    assert_eq!(
        plan.upstream_group_id().map(|g| g.as_str()),
        Some("api-pool")
    );
    assert_eq!(plan.backend_id().map(|b| b.as_str()), Some("b2"));

    // Rogue selector returning backend outside UpstreamCandidates fails safely.
    let rogue = RoutedDispatcher::new(RogueSelector);
    let rogue_err = taiz::pipeline::RequestDispatcher::plan(&rogue, &req_desc, &store.acquire())
        .err()
        .ok_or("expected InternalAdapterFailure from rogue selector")?;
    assert_eq!(rogue_err.code(), PipelineErrorCode::InternalAdapterFailure);

    // 2. Live HTTP/1.1 PingoraEngine end-to-end with RoutedDispatcher across live generation swap.
    let mut engine = PingoraEngine::with_pipeline(
        PingoraConfig::loopback(0),
        store.clone(),
        Arc::new(RoutedDispatcher::new(FirstCandidateSelector)),
        None,
    )?;
    engine.prepare(store.acquire())?;
    engine.start()?;
    assert_eq!(engine.state(), EngineState::Running);
    let listen_addr = engine
        .bound_listen_addr()
        .ok_or("expected bound listen address")?;

    let ok_v1 = send_raw_and_read_all(
        listen_addr,
        b"GET /api/orders HTTP/1.1\r\nHost: API.Taiz.INVALID.:8080\r\nConnection: close\r\n\r\n",
    )?;
    assert!(ok_v1.starts_with("HTTP/1.1 200 OK\r\n"), "resp: {ok_v1:?}");
    assert!(ok_v1.ends_with("orders-v1"));

    // Unmatched path (`/apix` fails segment boundary on `/api`) -> 502 NoDispatchPlan, empty body.
    let miss = send_raw_and_read_all(
        listen_addr,
        b"GET /apix HTTP/1.1\r\nHost: api.taiz.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(miss.starts_with("HTTP/1.1 502 "), "miss: {miss:?}");
    assert!(miss.ends_with("\r\n\r\n"));

    // Invalid Host header -> 400 InvalidInput, empty body.
    let bad_host = send_raw_and_read_all(
        listen_addr,
        b"GET /api/orders HTTP/1.1\r\nHost: bad..host.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(
        bad_host.starts_with("HTTP/1.1 400 "),
        "bad_host: {bad_host:?}"
    );

    // Live generation 2 switches `api-pool` to `api_v2_upstream`.
    let snap2 = DomainSnapshot::new(
        RuntimeGeneration::new(2),
        [Route::new(
            RouteId::new("api-route")?,
            Some(Host::parse("api.taiz.invalid")?),
            PathPrefix::new("/api")?,
            [HttpMethod::GET],
            UpstreamGroupId::new("api-pool")?,
        )],
        [UpstreamGroup::new(
            UpstreamGroupId::new("api-pool")?,
            [Backend::new(
                BackendId::new("b1")?,
                endpoint(api_v2_upstream.port())?,
            )],
        )?],
    )?;
    store.publish(snap2)?;

    let ok_v2 = send_raw_and_read_all(
        listen_addr,
        b"GET /api/orders HTTP/1.1\r\nHost: api.taiz.invalid\r\nConnection: close\r\n\r\n",
    )?;
    assert!(ok_v2.starts_with("HTTP/1.1 200 OK\r\n"), "resp: {ok_v2:?}");
    assert!(ok_v2.ends_with("orders-v2"));

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}

#[test]
fn benchmark_simple_route_matching_representative_counts() -> Result<(), Box<dyn Error>> {
    let router = SnapshotRouter::new();
    let group_id = UpstreamGroupId::new("bench-g")?;
    let group = UpstreamGroup::new(
        group_id.clone(),
        [Backend::new(BackendId::new("b1")?, endpoint(8080)?)],
    )?;

    let mut summary = Vec::new();
    for route_count in [10_usize, 100, 1_000, 5_000] {
        let mut routes = Vec::with_capacity(route_count);
        for idx in 0..route_count {
            let host = Some(Host::parse(&format!("svc-{idx}.bench.invalid"))?);
            routes.push(Route::new(
                RouteId::new(format!("r-{idx}"))?,
                host,
                PathPrefix::new(format!("/svc/{idx}"))?,
                [HttpMethod::GET],
                group_id.clone(),
            ));
        }
        let snap = DomainSnapshot::new(RuntimeGeneration::new(1), routes, [group.clone()])?;
        let handle = RuntimeStore::new(snap).acquire();

        // Worst-case scan (hits the fallback/last or unmatched route).
        let target_host = format!("svc-{}.bench.invalid", route_count - 1);
        let target_path = format!("/svc/{}", route_count - 1);
        let input = RoutingInput::new(
            HttpMethod::GET,
            Some(&target_host),
            target_path,
            handle.clone(),
        )?;

        let iterations = if route_count >= 5_000 { 200 } else { 1_000 };
        let start = Instant::now();
        let mut checksum = 0_usize;
        for _ in 0..iterations {
            let out = router.match_route(&input)?;
            if out.decision().is_some() {
                checksum += 1;
            }
        }
        let elapsed = start.elapsed();
        assert_eq!(checksum, iterations);
        let ns_per_match = elapsed.as_nanos() / iterations as u128;
        summary.push((route_count, iterations, ns_per_match));
    }

    // Keep observable output clear when invoked with `--nocapture` and store non-empty check.
    let report = summary
        .iter()
        .map(|(n, it, ns)| format!("{n} routes ({it} iters): {ns} ns/match"))
        .collect::<Vec<_>>()
        .join("; ");
    assert!(!report.is_empty());
    let _guard = Mutex::new(report);
    eprintln!(
        "WP-007 route match baseline: {}",
        _guard.lock().map(|g| g.clone()).unwrap_or_default()
    );

    Ok(())
}
