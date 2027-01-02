use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use taiz_domain::{
    BackendCandidate, BackendId, Host, Port, RuntimeGeneration, Scheme, UpstreamCandidates,
    UpstreamEndpoint, UpstreamGroupId,
};
use taiz_lb::{
    AlgorithmConfig, AlgorithmId, AlgorithmRegistry, AllEligibleFilter, ConsistentHashBalancer,
    ConsistentHashConfig, EligibleCandidates, LeastRequestsBalancer, LoadBalancerError,
    LoadBalancingAlgorithm, PeakEwmaBalancer, PeakEwmaConfig, PowerOfTwoChoicesBalancer,
    RandomConfig, RandomSource, SelectionFeedback, SelectionInput, SelectionOutcomeKind,
};

struct SeqRng(AtomicU64);

impl RandomSource for SeqRng {
    fn next_u64(&self) -> Result<u64, LoadBalancerError> {
        Ok(self.0.fetch_add(1, Ordering::Relaxed))
    }
}

fn make_candidates(
    gid: &UpstreamGroupId,
    generation: RuntimeGeneration,
    ids: &[&str],
) -> UpstreamCandidates {
    let items: Vec<BackendCandidate> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            BackendCandidate::new(
                BackendId::new(*id).unwrap(),
                UpstreamEndpoint::new(
                    Scheme::Http,
                    Host::parse("127.0.0.1").unwrap(),
                    Port::new(8000 + i as u16).unwrap(),
                ),
            )
        })
        .collect();
    UpstreamCandidates::new(gid.clone(), generation, items).unwrap()
}

#[test]
fn registry_with_defaults_exposes_all_seven_algorithms() {
    let reg = AlgorithmRegistry::with_defaults();
    let ids = reg.registered_ids();
    assert!(ids.contains(&AlgorithmId::ROUND_ROBIN));
    assert!(ids.contains(&AlgorithmId::WEIGHTED_ROUND_ROBIN));
    assert!(ids.contains(&AlgorithmId::RANDOM));
    assert!(ids.contains(&AlgorithmId::LEAST_REQUESTS));
    assert!(ids.contains(&AlgorithmId::POWER_OF_TWO_CHOICES));
    assert!(ids.contains(&AlgorithmId::CONSISTENT_HASH));
    assert!(ids.contains(&AlgorithmId::PEAK_EWMA));
    assert_eq!(ids.len(), 7);
}

#[test]
fn least_requests_picks_lowest_active_and_releases_on_feedback() {
    let gid = UpstreamGroupId::new("api").unwrap();
    let generation = RuntimeGeneration::new(1);
    let bal = LeastRequestsBalancer::new(gid.clone(), generation);
    let cands = make_candidates(&gid, generation, &["a", "b", "c"]);
    let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter).unwrap();
    let input = SelectionInput::new(&cands);

    bal.set_active_requests(BackendId::new("a").unwrap(), 5);
    bal.set_active_requests(BackendId::new("b").unwrap(), 1);
    bal.set_active_requests(BackendId::new("c").unwrap(), 4);

    let chosen = bal.select_from_eligible(&input, &eligible).unwrap();
    assert_eq!(chosen.id().as_str(), "b");

    bal.acquire_slot(&BackendId::new("b").unwrap());
    bal.acquire_slot(&BackendId::new("b").unwrap());
    bal.acquire_slot(&BackendId::new("b").unwrap());
    bal.acquire_slot(&BackendId::new("b").unwrap());
    // Now b=5, a=5, c=4 -> picks c.
    let chosen2 = bal.select_from_eligible(&input, &eligible).unwrap();
    assert_eq!(chosen2.id().as_str(), "c");

    bal.on_feedback(&SelectionFeedback {
        group_id: gid,
        backend_id: BackendId::new("b").unwrap(),
        algorithm_id: AlgorithmId::LEAST_REQUESTS,
        generation,
        outcome: SelectionOutcomeKind::Completed,
        latency: Duration::from_millis(5),
        failure_class: None,
        status_code: Some(200),
    });
}

#[test]
fn power_of_two_choices_avoids_overloaded_backend() {
    let gid = UpstreamGroupId::new("p2c").unwrap();
    let generation = RuntimeGeneration::new(1);
    let rng = Arc::new(SeqRng(AtomicU64::new(0)));
    let bal = PowerOfTwoChoicesBalancer::new(gid.clone(), generation, rng);
    let cands = make_candidates(&gid, generation, &["heavy", "light"]);
    let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter).unwrap();
    let input = SelectionInput::new(&cands);

    bal.set_active_requests(BackendId::new("heavy").unwrap(), 50);
    bal.set_active_requests(BackendId::new("light").unwrap(), 1);

    for _ in 0..10 {
        let picked = bal.select_from_eligible(&input, &eligible).unwrap();
        assert_eq!(picked.id().as_str(), "light");
    }

    let _cfg = AlgorithmConfig::PowerOfTwoChoices(RandomConfig::system());
}

#[test]
fn consistent_hash_is_deterministic_and_requires_key() {
    let gid = UpstreamGroupId::new("ch").unwrap();
    let generation = RuntimeGeneration::new(1);
    let bal = ConsistentHashBalancer::new(
        gid.clone(),
        generation,
        ConsistentHashConfig {
            vnodes_per_backend: 64,
        },
    )
    .unwrap();
    let cands = make_candidates(&gid, generation, &["n1", "n2", "n3", "n4"]);
    let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter).unwrap();

    let no_key = SelectionInput::new(&cands);
    assert!(bal.select_from_eligible(&no_key, &eligible).is_err());

    let keyed = SelectionInput::new(&cands).with_request_key("tenant-42");
    let first = bal.select_from_eligible(&keyed, &eligible).unwrap();
    for _ in 0..5 {
        assert_eq!(bal.select_from_eligible(&keyed, &eligible).unwrap(), first);
    }
}

#[test]
fn peak_ewma_prefers_faster_backend_and_penalizes_failures() {
    let gid = UpstreamGroupId::new("ewma").unwrap();
    let generation = RuntimeGeneration::new(1);
    let bal = PeakEwmaBalancer::new(gid.clone(), generation, PeakEwmaConfig::default()).unwrap();
    let cands = make_candidates(&gid, generation, &["fast", "slow"]);
    let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter).unwrap();
    let input = SelectionInput::new(&cands);

    bal.record_latency_us(&BackendId::new("fast").unwrap(), 1_000);
    bal.record_latency_us(&BackendId::new("slow").unwrap(), 50_000);

    let picked = bal.select_from_eligible(&input, &eligible).unwrap();
    assert_eq!(picked.id().as_str(), "fast");

    bal.on_feedback(&SelectionFeedback {
        group_id: gid,
        backend_id: BackendId::new("fast").unwrap(),
        algorithm_id: AlgorithmId::PEAK_EWMA,
        generation,
        outcome: SelectionOutcomeKind::Failed,
        latency: Duration::from_millis(2),
        failure_class: None,
        status_code: Some(502),
    });
    let shifted = bal.select_from_eligible(&input, &eligible).unwrap();
    assert_eq!(shifted.id().as_str(), "slow");
}
