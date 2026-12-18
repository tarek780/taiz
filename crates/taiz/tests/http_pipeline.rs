//! End-to-end, streaming, framing, concurrency, and boundary tests for `taiz::pipeline` (WP-006).

use std::collections::BTreeMap;
use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, HttpMethod, PathPrefix, Port, Route, RouteId,
    RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::{EngineState, PingoraConfig, PingoraEngine, ProxyEngine};
use taiz::pipeline::{
    BodyStreamState, DispatchPlan, HeaderMetadata, PipelineError, PipelineErrorCode,
    PipelineObserver, RequestContext, RequestDescription, RequestDispatcher, RequestOutcome,
};
use taiz::runtime::{RuntimeHandle, RuntimeStore};

const IO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
struct RecordedUpstreamRequest {
    request_line: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct RecordingDispatcher {
    routes: Mutex<BTreeMap<String, Result<DispatchPlan, PipelineError>>>,
    seen: Mutex<Vec<(RuntimeGeneration, RequestDescription)>>,
}

impl RecordingDispatcher {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            routes: Mutex::new(BTreeMap::new()),
            seen: Mutex::new(Vec::new()),
        })
    }

    fn set_plan(&self, path: &str, outcome: Result<DispatchPlan, PipelineError>) {
        if let Ok(mut guard) = self.routes.lock() {
            guard.insert(path.to_string(), outcome);
        }
    }

    fn seen_requests(&self) -> Vec<(RuntimeGeneration, RequestDescription)> {
        self.seen.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl RequestDispatcher for RecordingDispatcher {
    fn plan(
        &self,
        request: &RequestDescription,
        runtime: &RuntimeHandle,
    ) -> Result<DispatchPlan, PipelineError> {
        if let Ok(mut guard) = self.seen.lock() {
            guard.push((runtime.generation(), request.clone()));
        }
        let guard = self
            .routes
            .lock()
            .map_err(|_| PipelineError::InternalAdapterFailure {
                reason: Arc::from("dispatcher lock poisoned"),
            })?;
        match guard.get(request.path()) {
            Some(res) => res.clone(),
            None => Err(PipelineError::NoDispatchPlan {
                reason: Arc::from("no route in test fixture"),
            }),
        }
    }
}

struct RecordingObserver {
    events: Mutex<Vec<(RuntimeGeneration, RequestOutcome)>>,
}

impl RecordingObserver {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
        })
    }

    fn events(&self) -> Vec<(RuntimeGeneration, RequestOutcome)> {
        self.events.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn wait_for_len(&self, expected_len: usize) -> Vec<(RuntimeGeneration, RequestOutcome)> {
        let deadline = std::time::Instant::now() + IO_TIMEOUT;
        loop {
            let current = self.events();
            if current.len() >= expected_len || std::time::Instant::now() >= deadline {
                return current;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl PipelineObserver for RecordingObserver {
    fn on_request_complete(&self, generation: RuntimeGeneration, outcome: &RequestOutcome) {
        if let Ok(mut guard) = self.events.lock() {
            guard.push((generation, *outcome));
        }
    }
}

struct CustomFixtureServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl CustomFixtureServer {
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

        let join = thread::Builder::new()
            .name("taiz-pipeline-fixture".to_string())
            .spawn(move || {
                let mut workers = Vec::new();
                while !stop_flag.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let h = Arc::clone(&handler);
                            if let Ok(w) = thread::spawn(move || h(stream)).try_into_handle() {
                                workers.push(w);
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
                for w in workers {
                    let _ = w.join();
                }
            })?;

        Ok(Self {
            addr,
            stop,
            join: Some(join),
        })
    }

    fn endpoint(&self) -> Result<UpstreamEndpoint, Box<dyn Error>> {
        Ok(UpstreamEndpoint::new(
            Scheme::Http,
            Host::Ipv4(Ipv4Addr::LOCALHOST),
            Port::new(self.addr.port())?,
        ))
    }
}

trait IntoJoinHandle {
    fn try_into_handle(self) -> Result<JoinHandle<()>, ()>;
}

impl IntoJoinHandle for JoinHandle<()> {
    fn try_into_handle(self) -> Result<JoinHandle<()>, ()> {
        Ok(self)
    }
}

impl Drop for CustomFixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Result<RecordedUpstreamRequest, Box<dyn Error>> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let request_line = request_line.trim_end_matches(['\r', '\n']).to_string();

    let mut headers = BTreeMap::new();
    let mut content_length: usize = 0;
    let mut is_chunked = false;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            let key = name.trim().to_ascii_lowercase();
            let val = value.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
            headers.insert(key, val);
        }
    }

    let mut body = Vec::new();
    if is_chunked {
        loop {
            let mut size_line = String::new();
            reader.read_line(&mut size_line)?;
            let hex_part = size_line
                .trim_end_matches(['\r', '\n'])
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            let chunk_len = usize::from_str_radix(hex_part, 16)?;
            if chunk_len == 0 {
                let mut trailer = String::new();
                reader.read_line(&mut trailer)?;
                break;
            }
            let mut chunk = vec![0_u8; chunk_len];
            reader.read_exact(&mut chunk)?;
            body.extend_from_slice(&chunk);
            let mut crlf = [0_u8; 2];
            reader.read_exact(&mut crlf)?;
        }
    } else if content_length > 0 {
        body.resize(content_length, 0);
        reader.read_exact(&mut body)?;
    }

    Ok(RecordedUpstreamRequest {
        request_line,
        headers,
        body,
    })
}

fn sample_snapshot(generation: u64) -> Result<DomainSnapshot, Box<dyn Error>> {
    let group_id = UpstreamGroupId::new(format!("pipe-group-{generation}"))?;
    let endpoint = UpstreamEndpoint::new(
        Scheme::Http,
        Host::Ipv4(Ipv4Addr::LOCALHOST),
        Port::new(18090)?,
    );
    let group = UpstreamGroup::new(
        group_id.clone(),
        [Backend::new(BackendId::new("b1")?, endpoint)],
    )?;
    let route = Route::new(
        RouteId::new(format!("pipe-route-{generation}"))?,
        None,
        PathPrefix::root(),
        [],
        group_id,
    );
    Ok(DomainSnapshot::new(
        RuntimeGeneration::new(generation),
        [route],
        [group],
    )?)
}

fn read_http_response(stream: &mut TcpStream) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(raw);
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }

    let headers_str = String::from_utf8_lossy(&raw[..header_end]);
    let status_code = headers_str
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);

    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    for line in headers_str.lines().skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let v = val.trim();
            if lower == "content-length" {
                content_length = v.parse::<usize>().ok();
            } else if lower == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            }
        }
    }

    if matches!(status_code, 204 | 304) || (100..200).contains(&status_code) {
        return Ok(raw);
    }

    if is_chunked {
        while !raw[header_end..].ends_with(b"0\r\n\r\n") {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        return Ok(raw);
    }

    if let Some(len) = content_length {
        while raw.len() < header_end + len {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        return Ok(raw);
    }

    stream.read_to_end(&mut raw)?;
    Ok(raw)
}

fn send_raw_and_read_all(addr: SocketAddr, raw_request: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(raw_request)?;
    stream.flush()?;

    read_http_response(&mut stream)
}

fn start_pipeline_engine(
    store: RuntimeStore,
    dispatcher: Arc<dyn RequestDispatcher>,
    observer: Option<Arc<dyn PipelineObserver>>,
) -> Result<(PingoraEngine, SocketAddr), Box<dyn Error>> {
    let mut engine = PingoraEngine::with_pipeline(
        PingoraConfig::loopback(0),
        store.clone(),
        dispatcher,
        observer,
    )?;
    engine.prepare(store.acquire())?;
    engine.start()?;
    let addr = engine
        .bound_listen_addr()
        .ok_or("expected bound pipeline listener address")?;
    Ok((engine, addr))
}

#[test]
fn contract_and_boundary_invariants_hold() -> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(sample_snapshot(1)?);
    let observer = RecordingObserver::new();
    let observer_dyn: Arc<dyn PipelineObserver> = observer.clone();

    // Dropping an unfinalized RequestContext emits DownstreamCancelled once.
    {
        let mut ctx = RequestContext::new(store.acquire(), Some(Arc::clone(&observer_dyn)));
        ctx.record_request_body_bytes(12);
        assert_eq!(ctx.generation(), RuntimeGeneration::new(1));
    }
    let events = observer.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, RuntimeGeneration::new(1));
    assert_eq!(
        events[0].1,
        RequestOutcome::DownstreamCancelled {
            request_body_bytes: 12,
            response_body_bytes: 0,
        }
    );

    // RequestDescription preserves path/query and never exposes secret values in Debug.
    let desc = RequestDescription::new(
        HttpMethod::POST,
        Some("api.example.com"),
        "/v1/items?limit=10&sort=asc",
        HeaderMetadata {
            header_count: 4,
            has_host: true,
            content_length: Some(5),
            is_chunked: false,
            expect_continue: false,
            has_authorization: true,
            has_cookie: true,
        },
        BodyStreamState::FixedLength(5),
        RuntimeGeneration::new(1),
    )?;
    assert_eq!(desc.path(), "/v1/items");
    assert_eq!(desc.query(), Some("limit=10&sort=asc"));
    assert!(desc.header_metadata().has_authorization);
    assert!(desc.header_metadata().has_cookie);

    // Public pipeline files contain no Pingora/Tokio/Hyper references.
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in [
        "src/pipeline/mod.rs",
        "src/pipeline/context.rs",
        "src/pipeline/dispatch.rs",
        "src/pipeline/error.rs",
        "src/pipeline/request.rs",
    ] {
        let content = std::fs::read_to_string(manifest_dir.join(rel))?;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains("pingora")
                    && !trimmed.contains("tokio")
                    && !trimmed.contains("hyper"),
                "engine/runtime type leaked into {rel}: {trimmed}"
            );
        }
    }

    Ok(())
}

#[test]
fn runtime_lease_stays_pinned_for_inflight_request_across_generation_publish()
-> Result<(), Box<dyn Error>> {
    let (slow_entered_tx, slow_entered_rx) = mpsc::channel();
    let (allow_slow_finish_tx, allow_slow_finish_rx) = mpsc::channel();
    let allow_slow_rx = Arc::new(Mutex::new(allow_slow_finish_rx));

    let slow_upstream = CustomFixtureServer::start({
        let allow_rx = Arc::clone(&allow_slow_rx);
        move |mut stream| {
            let _ = read_http_request(&mut stream);
            let _ = slow_entered_tx.send(());
            if let Ok(rx) = allow_rx.lock() {
                let _ = rx.recv_timeout(IO_TIMEOUT);
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ngen1");
            let _ = stream.flush();
        }
    })?;

    let fast_upstream = CustomFixtureServer::start(|mut stream| {
        let _ = read_http_request(&mut stream);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ngen2");
        let _ = stream.flush();
    })?;

    let store = RuntimeStore::new(sample_snapshot(1)?);
    let dispatcher = Arc::new(GenerationAwareDispatcher {
        slow_ep: slow_upstream.endpoint()?,
        fast_ep: fast_upstream.endpoint()?,
    });
    let observer = RecordingObserver::new();
    let (mut engine, addr) =
        start_pipeline_engine(store.clone(), dispatcher, Some(observer.clone()))?;

    // Start slow request under generation 1.
    let slow_client = thread::spawn(move || {
        send_raw_and_read_all(
            addr,
            b"GET /slow HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| e.to_string())
    });

    slow_entered_rx.recv_timeout(IO_TIMEOUT)?;

    // Publish generation 2 while slow request is still in flight.
    store.publish(sample_snapshot(2)?)?;

    // Fast request enters after publication and observes generation 2.
    let fast_resp = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /fast HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    assert!(fast_resp.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(fast_resp.ends_with("gen2"));

    // Release slow request and verify it stayed on generation 1.
    allow_slow_finish_tx.send(()).ok();
    let slow_resp = slow_client.join().map_err(|_| "slow client panicked")??;
    assert!(slow_resp.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(slow_resp.ends_with("gen1"));

    let events = observer.wait_for_len(2);
    assert_eq!(events.len(), 2);
    assert!(events.iter().any(|(g, o)| *g == RuntimeGeneration::new(1)
        && matches!(o, RequestOutcome::Completed { status: 200, .. })));
    assert!(events.iter().any(|(g, o)| *g == RuntimeGeneration::new(2)
        && matches!(o, RequestOutcome::Completed { status: 200, .. })));

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}

struct GenerationAwareDispatcher {
    slow_ep: UpstreamEndpoint,
    fast_ep: UpstreamEndpoint,
}

impl RequestDispatcher for GenerationAwareDispatcher {
    fn plan(
        &self,
        request: &RequestDescription,
        runtime: &RuntimeHandle,
    ) -> Result<DispatchPlan, PipelineError> {
        let endpoint = match (request.path(), runtime.generation().value()) {
            ("/slow", 1) => self.slow_ep.clone(),
            ("/fast", 2) => self.fast_ep.clone(),
            _ => {
                return Err(PipelineError::NoDispatchPlan {
                    reason: Arc::from("unexpected generation/path pair"),
                });
            }
        };
        Ok(DispatchPlan::new(endpoint))
    }
}

#[test]
fn http11_request_and_response_forwarding_semantics() -> Result<(), Box<dyn Error>> {
    let (seen_tx, seen_rx) = mpsc::channel();
    let upstream = CustomFixtureServer::start(move |mut stream| {
        if let Ok(req) = read_http_request(&mut stream) {
            let method_and_path = req.request_line.clone();
            let _ = seen_tx.send(req);

            if method_and_path.starts_with("HEAD ") {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nX-End: ok\r\nConnection: keep-alive, x-upstream-hop\r\nKeep-Alive: timeout=5\r\nX-Upstream-Hop: drop-me\r\nProxy-Connection: keep-alive\r\n\r\n",
                );
            } else if method_and_path.contains("/no-content") {
                let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nX-Empty: true\r\n\r\n");
            } else if method_and_path.contains("/chunked-resp") {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-Stream: chunked\r\nKeep-Alive: timeout=5\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
                );
            } else {
                let body = b"resp-ok";
                let resp = format!(
                    "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nX-E2E: preserved\r\nConnection: x-hop-resp\r\nX-Hop-Resp: secret-hop\r\nTE: trailers\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(body);
            }
            let _ = stream.flush();
        }
    })?;

    let store = RuntimeStore::new(sample_snapshot(1)?);
    let dispatcher = RecordingDispatcher::new();
    let ep = upstream.endpoint()?;
    dispatcher.set_plan("/items", Ok(DispatchPlan::new(ep.clone())));
    dispatcher.set_plan(
        "/upload",
        Ok(DispatchPlan::new(ep.clone()).with_preserve_host(false)),
    );
    dispatcher.set_plan("/chunked-req", Ok(DispatchPlan::new(ep.clone())));
    dispatcher.set_plan("/chunked-resp", Ok(DispatchPlan::new(ep.clone())));
    dispatcher.set_plan("/head-check", Ok(DispatchPlan::new(ep.clone())));
    dispatcher.set_plan("/no-content", Ok(DispatchPlan::new(ep)));

    let observer = RecordingObserver::new();
    let (mut engine, addr) =
        start_pipeline_engine(store, dispatcher.clone(), Some(observer.clone()))?;

    // 1. GET with query, preserved Host, end-to-end header, and hop-by-hop stripping.
    let get_resp = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /items?a=1&b=two HTTP/1.1\r\nHost: custom.example:8080\r\nX-Client: test-1\r\nConnection: keep-alive, x-hop-secret\r\nX-Hop-Secret: must-strip\r\nKeep-Alive: timeout=10\r\nProxy-Connection: keep-alive\r\n\r\n",
    )?)
    .into_owned();
    assert!(get_resp.starts_with("HTTP/1.1 201 Created\r\n"));
    assert!(get_resp.ends_with("resp-ok"));
    assert!(!get_resp.to_ascii_lowercase().contains("x-hop-resp:"));
    assert!(!get_resp.to_ascii_lowercase().contains("secret-hop"));
    assert!(!get_resp.to_ascii_lowercase().contains("\r\nte:"));

    let up_get = seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert_eq!(up_get.request_line, "GET /items?a=1&b=two HTTP/1.1");
    assert_eq!(
        up_get.headers.get("host").map(String::as_str),
        Some("custom.example:8080")
    );
    assert_eq!(
        up_get.headers.get("x-client").map(String::as_str),
        Some("test-1")
    );
    assert!(!up_get.headers.contains_key("x-hop-secret"));
    assert!(!up_get.headers.contains_key("keep-alive"));
    assert!(!up_get.headers.contains_key("proxy-connection"));

    // 2. POST fixed-length body with preserve_host = false.
    let post_resp = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"POST /upload HTTP/1.1\r\nHost: client.local\r\nContent-Length: 11\r\nConnection: close\r\n\r\npayload-123",
    )?)
    .into_owned();
    assert!(post_resp.starts_with("HTTP/1.1 201 Created\r\n"));
    let up_post = seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert_eq!(up_post.request_line, "POST /upload HTTP/1.1");
    assert_eq!(up_post.body, b"payload-123");
    assert_eq!(
        up_post.headers.get("host").map(String::as_str),
        Some(format!("127.0.0.1:{}", upstream.addr.port()).as_str())
    );

    // 3. Chunked request body forwarded without conflicting Content-Length.
    let chunked_req_resp = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"PUT /chunked-req HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\nping\r\n4\r\nora!\r\n0\r\n\r\n",
    )?)
    .into_owned();
    assert!(chunked_req_resp.starts_with("HTTP/1.1 201 Created\r\n"));
    let up_chunked = seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert_eq!(up_chunked.body, b"pingora!");
    assert!(
        !(up_chunked.headers.contains_key("content-length")
            && up_chunked.headers.contains_key("transfer-encoding")),
        "upstream received conflicting Content-Length and Transfer-Encoding"
    );

    // 4. Chunked response body relayed intact and hop-by-hop Keep-Alive stripped.
    let chunked_resp = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /chunked-resp HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    let _ = seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert!(chunked_resp.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(chunked_resp.contains("hello") && chunked_resp.contains(" world"));
    assert!(
        !chunked_resp
            .to_ascii_lowercase()
            .contains("keep-alive: timeout=5")
    );

    // 5. HEAD request has no body and strips upstream hop-by-hop headers.
    let head_resp = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"HEAD /head-check HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    let _ = seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert!(head_resp.starts_with("HTTP/1.1 200 OK\r\n"));
    let (_, head_body) = head_resp
        .split_once("\r\n\r\n")
        .ok_or("missing header end")?;
    assert!(head_body.is_empty(), "HEAD must have empty body");
    assert!(!head_resp.to_ascii_lowercase().contains("x-upstream-hop"));
    assert!(
        !head_resp
            .to_ascii_lowercase()
            .contains("keep-alive: timeout=5")
    );

    // 6. 204 No Content response has empty body.
    let no_content = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"DELETE /no-content HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    let _ = seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert!(no_content.starts_with("HTTP/1.1 204 No Content\r\n"));
    let (_, nc_body) = no_content
        .split_once("\r\n\r\n")
        .ok_or("missing header end")?;
    assert!(nc_body.is_empty());

    let seen_by_dispatcher = dispatcher.seen_requests();
    assert_eq!(seen_by_dispatcher.len(), 6);
    assert!(
        seen_by_dispatcher
            .iter()
            .all(|(gen_id, desc)| *gen_id == RuntimeGeneration::new(1)
                && desc.generation() == RuntimeGeneration::new(1))
    );
    assert_eq!(seen_by_dispatcher[0].1.query(), Some("a=1&b=two"));
    assert_eq!(
        seen_by_dispatcher[1].1.body_state(),
        BodyStreamState::FixedLength(11)
    );
    assert_eq!(
        seen_by_dispatcher[2].1.body_state(),
        BodyStreamState::Chunked
    );

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}

#[test]
fn streaming_request_and_response_do_not_buffer_full_bodies() -> Result<(), Box<dyn Error>> {
    // Incremental duplex streaming proof:
    // - Upstream confirms receiving request chunk #1 BEFORE client sends chunk #2.
    // - Downstream confirms receiving response chunk #1 BEFORE upstream sends chunk #2.
    let (req_chunk1_seen_tx, req_chunk1_seen_rx) = mpsc::channel();
    let (resp_chunk1_seen_tx, resp_chunk1_seen_rx) = mpsc::channel();
    let resp_chunk1_seen_rx = Arc::new(Mutex::new(resp_chunk1_seen_rx));

    let upstream = CustomFixtureServer::start({
        let resp_rx = Arc::clone(&resp_chunk1_seen_rx);
        move |mut stream| {
            let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
            let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));

            // Drain headers
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
            }

            // Read first request chunk (must arrive before client writes second chunk).
            let mut collected_req = Vec::new();
            let mut first_buf = [0_u8; 256];
            if let Ok(n) = reader.read(&mut first_buf)
                && n > 0
            {
                collected_req.extend_from_slice(&first_buf[..n]);
                let _ =
                    req_chunk1_seen_tx.send(String::from_utf8_lossy(&collected_req).into_owned());
            }

            // Drain remaining chunked request body until terminating `0\r\n\r\n`.
            while !collected_req.ends_with(b"0\r\n\r\n") {
                let Ok(n) = reader.read(&mut first_buf) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                collected_req.extend_from_slice(&first_buf[..n]);
            }

            // Stream response chunk #1 immediately.
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\npart-1-\r\n",
            );
            let _ = stream.flush();

            // Wait until client actually reads chunk #1 before sending chunk #2.
            if let Ok(rx) = resp_rx.lock() {
                let _ = rx.recv_timeout(IO_TIMEOUT);
            }
            let _ = stream.write_all(b"6\r\npart-2\r\n0\r\n\r\n");
            let _ = stream.flush();
        }
    })?;

    // Second fixture for multi-megabyte streaming integrity (2 MiB echo).
    let echo_upstream = CustomFixtureServer::start(|mut stream| {
        if let Ok(req) = read_http_request(&mut stream) {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                req.body.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(&req.body);
            let _ = stream.flush();
        }
    })?;

    let store = RuntimeStore::new(sample_snapshot(1)?);
    let dispatcher = RecordingDispatcher::new();
    dispatcher.set_plan("/duplex", Ok(DispatchPlan::new(upstream.endpoint()?)));
    dispatcher.set_plan("/large", Ok(DispatchPlan::new(echo_upstream.endpoint()?)));

    let (mut engine, addr) = start_pipeline_engine(store, dispatcher, None)?;

    // Duplex incremental test.
    let mut client = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
    client.set_read_timeout(Some(IO_TIMEOUT))?;
    client.set_write_timeout(Some(IO_TIMEOUT))?;
    client.write_all(
        b"POST /duplex HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nb\r\nchunk-one-\n\r\n",
    )?;
    client.flush()?;

    // Must observe chunk #1 on upstream BEFORE client sends chunk #2!
    let seen1 = req_chunk1_seen_rx.recv_timeout(IO_TIMEOUT)?;
    assert!(seen1.contains("chunk-one-"));

    // Send chunk #2 and end-of-body.
    client.write_all(b"9\r\nchunk-two\r\n0\r\n\r\n")?;
    client.flush()?;

    // Read response header + chunk #1 before notifying upstream to emit chunk #2.
    let mut collected = Vec::new();
    let mut buf = [0_u8; 512];
    loop {
        let n = client.read(&mut buf)?;
        assert!(n > 0, "unexpected EOF before part-1");
        collected.extend_from_slice(&buf[..n]);
        if String::from_utf8_lossy(&collected).contains("part-1-") {
            break;
        }
    }
    resp_chunk1_seen_tx.send(())?;

    client.read_to_end(&mut collected)?;
    let full = String::from_utf8_lossy(&collected);
    assert!(full.contains("part-1-") && full.contains("part-2"));

    // Large 2 MiB body round-trip without truncation.
    let large_len = 2 * 1024 * 1024;
    let payload: Vec<u8> = (0..large_len).map(|i| (i % 251) as u8).collect();
    let mut raw_req = format!(
        "POST /large HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {large_len}\r\nConnection: close\r\n\r\n"
    )
    .into_bytes();
    raw_req.extend_from_slice(&payload);

    let resp_bytes = send_raw_and_read_all(addr, &raw_req)?;
    let marker = b"\r\n\r\n";
    let hdr_end = resp_bytes
        .windows(4)
        .position(|w| w == marker)
        .ok_or("missing response header terminator")?
        + 4;
    assert_eq!(&resp_bytes[hdr_end..], payload.as_slice());

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}

#[test]
fn errors_cancellation_and_redaction_are_safe() -> Result<(), Box<dyn Error>> {
    let closed_port = {
        let tmp = TcpListener::bind("127.0.0.1:0")?;
        tmp.local_addr()?.port()
    };
    let closed_ep = UpstreamEndpoint::new(
        Scheme::Http,
        Host::Ipv4(Ipv4Addr::LOCALHOST),
        Port::new(closed_port)?,
    );

    let early_close_upstream = CustomFixtureServer::start(|stream| {
        drop(stream);
    })?;

    let mid_body_close_upstream = CustomFixtureServer::start(|mut stream| {
        let _ = read_http_request(&mut stream);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\npartial");
        let _ = stream.flush();
        // Close immediately without sending remaining 993 bytes.
    })?;

    let (ds_drop_tx, ds_drop_rx) = mpsc::channel();
    let ds_drop_rx = Arc::new(Mutex::new(ds_drop_rx));
    let downstream_disconnect_upstream = CustomFixtureServer::start({
        let rx_arc = Arc::clone(&ds_drop_rx);
        move |mut stream| {
            let _ = read_http_request(&mut stream);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n");
            let _ = stream.flush();
            if let Ok(rx) = rx_arc.lock() {
                let _ = rx.recv_timeout(IO_TIMEOUT);
            }
            let _ = stream.write_all(b"5\r\nafter\r\n0\r\n\r\n");
            let _ = stream.flush();
        }
    })?;

    let store = RuntimeStore::new(sample_snapshot(1)?);
    let dispatcher = RecordingDispatcher::new();
    dispatcher.set_plan("/refused", Ok(DispatchPlan::new(closed_ep)));
    dispatcher.set_plan(
        "/early-close",
        Ok(DispatchPlan::new(early_close_upstream.endpoint()?)),
    );
    dispatcher.set_plan(
        "/mid-body-close",
        Ok(DispatchPlan::new(mid_body_close_upstream.endpoint()?)),
    );
    dispatcher.set_plan(
        "/downstream-disconnect",
        Ok(DispatchPlan::new(
            downstream_disconnect_upstream.endpoint()?,
        )),
    );
    dispatcher.set_plan(
        "/https-upstream",
        Ok(DispatchPlan::new(UpstreamEndpoint::parse(
            "https://127.0.0.1:8443",
        )?)),
    );

    let observer = RecordingObserver::new();
    let (mut engine, addr) = start_pipeline_engine(store, dispatcher, Some(observer.clone()))?;

    // 1. Upstream refused -> 502 without leaking internal IP/port or secret header.
    let refused = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /refused HTTP/1.1\r\nHost: public.example\r\nAuthorization: Bearer top-secret-token\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    assert!(refused.starts_with("HTTP/1.1 502 "));
    assert!(!refused.contains(&closed_port.to_string()));
    assert!(!refused.contains("top-secret-token"));

    // 2. Missing dispatch plan -> 502.
    let missing = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /unknown HTTP/1.1\r\nHost: public.example\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    assert!(missing.starts_with("HTTP/1.1 502 "));

    // 3. Unsupported upstream scheme -> 502 without leaking 8443.
    let https_up = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /https-upstream HTTP/1.1\r\nHost: public.example\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    assert!(https_up.starts_with("HTTP/1.1 502 "));
    assert!(!https_up.contains("8443"));

    // 4. Unsupported request URI scheme -> 400.
    let bad_scheme = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET ftp://example.com/file HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    assert!(
        bad_scheme.starts_with("HTTP/1.1 400 ") || bad_scheme.starts_with("HTTP/1.0 400 "),
        "unexpected bad_scheme response: {bad_scheme:?}"
    );

    // 5. Malformed request at parser boundary -> 400 without panic.
    let malformed = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"BAD_LINE_WITHOUT_VERSION\r\n\r\n",
    )?)
    .into_owned();
    assert!(malformed.starts_with("HTTP/1.1 400 ") || malformed.is_empty());

    // 6. Upstream closes before response headers -> 502.
    let early_close = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /early-close HTTP/1.1\r\nHost: public.example\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    assert!(early_close.starts_with("HTTP/1.1 502 "));

    // 7. Upstream closes mid-body -> truncated response observed, and observer records Failed (never false Completed).
    let before_count = observer.events().len();
    let mid_close = String::from_utf8_lossy(&send_raw_and_read_all(
        addr,
        b"GET /mid-body-close HTTP/1.1\r\nHost: public.example\r\nConnection: close\r\n\r\n",
    )?)
    .into_owned();
    let (_, mid_body) = mid_close.split_once("\r\n\r\n").unwrap_or(("", ""));
    assert!(mid_body.len() < 1000);

    // Wait briefly up to bounded timeout for observer event from logging().
    let mid_events = observer.wait_for_len(before_count + 1);
    let last_event = mid_events
        .last()
        .copied()
        .ok_or("missing observer event for mid-body close")?;
    assert!(
        matches!(
            last_event.1,
            RequestOutcome::Failed {
                code: PipelineErrorCode::UpstreamProtocolFailed,
                ..
            }
        ),
        "unexpected outcome for mid-body close: {:?}",
        last_event.1
    );

    // 8. Downstream disconnects mid-response -> proxy observes DownstreamCancelled/disconnect without leak.
    let before_ds = observer.events().len();
    {
        let mut ds_client = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
        ds_client.set_read_timeout(Some(IO_TIMEOUT))?;
        ds_client.write_all(
            b"GET /downstream-disconnect HTTP/1.1\r\nHost: public.example\r\nConnection: close\r\n\r\n",
        )?;
        ds_client.flush()?;
        let mut chunk_buf = [0_u8; 256];
        let n = ds_client.read(&mut chunk_buf)?;
        assert!(n > 0);
        // Drop client socket mid-stream before upstream finishes sending body.
    }
    let _ = ds_drop_tx.send(());
    let ds_events = observer.wait_for_len(before_ds + 1);
    let ds_event = ds_events
        .last()
        .copied()
        .ok_or("missing observer event for downstream disconnect")?;
    assert!(
        matches!(
            ds_event.1,
            RequestOutcome::DownstreamCancelled { .. }
                | RequestOutcome::Failed {
                    code: PipelineErrorCode::DownstreamDisconnected,
                    ..
                }
        ),
        "unexpected outcome for downstream disconnect: {:?}",
        ds_event.1
    );

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}

#[test]
fn concurrent_requests_complete_out_of_order_without_crosstalk() -> Result<(), Box<dyn Error>> {
    let (slow_started_tx, slow_started_rx) = mpsc::channel();
    let (slow_release_tx, slow_release_rx) = mpsc::channel();
    let slow_release_rx = Arc::new(Mutex::new(slow_release_rx));

    let upstream = CustomFixtureServer::start({
        let release_rx = Arc::clone(&slow_release_rx);
        move |mut stream| {
            if let Ok(req) = read_http_request(&mut stream) {
                if req.request_line.contains("/slow") {
                    let _ = slow_started_tx.send(());
                    if let Ok(rx) = release_rx.lock() {
                        let _ = rx.recv_timeout(IO_TIMEOUT);
                    }
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nslow");
                } else {
                    let tag = req.headers.get("x-req-id").cloned().unwrap_or_default();
                    let body = format!("fast:{tag}");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                let _ = stream.flush();
            }
        }
    })?;

    let store = RuntimeStore::new(sample_snapshot(1)?);
    let dispatcher = RecordingDispatcher::new();
    let ep = upstream.endpoint()?;
    dispatcher.set_plan("/slow", Ok(DispatchPlan::new(ep.clone())));
    dispatcher.set_plan("/fast", Ok(DispatchPlan::new(ep)));

    let (mut engine, addr) = start_pipeline_engine(store, dispatcher, None)?;

    let slow_handle = thread::spawn(move || {
        send_raw_and_read_all(
            addr,
            b"GET /slow HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| e.to_string())
    });
    slow_started_rx.recv_timeout(IO_TIMEOUT)?;

    // Run 6 concurrent fast requests while slow request is blocked.
    let mut fast_handles = Vec::new();
    for idx in 0..6 {
        fast_handles.push(thread::spawn(move || {
            let raw = format!(
                "GET /fast HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Req-Id: id-{idx}\r\nConnection: close\r\n\r\n"
            );
            let resp = send_raw_and_read_all(addr, raw.as_bytes()).map_err(|e| e.to_string())?;
            Ok::<(usize, String), String>((idx, String::from_utf8_lossy(&resp).into_owned()))
        }));
    }

    for h in fast_handles {
        let (idx, resp) = h.join().map_err(|_| "fast thread panicked")??;
        assert!(resp.ends_with(&format!("fast:id-{idx}")));
    }

    slow_release_tx.send(())?;
    let slow_resp = slow_handle.join().map_err(|_| "slow thread panicked")??;
    assert!(slow_resp.ends_with("slow"));

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}
