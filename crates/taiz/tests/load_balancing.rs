//! Comprehensive tests for WP-008 Load Balancing Engine (`load-balancing-v1`).

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use taiz::domain::{
    Backend, BackendId, DomainSnapshot, Host, HttpMethod, PathPrefix, Port, Route, RouteId,
    RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::engine::pingora::{PingoraConfig, PingoraEngine};
use taiz::engine::{EngineState, ProxyEngine};
use taiz::lb::{
    AlgorithmConfig, AlgorithmFactory, AlgorithmId, AlgorithmRegistry, AlgorithmRequirements,
    AlgorithmStatefulness, BackendWeight, CustomAlgorithmConfig, EligibilityFilter,
    EligibleCandidates, GenerationPolicy, LoadBalancer, LoadBalancerError, LoadBalancerErrorCode,
    LoadBalancingAlgorithm, RandomBalancer, RandomConfig, RandomSource, RequestKeyRequirement,
    RoundRobinBalancer, SeededRandomSource, SelectionInput, SystemRandomSource,
    WeightedRoundRobinBalancer, WeightedRoundRobinConfig,
};
use taiz::routing::{
    BackendCandidate, RoutedDispatcher, RoutingInput, SnapshotRouter, UpstreamCandidates,
    UpstreamRegistry,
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

fn candidates_for(
    group_name: &str,
    generation: u64,
    specs: &[(&str, u16)],
) -> Result<UpstreamCandidates, Box<dyn Error>> {
    let gid = UpstreamGroupId::new(group_name)?;
    let mut backends = Vec::with_capacity(specs.len());
    for (id, port) in specs {
        backends.push(Backend::new(BackendId::new(*id)?, endpoint(*port)?));
    }
    let group = UpstreamGroup::new(gid.clone(), backends)?;
    let route = Route::new(
        RouteId::new("route-0")?,
        None,
        PathPrefix::root(),
        [],
        gid.clone(),
    );
    let snap = DomainSnapshot::new(RuntimeGeneration::new(generation), [route], [group])?;
    let handle = RuntimeStore::new(snap).acquire();
    let router = SnapshotRouter::new();
    Ok(router.resolve_group(&gid, &handle)?)
}

struct SequenceRandomSource {
    values: Vec<u64>,
    pos: AtomicUsize,
}

impl SequenceRandomSource {
    fn new(values: Vec<u64>) -> Arc<Self> {
        Arc::new(Self {
            values,
            pos: AtomicUsize::new(0),
        })
    }
}

impl RandomSource for SequenceRandomSource {
    fn next_u64(&self) -> Result<u64, LoadBalancerError> {
        let idx = self.pos.fetch_add(1, Ordering::Relaxed);
        Ok(self.values[idx % self.values.len()])
    }
}

struct ExcludeBackendFilter {
    excluded: Vec<BackendId>,
}

impl EligibilityFilter for ExcludeBackendFilter {
    fn eligible_indices(
        &self,
        _group_id: &UpstreamGroupId,
        _generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        Ok(candidates
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| (!self.excluded.contains(c.id())).then_some(idx))
            .collect())
    }
}

struct BrokenOutOfBoundsFilter;

impl EligibilityFilter for BrokenOutOfBoundsFilter {
    fn eligible_indices(
        &self,
        _group_id: &UpstreamGroupId,
        _generation: RuntimeGeneration,
        candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        Ok(vec![candidates.len() + 5])
    }
}

struct BrokenDuplicateFilter;

impl EligibilityFilter for BrokenDuplicateFilter {
    fn eligible_indices(
        &self,
        _group_id: &UpstreamGroupId,
        _generation: RuntimeGeneration,
        _candidates: &[BackendCandidate],
    ) -> Result<Vec<usize>, LoadBalancerError> {
        Ok(vec![0, 0])
    }
}

struct KeyedHashStubAlgorithm {
    id: AlgorithmId,
}

impl LoadBalancingAlgorithm for KeyedHashStubAlgorithm {
    fn id(&self) -> &AlgorithmId {
        &self.id
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::Required,
        }
    }

    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        let key = input
            .request_key()
            .ok_or_else(|| LoadBalancerError::MissingRequestKey {
                algorithm_id: Arc::from(self.id.as_str()),
            })?;
        let idx = key.len() % eligible.len();
        eligible
            .get(idx)
            .cloned()
            .ok_or_else(|| LoadBalancerError::InternalFailure {
                reason: Arc::from("out of bounds"),
                source: None,
            })
    }
}

struct KeyedStubFactory {
    id: AlgorithmId,
}

impl AlgorithmFactory for KeyedStubFactory {
    fn id(&self) -> &AlgorithmId {
        &self.id
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::Required,
        }
    }

    fn create(
        &self,
        _group_id: UpstreamGroupId,
        _generation: RuntimeGeneration,
        _config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        Ok(Arc::new(KeyedHashStubAlgorithm {
            id: self.id.clone(),
        }))
    }
}

struct RogueAlgorithm {
    id: AlgorithmId,
    fake_candidate: BackendCandidate,
}

impl LoadBalancingAlgorithm for RogueAlgorithm {
    fn id(&self) -> &AlgorithmId {
        &self.id
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn select_from_eligible(
        &self,
        _input: &SelectionInput<'_>,
        _eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        Ok(self.fake_candidate.clone())
    }
}

struct RogueFactory {
    id: AlgorithmId,
    fake_candidate: BackendCandidate,
}

impl AlgorithmFactory for RogueFactory {
    fn id(&self) -> &AlgorithmId {
        &self.id
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn create(
        &self,
        _group_id: UpstreamGroupId,
        _generation: RuntimeGeneration,
        _config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        Ok(Arc::new(RogueAlgorithm {
            id: self.id.clone(),
            fake_candidate: self.fake_candidate.clone(),
        }))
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
            while !stop_flag.load(Ordering::Acquire) {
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
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(100));
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn read_http_head(stream: &mut TcpStream) -> String {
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

#[test]
fn shared_conformance_registry_and_config_validation() -> Result<(), Box<dyn Error>> {
    // Default registry includes all seven built-in algorithms in canonical order.
    let mut registry = AlgorithmRegistry::with_defaults();
    let registered = registry.registered_ids();
    let ids: Vec<&str> = registered.iter().map(AlgorithmId::as_str).collect();
    assert_eq!(
        ids,
        vec![
            "consistent-hash",
            "least-requests",
            "peak-ewma",
            "power-of-two-choices",
            "random",
            "round-robin",
            "weighted-round-robin",
        ]
    );
    assert!(registry.supports(&AlgorithmId::ROUND_ROBIN));
    assert!(registry.supports(&AlgorithmId::WEIGHTED_ROUND_ROBIN));
    assert!(registry.supports(&AlgorithmId::RANDOM));
    assert!(registry.supports(&AlgorithmId::LEAST_REQUESTS));
    assert!(registry.supports(&AlgorithmId::POWER_OF_TWO_CHOICES));
    assert!(registry.supports(&AlgorithmId::CONSISTENT_HASH));
    assert!(registry.supports(&AlgorithmId::PEAK_EWMA));

    // Invalid algorithm IDs fail validation.
    for bad in ["", "UpperCase", "-leading-dash", "bad space", "a/b"] {
        let err = AlgorithmId::new(bad)
            .err()
            .ok_or_else(|| format!("expected InvalidConfiguration for {bad:?}"))?;
        assert_eq!(err.code(), LoadBalancerErrorCode::InvalidConfiguration);
    }

    // Unknown algorithm rejected upfront.
    let unknown_cfg = AlgorithmConfig::Custom(CustomAlgorithmConfig::new(
        AlgorithmId::new("nonexistent-algo")?,
        BTreeMap::new(),
    ));
    let unknown_err = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &registry,
        [(UpstreamGroupId::new("g1")?, unknown_cfg)],
    )
    .err()
    .ok_or("expected UnknownAlgorithm")?;
    assert_eq!(unknown_err.code(), LoadBalancerErrorCode::UnknownAlgorithm);

    // Custom factory extensibility + RequestKeyRequirement::Required enforcement.
    let custom_id = AlgorithmId::new("custom-keyed")?;
    registry.register(Arc::new(KeyedStubFactory {
        id: custom_id.clone(),
    }))?;
    // Duplicate algorithm registration fails cleanly.
    let dup_err = registry
        .register(Arc::new(KeyedStubFactory {
            id: custom_id.clone(),
        }))
        .err()
        .ok_or("expected duplicate algorithm error")?;
    assert_eq!(dup_err.code(), LoadBalancerErrorCode::InvalidConfiguration);

    let policy = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &registry,
        [(
            UpstreamGroupId::new("g1")?,
            AlgorithmConfig::Custom(CustomAlgorithmConfig::new(
                custom_id.clone(),
                BTreeMap::new(),
            )),
        )],
    )?;
    let lb = LoadBalancer::new(policy);
    let cands = candidates_for("g1", 1, &[("b2", 9002), ("b1", 9001)])?;

    let missing_key = lb
        .select(&SelectionInput::new(&cands))
        .err()
        .ok_or("expected MissingRequestKey")?;
    assert_eq!(missing_key.code(), LoadBalancerErrorCode::MissingRequestKey);

    let with_key = lb.select(&SelectionInput::new(&cands).with_request_key("abcd"))?;
    assert_eq!(with_key.algorithm_id(), &custom_id);
    assert!(cands.candidates().contains(with_key.candidate()));

    // Rogue algorithm returning a backend outside eligible set is rejected with InternalFailure.
    let rogue_id = AlgorithmId::new("rogue-selector")?;
    let fake_backend = BackendCandidate::new(BackendId::new("excluded")?, endpoint(9999)?);
    registry.register(Arc::new(RogueFactory {
        id: rogue_id.clone(),
        fake_candidate: fake_backend,
    }))?;
    let rogue_lb = LoadBalancer::new(GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &registry,
        [(
            UpstreamGroupId::new("g1")?,
            AlgorithmConfig::Custom(CustomAlgorithmConfig::new(rogue_id, BTreeMap::new())),
        )],
    )?);
    let rogue_err = rogue_lb
        .select(&SelectionInput::new(&cands))
        .err()
        .ok_or("expected InternalFailure for rogue selection")?;
    assert_eq!(rogue_err.code(), LoadBalancerErrorCode::InternalFailure);

    Ok(())
}

#[test]
fn round_robin_determinism_duplicate_endpoints_and_subset_reset() -> Result<(), Box<dyn Error>> {
    // Distinct BackendIds sharing the same endpoint remain distinct candidates.
    let cands = candidates_for("g-rr", 1, &[("b3", 9001), ("b1", 9001), ("b2", 9002)])?;
    let rr = RoundRobinBalancer::new(UpstreamGroupId::new("g-rr")?, RuntimeGeneration::new(1));
    let input = SelectionInput::new(&cands);
    let all = EligibleCandidates::filter(&cands, &taiz::lb::AllEligibleFilter)?;

    let mut seen = Vec::new();
    for _ in 0..6 {
        let pick = rr.select_from_eligible(&input, &all)?;
        seen.push(pick.id().as_str().to_string());
    }
    assert_eq!(seen, vec!["b1", "b2", "b3", "b1", "b2", "b3"]);

    // Single candidate always selects that candidate.
    let single = candidates_for("g-single", 1, &[("only", 9100)])?;
    let rr_single =
        RoundRobinBalancer::new(UpstreamGroupId::new("g-single")?, RuntimeGeneration::new(1));
    let single_eligible = EligibleCandidates::filter(&single, &taiz::lb::AllEligibleFilter)?;
    for _ in 0..3 {
        assert_eq!(
            rr_single
                .select_from_eligible(&SelectionInput::new(&single), &single_eligible)?
                .id()
                .as_str(),
            "only"
        );
    }

    // Intra-generation eligible subset change (e.g. WP-009 marks b2 ineligible) resets cleanly to index 0.
    let subset_filter = ExcludeBackendFilter {
        excluded: vec![BackendId::new("b2")?],
    };
    let subset = EligibleCandidates::filter(&cands, &subset_filter)?;
    assert_eq!(
        rr.select_from_eligible(&input, &subset)?.id().as_str(),
        "b1"
    );
    assert_eq!(
        rr.select_from_eligible(&input, &subset)?.id().as_str(),
        "b3"
    );
    assert_eq!(
        rr.select_from_eligible(&input, &subset)?.id().as_str(),
        "b1"
    );

    // Different group IDs keep independent cursors through LoadBalancer.
    let reg = AlgorithmRegistry::with_defaults();
    let policy = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [
            (UpstreamGroupId::new("g-a")?, AlgorithmConfig::RoundRobin),
            (UpstreamGroupId::new("g-b")?, AlgorithmConfig::RoundRobin),
        ],
    )?;
    let lb = LoadBalancer::new(policy);
    let cands_a = candidates_for("g-a", 1, &[("a1", 8001), ("a2", 8002)])?;
    let cands_b = candidates_for("g-b", 1, &[("b1", 8101), ("b2", 8102)])?;

    assert_eq!(
        lb.select(&SelectionInput::new(&cands_a))?
            .backend_id()
            .as_str(),
        "a1"
    );
    assert_eq!(
        lb.select(&SelectionInput::new(&cands_a))?
            .backend_id()
            .as_str(),
        "a2"
    );
    // Advancing group A does not advance group B's cursor.
    assert_eq!(
        lb.select(&SelectionInput::new(&cands_b))?
            .backend_id()
            .as_str(),
        "b1"
    );

    Ok(())
}

#[test]
fn weighted_round_robin_smooth_ratios_validation_and_overflow() -> Result<(), Box<dyn Error>> {
    // Reject weight 0.
    let zero_err = BackendWeight::new(0)
        .err()
        .ok_or("expected InvalidWeight for 0")?;
    assert_eq!(zero_err.code(), LoadBalancerErrorCode::InvalidWeight);

    let pair_zero = WeightedRoundRobinConfig::try_from_pairs([(BackendId::new("b1")?, 0)])
        .err()
        .ok_or("expected InvalidWeight for 0 in config")?;
    assert_eq!(pair_zero.code(), LoadBalancerErrorCode::InvalidWeight);

    // Reject empty config without default weight.
    let empty_wrr = WeightedRoundRobinConfig::new(BTreeMap::new(), None)
        .err()
        .ok_or("expected InvalidConfiguration")?;
    assert_eq!(
        empty_wrr.code(),
        LoadBalancerErrorCode::InvalidConfiguration
    );

    // Reject weight-sum overflow above u32::MAX.
    let overflow_err = WeightedRoundRobinConfig::try_from_pairs([
        (BackendId::new("b1")?, u32::MAX),
        (BackendId::new("b2")?, 1),
    ])
    .err()
    .ok_or("expected InvalidWeight on u32::MAX sum overflow")?;
    assert_eq!(overflow_err.code(), LoadBalancerErrorCode::InvalidWeight);

    // Active candidate sum overflow when using default_weight across 2 candidates with u32::MAX.
    let huge_cfg = WeightedRoundRobinConfig::new(
        [(BackendId::new("b1")?, BackendWeight::new(u32::MAX)?)]
            .into_iter()
            .collect(),
        Some(BackendWeight::ONE),
    )?;
    let two_cands = candidates_for("g-wrr-ovf", 1, &[("b1", 9001), ("b2", 9002)])?;
    let active_ovf = huge_cfg
        .resolve_for_candidates(two_cands.candidates())
        .err()
        .ok_or("expected active candidate weight sum overflow")?;
    assert_eq!(active_ovf.code(), LoadBalancerErrorCode::InvalidWeight);

    // Exact Smooth WRR sequence for weights a=5, b=1, c=1 (`[a, a, b, a, c, a, a]`)
    // even when `b` and `c` share the exact same endpoint 127.0.0.1:9002.
    let wrr_cfg = WeightedRoundRobinConfig::try_from_pairs([
        (BackendId::new("a")?, 5),
        (BackendId::new("b")?, 1),
        (BackendId::new("c")?, 1),
    ])?;
    let cands = candidates_for("g-wrr", 1, &[("c", 9002), ("a", 9001), ("b", 9002)])?;
    let wrr = WeightedRoundRobinBalancer::new(
        UpstreamGroupId::new("g-wrr")?,
        RuntimeGeneration::new(1),
        wrr_cfg,
    );
    let all = EligibleCandidates::filter(&cands, &taiz::lb::AllEligibleFilter)?;
    let input = SelectionInput::new(&cands);

    let mut cycle = Vec::new();
    for _ in 0..7 {
        cycle.push(
            wrr.select_from_eligible(&input, &all)?
                .id()
                .as_str()
                .to_string(),
        );
    }
    assert_eq!(cycle, vec!["a", "a", "b", "a", "c", "a", "a"]);

    // Equal weights [3, 3, 3] behave smoothly like Round Robin: a, b, c.
    let equal_cfg = WeightedRoundRobinConfig::try_from_pairs([
        (BackendId::new("a")?, 3),
        (BackendId::new("b")?, 3),
        (BackendId::new("c")?, 3),
    ])?;
    let wrr_equal = WeightedRoundRobinBalancer::new(
        UpstreamGroupId::new("g-wrr")?,
        RuntimeGeneration::new(1),
        equal_cfg,
    );
    let mut equal_cycle = Vec::new();
    for _ in 0..6 {
        equal_cycle.push(
            wrr_equal
                .select_from_eligible(&input, &all)?
                .id()
                .as_str()
                .to_string(),
        );
    }
    assert_eq!(equal_cycle, vec!["a", "b", "c", "a", "b", "c"]);

    // Subset change resets weights cleanly without panicking or restoring excluded `b`.
    let exclude_b = ExcludeBackendFilter {
        excluded: vec![BackendId::new("b")?],
    };
    let sub = EligibleCandidates::filter(&cands, &exclude_b)?;
    let mut sub_seq = Vec::new();
    for _ in 0..6 {
        let picked = wrr.select_from_eligible(&input, &sub)?;
        assert_ne!(picked.id().as_str(), "b");
        sub_seq.push(picked.id().as_str().to_string());
    }
    // Weights a=5, c=1 over period 6: `[a, a, a, c, a, a]`.
    assert_eq!(sub_seq, vec!["a", "a", "a", "c", "a", "a"]);

    Ok(())
}

#[test]
fn random_deterministic_rejection_sampling_and_system_entropy() -> Result<(), Box<dyn Error>> {
    let cands = candidates_for("g-rand", 1, &[("b1", 9001), ("b2", 9002), ("b3", 9003)])?;
    let all = EligibleCandidates::filter(&cands, &taiz::lb::AllEligibleFilter)?;
    let input = SelectionInput::new(&cands);

    // Sequence includes `u64::MAX`, which rejection sampling skips for bound=3 without modulo bias.
    let seq_src = SequenceRandomSource::new(vec![u64::MAX, 2, 0, 1, 2]);
    let rand_seq = RandomBalancer::new(
        UpstreamGroupId::new("g-rand")?,
        RuntimeGeneration::new(1),
        seq_src,
    );
    let mut picks = Vec::new();
    for _ in 0..4 {
        picks.push(
            rand_seq
                .select_from_eligible(&input, &all)?
                .id()
                .as_str()
                .to_string(),
        );
    }
    assert_eq!(picks, vec!["b3", "b1", "b2", "b3"]);

    // Faulty source stuck on u64::MAX fails deterministically without hanging.
    let stuck_src = SequenceRandomSource::new(vec![u64::MAX]);
    let stuck = RandomBalancer::new(
        UpstreamGroupId::new("g-rand")?,
        RuntimeGeneration::new(1),
        stuck_src,
    );
    let stuck_err = stuck
        .select_from_eligible(&input, &all)
        .err()
        .ok_or("expected RandomSourceUnavailable for stuck source")?;
    assert_eq!(
        stuck_err.code(),
        LoadBalancerErrorCode::RandomSourceUnavailable
    );

    // Reproducible SeededRandomSource yields identical runs from the same seed.
    let r1 = RandomBalancer::from_config(
        UpstreamGroupId::new("g-rand")?,
        RuntimeGeneration::new(1),
        &RandomConfig::with_source(Arc::new(SeededRandomSource::new(42))),
    )?;
    let r2 = RandomBalancer::from_config(
        UpstreamGroupId::new("g-rand")?,
        RuntimeGeneration::new(1),
        &RandomConfig::with_source(Arc::new(SeededRandomSource::new(42))),
    )?;
    for _ in 0..10 {
        let a = r1.select_from_eligible(&input, &all)?;
        let b = r2.select_from_eligible(&input, &all)?;
        assert_eq!(a, b);
    }

    // Production OS entropy source succeeds on Linux `/dev/urandom` and fails cleanly on invalid path.
    let sys = RandomBalancer::from_config(
        UpstreamGroupId::new("g-rand")?,
        RuntimeGeneration::new(1),
        &RandomConfig::system(),
    )?;
    for _ in 0..10 {
        let picked = sys.select_from_eligible(&input, &all)?;
        assert!(cands.candidates().contains(&picked));
    }

    let missing_entropy = SystemRandomSource::try_from_entropy_path(std::path::Path::new(
        "/nonexistent/taiz-entropy",
    ))
    .err()
    .ok_or("expected RandomSourceUnavailable")?;
    assert_eq!(
        missing_entropy.code(),
        LoadBalancerErrorCode::RandomSourceUnavailable
    );

    Ok(())
}

#[test]
fn generation_isolation_retirement_and_concurrent_groups() -> Result<(), Box<dyn Error>> {
    let reg = AlgorithmRegistry::with_defaults();

    // Generation 1: g-a uses WRR (a=3, b=1), g-b uses RoundRobin.
    let policy_g1 = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [
            (
                UpstreamGroupId::new("g-a")?,
                AlgorithmConfig::WeightedRoundRobin(WeightedRoundRobinConfig::try_from_pairs([
                    (BackendId::new("a1")?, 3),
                    (BackendId::new("a2")?, 1),
                ])?),
            ),
            (UpstreamGroupId::new("g-b")?, AlgorithmConfig::RoundRobin),
        ],
    )?;

    let lb = Arc::new(LoadBalancer::new(policy_g1));
    let cands_a_g1 = candidates_for("g-a", 1, &[("a1", 8001), ("a2", 8002)])?;
    let cands_b_g1 = candidates_for("g-b", 1, &[("b1", 8101), ("b2", 8102)])?;

    // Start advancing g-a on generation 1.
    assert_eq!(
        lb.select(&SelectionInput::new(&cands_a_g1))?
            .backend_id()
            .as_str(),
        "a1"
    );

    // Publish generation 2 where g-a switches to RoundRobin and g-b switches to SeededRandom.
    let policy_g2 = GenerationPolicy::try_new(
        RuntimeGeneration::new(2),
        &reg,
        [
            (UpstreamGroupId::new("g-a")?, AlgorithmConfig::RoundRobin),
            (
                UpstreamGroupId::new("g-b")?,
                AlgorithmConfig::Random(RandomConfig::with_source(Arc::new(
                    SeededRandomSource::new(7),
                ))),
            ),
        ],
    )?;
    lb.publish_policy(policy_g2)?;
    assert_eq!(lb.active_generation(), RuntimeGeneration::new(2));

    // Reject stale/non-newer policy publication cleanly.
    let stale_policy = GenerationPolicy::try_new(
        RuntimeGeneration::new(2),
        &reg,
        [(UpstreamGroupId::new("g-a")?, AlgorithmConfig::RoundRobin)],
    )?;
    let stale_err = lb
        .publish_policy(stale_policy)
        .err()
        .ok_or("expected IncompatibleState for stale generation")?;
    assert_eq!(stale_err.code(), LoadBalancerErrorCode::IncompatibleState);

    // In-flight request pinned to generation 1 still uses gen-1 WRR (`weighted-round-robin`)!
    let inflight_g1 = lb.select(&SelectionInput::new(&cands_a_g1))?;
    assert_eq!(inflight_g1.generation(), RuntimeGeneration::new(1));
    assert_eq!(
        inflight_g1.algorithm_id(),
        &AlgorithmId::WEIGHTED_ROUND_ROBIN
    );

    // New generation 2 request uses fresh gen-2 RoundRobin starting at index 0 (`a1` -> `a2`).
    let cands_a_g2 = candidates_for("g-a", 2, &[("a1", 9001), ("a2", 9002)])?;
    let req_g2 = lb.select(&SelectionInput::new(&cands_a_g2))?;
    assert_eq!(req_g2.generation(), RuntimeGeneration::new(2));
    assert_eq!(req_g2.algorithm_id(), &AlgorithmId::ROUND_ROBIN);
    assert_eq!(req_g2.backend_id().as_str(), "a1");

    // Retiring active generation 2 fails cleanly.
    let active_retire = lb
        .retire_generation(RuntimeGeneration::new(2))
        .err()
        .ok_or("expected error retiring active generation")?;
    assert_eq!(
        active_retire.code(),
        LoadBalancerErrorCode::IncompatibleState
    );

    // Retiring generation 1 works and subsequent gen-1 calls fail cleanly with IncompatibleState.
    assert!(lb.retire_generation(RuntimeGeneration::new(1))?);
    let retired_err = lb
        .select(&SelectionInput::new(&cands_b_g1))
        .err()
        .ok_or("expected IncompatibleState after retirement")?;
    assert_eq!(retired_err.code(), LoadBalancerErrorCode::IncompatibleState);

    // Unknown upstream group yields typed UnknownUpstreamGroup.
    let cands_unknown = candidates_for("g-missing", 2, &[("x1", 9999)])?;
    let unknown_group = lb
        .select(&SelectionInput::new(&cands_unknown))
        .err()
        .ok_or("expected UnknownUpstreamGroup")?;
    assert_eq!(
        unknown_group.code(),
        LoadBalancerErrorCode::UnknownUpstreamGroup
    );

    // Concurrent multi-group multi-thread stress across g-a and g-b.
    let cands_b_g2 = Arc::new(candidates_for(
        "g-b",
        2,
        &[("b1", 9101), ("b2", 9102), ("b3", 9103)],
    )?);
    let cands_a_g2 = Arc::new(cands_a_g2);
    let mut joins = Vec::new();
    for worker in 0..8 {
        let lb_ref = Arc::clone(&lb);
        let ca = Arc::clone(&cands_a_g2);
        let cb = Arc::clone(&cands_b_g2);
        joins.push(thread::spawn(move || -> Result<(), String> {
            for i in 0..500 {
                let target = if (worker + i) % 2 == 0 { &ca } else { &cb };
                let out = lb_ref
                    .select(&SelectionInput::new(target))
                    .map_err(|e| e.to_string())?;
                if !target.candidates().contains(out.candidate()) {
                    return Err("selected backend outside candidate set".to_string());
                }
            }
            Ok(())
        }));
    }
    for j in joins {
        j.join().map_err(|_| "concurrent worker panicked")??;
    }

    Ok(())
}

#[test]
fn wp009_eligibility_seam_boundaries_and_live_e2e_pingora() -> Result<(), Box<dyn Error>> {
    // 1. Verify zero Pingora / Hyper / Tokio / taiz_resilience / unsafe / unwrap / expect in `crates/taiz-lb/src/`.
    let lb_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../taiz-lb/src");
    let mut dirs = vec![lb_root];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                let content = fs::read_to_string(&path)?;
                let prod_slice = content.split("#[cfg(test)]").next().unwrap_or(&content);
                for forbidden in [
                    "pingora",
                    "tokio",
                    "hyper",
                    "taiz_resilience",
                    "unsafe",
                    ".unwrap(",
                    ".expect(",
                ] {
                    assert!(
                        !prod_slice.contains(forbidden),
                        "forbidden token {forbidden:?} found in {}",
                        path.display()
                    );
                }
            }
        }
    }

    // 2. WP-009 filtering all candidates out returns NoEligibleCandidates without restoring any backend.
    let reg = AlgorithmRegistry::with_defaults();
    let policy_all_down = GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [(UpstreamGroupId::new("g1")?, AlgorithmConfig::RoundRobin)],
    )?;
    let all_down_filter = Arc::new(ExcludeBackendFilter {
        excluded: vec![BackendId::new("b1")?, BackendId::new("b2")?],
    });
    let lb_all_down = LoadBalancer::with_eligibility_filter(policy_all_down, all_down_filter);
    let cands = candidates_for("g1", 1, &[("b1", 9001), ("b2", 9002)])?;
    let empty_err = lb_all_down
        .select(&SelectionInput::new(&cands))
        .err()
        .ok_or("expected NoEligibleCandidates")?;
    assert_eq!(
        empty_err.code(),
        LoadBalancerErrorCode::NoEligibleCandidates
    );

    // Invalid WP-009 filter responses fail safely with InternalFailure.
    let lb_oob = LoadBalancer::with_eligibility_filter(
        GenerationPolicy::try_new(
            RuntimeGeneration::new(1),
            &reg,
            [(UpstreamGroupId::new("g1")?, AlgorithmConfig::RoundRobin)],
        )?,
        Arc::new(BrokenOutOfBoundsFilter),
    );
    assert_eq!(
        lb_oob
            .select(&SelectionInput::new(&cands))
            .err()
            .ok_or("expected oob InternalFailure")?
            .code(),
        LoadBalancerErrorCode::InternalFailure
    );

    let lb_dup = LoadBalancer::with_eligibility_filter(
        GenerationPolicy::try_new(
            RuntimeGeneration::new(1),
            &reg,
            [(UpstreamGroupId::new("g1")?, AlgorithmConfig::RoundRobin)],
        )?,
        Arc::new(BrokenDuplicateFilter),
    );
    assert_eq!(
        lb_dup
            .select(&SelectionInput::new(&cands))
            .err()
            .ok_or("expected dup InternalFailure")?
            .code(),
        LoadBalancerErrorCode::InternalFailure
    );

    // 3. WP-007 -> WP-008 integration with DNS hostname (zero DNS lookup occurred).
    let dns_group_id = UpstreamGroupId::new("dns-group")?;
    let dns_group = UpstreamGroup::new(
        dns_group_id.clone(),
        [
            Backend::new(
                BackendId::new("b-dns-2")?,
                UpstreamEndpoint::parse("http://two.nonexistent.invalid:8080")?,
            ),
            Backend::new(
                BackendId::new("b-dns-1")?,
                UpstreamEndpoint::parse("http://one.nonexistent.invalid:8080")?,
            ),
        ],
    )?;
    let dns_route = Route::new(
        RouteId::new("dns-route")?,
        Some(Host::parse("gw.nonexistent.invalid")?),
        PathPrefix::new("/svc")?,
        [HttpMethod::GET],
        dns_group_id.clone(),
    );
    let dns_snap = DomainSnapshot::new(RuntimeGeneration::new(1), [dns_route], [dns_group])?;
    let dns_handle = RuntimeStore::new(dns_snap).acquire();
    let router = SnapshotRouter::new();
    let resolved = router
        .resolve(&RoutingInput::new(
            HttpMethod::GET,
            Some("gw.nonexistent.invalid"),
            "/svc/check",
            dns_handle,
        )?)?
        .ok_or("expected route match")?;
    let dns_lb = LoadBalancer::new(GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [(dns_group_id, AlgorithmConfig::RoundRobin)],
    )?);
    let sel_1 = dns_lb.select(&SelectionInput::new(resolved.candidates()))?;
    assert_eq!(sel_1.backend_id().as_str(), "b-dns-1");

    // 4. End-to-end live HTTP/1.1: Client -> PingoraEngine -> RoutedDispatcher<LoadBalancer>
    // -> two real loopback upstream servers observing exact 2:1 Smooth WRR distribution.
    let hits_a = Arc::new(AtomicUsize::new(0));
    let hits_b = Arc::new(AtomicUsize::new(0));
    let server_a = LoopbackHttpServer::start({
        let counter = Arc::clone(&hits_a);
        move |mut stream| {
            let _ = read_http_head(&mut stream);
            counter.fetch_add(1, Ordering::Relaxed);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nbackend-a",
            );
            let _ = stream.flush();
        }
    })?;
    let server_b = LoopbackHttpServer::start({
        let counter = Arc::clone(&hits_b);
        move |mut stream| {
            let _ = read_http_head(&mut stream);
            counter.fetch_add(1, Ordering::Relaxed);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nbackend-b",
            );
            let _ = stream.flush();
        }
    })?;

    let pool_id = UpstreamGroupId::new("live-pool")?;
    let snap = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [Route::new(
            RouteId::new("live-route")?,
            Some(Host::parse("lb.taiz.invalid")?),
            PathPrefix::new("/lb")?,
            [HttpMethod::GET],
            pool_id.clone(),
        )],
        [UpstreamGroup::new(
            pool_id.clone(),
            [
                Backend::new(BackendId::new("b-a")?, endpoint(server_a.port())?),
                Backend::new(BackendId::new("b-b")?, endpoint(server_b.port())?),
            ],
        )?],
    )?;
    let store = RuntimeStore::new(snap);
    let wrr_live_cfg = WeightedRoundRobinConfig::try_from_pairs([
        (BackendId::new("b-a")?, 2),
        (BackendId::new("b-b")?, 1),
    ])?;
    let live_lb = LoadBalancer::new(GenerationPolicy::try_new(
        RuntimeGeneration::new(1),
        &reg,
        [(pool_id, AlgorithmConfig::WeightedRoundRobin(wrr_live_cfg))],
    )?);
    let dispatcher = Arc::new(RoutedDispatcher::new(live_lb));

    let mut engine =
        PingoraEngine::with_pipeline(PingoraConfig::loopback(0), store.clone(), dispatcher, None)?;
    engine.prepare(store.acquire())?;
    engine.start()?;
    assert_eq!(engine.state(), EngineState::Running);
    let listen_addr = engine
        .bound_listen_addr()
        .ok_or("expected bound listen address")?;

    let mut observed = Vec::new();
    for _ in 0..6 {
        let resp = send_raw_and_read_all(
            listen_addr,
            b"GET /lb/items HTTP/1.1\r\nHost: lb.taiz.invalid\r\nConnection: close\r\n\r\n",
        )?;
        assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"), "resp: {resp:?}");
        if resp.ends_with("backend-a") {
            observed.push("a");
        } else if resp.ends_with("backend-b") {
            observed.push("b");
        } else {
            return Err(format!("unexpected body: {resp:?}").into());
        }
    }
    assert_eq!(observed, vec!["a", "b", "a", "a", "b", "a"]);
    assert_eq!(hits_a.load(Ordering::Relaxed), 4);
    assert_eq!(hits_b.load(Ordering::Relaxed), 2);

    assert_eq!(engine.request_shutdown()?.state(), EngineState::Stopped);
    Ok(())
}

#[test]
fn benchmark_load_balancing_representative_candidates_and_concurrency() -> Result<(), Box<dyn Error>>
{
    let reg = AlgorithmRegistry::with_defaults();
    let gid = UpstreamGroupId::new("bench-pool")?;
    let mut lines = Vec::new();

    for count in [3_usize, 16, 100] {
        let specs: Vec<(String, u16)> = (0..count)
            .map(|i| (format!("b-{i:03}"), 8000 + (i as u16)))
            .collect();
        let spec_refs: Vec<(&str, u16)> = specs.iter().map(|(s, p)| (s.as_str(), *p)).collect();
        let cands = Arc::new(candidates_for("bench-pool", 1, &spec_refs)?);

        let mut weights = BTreeMap::new();
        for (i, (id, _)) in specs.iter().enumerate() {
            weights.insert(
                BackendId::new(id)?,
                BackendWeight::new(u32::try_from((i % 5) + 1)?)?,
            );
        }

        let algos = [
            ("rr", AlgorithmConfig::RoundRobin),
            (
                "wrr",
                AlgorithmConfig::WeightedRoundRobin(WeightedRoundRobinConfig::new(weights, None)?),
            ),
            ("rand-sys", AlgorithmConfig::Random(RandomConfig::system())),
        ];

        for (label, cfg) in algos {
            let lb = Arc::new(LoadBalancer::new(GenerationPolicy::try_new(
                RuntimeGeneration::new(1),
                &reg,
                [(gid.clone(), cfg)],
            )?));

            let iters = 2_000_usize;
            let start = Instant::now();
            for _ in 0..iters {
                let _ = lb.select(&SelectionInput::new(&cands))?;
            }
            let ns_1t = start.elapsed().as_nanos() / iters as u128;

            // 4-thread concurrent run.
            let threads = 4_usize;
            let per_thread = 1_000_usize;
            let start_4t = Instant::now();
            let mut joins = Vec::with_capacity(threads);
            for _ in 0..threads {
                let l = Arc::clone(&lb);
                let c = Arc::clone(&cands);
                joins.push(thread::spawn(move || -> Result<(), String> {
                    for _ in 0..per_thread {
                        l.select(&SelectionInput::new(&c))
                            .map_err(|e| e.to_string())?;
                    }
                    Ok(())
                }));
            }
            for j in joins {
                j.join().map_err(|_| "bench thread panicked")??;
            }
            let ns_4t = start_4t.elapsed().as_nanos() / (threads * per_thread) as u128;
            lines.push(format!("{label}@{count}: 1t={ns_1t}ns, 4t={ns_4t}ns"));
        }
    }

    let report = Mutex::new(lines.join(" | "));
    eprintln!(
        "WP-008 LB baseline: {}",
        report.lock().map(|g| g.clone()).unwrap_or_default()
    );
    Ok(())
}
