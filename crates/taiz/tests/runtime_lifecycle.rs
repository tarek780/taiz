//! Integration and concurrency tests for `taiz::runtime` (`runtime-lifecycle-v1`).

use std::error::Error;
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::Duration;

use taiz::domain::{
    Backend, BackendId, DomainError, DomainSnapshot, Host, PathPrefix, Port, Route, RouteId,
    RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};
use taiz::runtime::{RuntimeHandle, RuntimePublishError, RuntimePublishErrorCode, RuntimeStore};

const BOUNDED_WAIT: Duration = Duration::from_secs(5);

fn snapshot_with_marker(generation: u64) -> Result<DomainSnapshot, Box<dyn Error>> {
    let group_id = UpstreamGroupId::new(format!("group-gen-{generation}"))?;
    let endpoint = UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(8080)?);
    let backend = Backend::new(
        BackendId::new(format!("backend-gen-{generation}"))?,
        endpoint,
    );
    let group = UpstreamGroup::new(group_id.clone(), [backend])?;
    let route = Route::new(
        RouteId::new(format!("route-gen-{generation}"))?,
        Some(Host::parse(&format!("g{generation}.example.com"))?),
        PathPrefix::new(format!("/v{generation}"))?,
        [],
        group_id,
    );
    Ok(DomainSnapshot::new(
        RuntimeGeneration::new(generation),
        [route],
        [group],
    )?)
}

fn assert_handle_self_consistent(handle: &RuntimeHandle) -> Result<u64, Box<dyn Error>> {
    let gen_val = handle.generation().value();
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.generation().value(), gen_val);

    let expected_route_id = format!("route-gen-{gen_val}");
    let expected_group_id = format!("group-gen-{gen_val}");
    let routes = snapshot.routes();
    assert_eq!(routes.len(), 1);
    assert_eq!(routes[0].id().as_str(), expected_route_id);
    assert_eq!(routes[0].target_group().as_str(), expected_group_id);

    let group = snapshot
        .upstream_group(routes[0].target_group())
        .ok_or("missing group matching route target")?;
    assert_eq!(group.id().as_str(), expected_group_id);

    Ok(gen_val)
}

#[test]
fn construction_initial_state_and_shared_clones() -> Result<(), Box<dyn Error>> {
    let initial = snapshot_with_marker(0)?;
    let store = RuntimeStore::new(initial.clone());
    let cloned_store = store.clone();

    let h1 = store.acquire();
    let h2 = cloned_store.acquire();
    assert_eq!(h1.generation(), RuntimeGeneration::INITIAL);
    assert_eq!(h1.snapshot(), &initial);
    assert_eq!(h2.snapshot(), &initial);
    assert_handle_self_consistent(&h1)?;

    // Publishing through one clone updates all clones.
    let gen_2 = snapshot_with_marker(2)?;
    let published = store.publish(gen_2.clone())?;
    assert_eq!(published.snapshot(), &gen_2);
    assert_eq!(cloned_store.active_generation(), RuntimeGeneration::new(2));
    assert_eq!(cloned_store.acquire().snapshot(), &gen_2);

    Ok(())
}

#[test]
fn publication_lkg_rejection_and_exhaustion() -> Result<(), Box<dyn Error>> {
    let gen_10 = snapshot_with_marker(10)?;
    let store = RuntimeStore::new(gen_10.clone());

    // Equal generation rejected, LKG preserved.
    let eq_err = match store.publish(snapshot_with_marker(10)?) {
        Ok(_) => return Err("expected equal generation to be rejected".into()),
        Err(err) => err,
    };
    assert_eq!(
        eq_err,
        RuntimePublishError::GenerationNotNewer {
            active: RuntimeGeneration::new(10),
            candidate: RuntimeGeneration::new(10),
        }
    );
    assert_eq!(eq_err.code(), RuntimePublishErrorCode::GenerationNotNewer);
    assert!(!eq_err.to_string().is_empty());
    assert_eq!(store.acquire().snapshot(), &gen_10);

    // Lower generation rejected, LKG preserved.
    let lower_err = match store.publish(snapshot_with_marker(9)?) {
        Ok(_) => return Err("expected lower generation to be rejected".into()),
        Err(err) => err,
    };
    assert_eq!(
        lower_err,
        RuntimePublishError::GenerationNotNewer {
            active: RuntimeGeneration::new(10),
            candidate: RuntimeGeneration::new(9),
        }
    );
    assert_eq!(store.acquire().snapshot(), &gen_10);

    // Candidate domain validation failure before publish leaves store untouched.
    let invalid_candidate = DomainSnapshot::new(
        RuntimeGeneration::new(11),
        [Route::new(
            RouteId::new("bad-route")?,
            None,
            PathPrefix::root(),
            [],
            UpstreamGroupId::new("nonexistent-group")?,
        )],
        [],
    );
    assert!(matches!(
        invalid_candidate,
        Err(DomainError::MissingUpstreamGroup { .. })
    ));
    assert_eq!(store.active_generation(), RuntimeGeneration::new(10));
    assert_eq!(store.acquire().snapshot(), &gen_10);

    // Generation exhaustion at u64::MAX never wraps to zero.
    let exhausted_store = RuntimeStore::new(snapshot_with_marker(u64::MAX)?);
    let exhaust_err = match exhausted_store.publish(snapshot_with_marker(0)?) {
        Ok(_) => return Err("expected exhausted generation to reject wraparound".into()),
        Err(err) => err,
    };
    assert_eq!(
        exhaust_err,
        RuntimePublishError::GenerationExhausted {
            active: RuntimeGeneration::new(u64::MAX),
        }
    );
    assert_eq!(
        exhaust_err.code(),
        RuntimePublishErrorCode::GenerationExhausted
    );
    assert_eq!(
        exhausted_store.active_generation(),
        RuntimeGeneration::new(u64::MAX)
    );

    Ok(())
}

#[test]
fn snapshot_lease_retains_old_generation_across_replacements() -> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(snapshot_with_marker(1)?);
    let lease_n = store.acquire();
    let lease_n_clone = lease_n.clone();

    store.publish(snapshot_with_marker(2)?)?;
    store.publish(snapshot_with_marker(3)?)?;

    // Dropping one cloned handle does not affect the remaining lease.
    drop(lease_n_clone);

    assert_eq!(lease_n.generation(), RuntimeGeneration::new(1));
    assert_eq!(assert_handle_self_consistent(&lease_n)?, 1);

    let lease_new = store.acquire();
    assert_eq!(lease_new.generation(), RuntimeGeneration::new(3));
    assert_eq!(assert_handle_self_consistent(&lease_new)?, 3);

    Ok(())
}

#[test]
fn concurrent_readers_observe_consistent_snapshots() -> Result<(), Box<dyn Error>> {
    const READER_COUNT: usize = 6;
    const PUBLISH_COUNT: u64 = 150;

    let store = RuntimeStore::new(snapshot_with_marker(1)?);
    let start_barrier = Arc::new(Barrier::new(READER_COUNT + 1));
    let done_tx_base = {
        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        (tx, rx)
    };
    let (done_tx, done_rx) = done_tx_base;

    let writer_finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut handles = Vec::with_capacity(READER_COUNT);

    for _ in 0..READER_COUNT {
        let reader_store = store.clone();
        let barrier = Arc::clone(&start_barrier);
        let finished = Arc::clone(&writer_finished);
        let tx = done_tx.clone();

        handles.push(thread::spawn(move || {
            barrier.wait();
            let mut last_seen = 0_u64;
            while !finished.load(std::sync::atomic::Ordering::Acquire) {
                let handle = reader_store.acquire();
                match assert_handle_self_consistent(&handle) {
                    Ok(gen_val) => {
                        if gen_val < last_seen {
                            let _ = tx.send(Err(format!(
                                "generation moved backwards: {last_seen} -> {gen_val}"
                            )));
                            return;
                        }
                        last_seen = gen_val;
                    }
                    Err(err) => {
                        let _ = tx.send(Err(err.to_string()));
                        return;
                    }
                }
            }
            // Final read after writer completed must observe final generation.
            let final_handle = reader_store.acquire();
            let res = match assert_handle_self_consistent(&final_handle) {
                Ok(g) if g == PUBLISH_COUNT + 1 => Ok(()),
                Ok(g) => Err(format!(
                    "expected final generation {}, got {g}",
                    PUBLISH_COUNT + 1
                )),
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(res);
        }));
    }
    drop(done_tx);

    start_barrier.wait();
    for next_gen in 2..=(PUBLISH_COUNT + 1) {
        store.publish(snapshot_with_marker(next_gen)?)?;
    }
    writer_finished.store(true, std::sync::atomic::Ordering::Release);

    for _ in 0..READER_COUNT {
        let outcome = done_rx.recv_timeout(BOUNDED_WAIT)?;
        if let Err(msg) = outcome {
            return Err(msg.into());
        }
    }

    for h in handles {
        h.join().map_err(|_| "reader thread panicked")?;
    }

    Ok(())
}

#[test]
fn competing_writers_never_regress_active_generation() -> Result<(), Box<dyn Error>> {
    for _round in 0..20 {
        let store = RuntimeStore::new(snapshot_with_marker(10)?);
        let barrier = Arc::new(Barrier::new(2));
        let (tx, rx) = mpsc::channel();

        let s1 = store.clone();
        let b1 = Arc::clone(&barrier);
        let tx1 = tx.clone();
        let snap_12 = snapshot_with_marker(12)?;
        let t1 = thread::spawn(move || {
            b1.wait();
            let res = s1.publish(snap_12).map(|h| h.generation().value());
            let _ = tx1.send((12_u64, res));
        });

        let s2 = store.clone();
        let b2 = Arc::clone(&barrier);
        let tx2 = tx;
        let snap_11 = snapshot_with_marker(11)?;
        let t2 = thread::spawn(move || {
            b2.wait();
            let res = s2.publish(snap_11).map(|h| h.generation().value());
            let _ = tx2.send((11_u64, res));
        });

        let r_a = rx.recv_timeout(BOUNDED_WAIT)?;
        let r_b = rx.recv_timeout(BOUNDED_WAIT)?;

        t1.join().map_err(|_| "writer 12 panicked")?;
        t2.join().map_err(|_| "writer 11 panicked")?;

        let mut res_12 = None;
        let mut res_11 = None;
        for (target, res) in [r_a, r_b] {
            if target == 12 {
                res_12 = Some(res);
            } else {
                res_11 = Some(res);
            }
        }

        // Generation 12 must always succeed; generation 11 succeeds only if it ran before 12,
        // and if 12 ran first then 11 must fail with GenerationNotNewer.
        assert_eq!(res_12, Some(Ok(12)));
        match res_11 {
            Some(Ok(11)) => {}
            Some(Err(RuntimePublishError::GenerationNotNewer { active, candidate })) => {
                assert_eq!(active, RuntimeGeneration::new(12));
                assert_eq!(candidate, RuntimeGeneration::new(11));
            }
            other => return Err(format!("unexpected writer 11 outcome: {other:?}").into()),
        }

        let final_handle = store.acquire();
        assert_eq!(final_handle.generation(), RuntimeGeneration::new(12));
        assert_eq!(assert_handle_self_consistent(&final_handle)?, 12);
    }

    Ok(())
}

#[test]
fn stale_writer_rejected_after_higher_generation_publishes() -> Result<(), Box<dyn Error>> {
    let store = RuntimeStore::new(snapshot_with_marker(10)?);
    let candidate_11 = snapshot_with_marker(11)?;
    let candidate_12 = snapshot_with_marker(12)?;

    let (pub_12_done_tx, pub_12_done_rx) = mpsc::channel();
    let (writer_11_done_tx, writer_11_done_rx) = mpsc::channel();

    let s11 = store.clone();
    let t11 = thread::spawn(move || {
        // Wait deterministically until generation 12 has completed publication.
        if pub_12_done_rx.recv_timeout(BOUNDED_WAIT).is_err() {
            let _ = writer_11_done_tx.send(Err("timed out waiting for writer 12".to_string()));
            return;
        }
        let outcome = s11.publish(candidate_11).map(|h| h.generation().value());
        let _ = writer_11_done_tx.send(Ok(outcome));
    });

    // Higher generation publishes first.
    let published_12 = store.publish(candidate_12)?;
    assert_eq!(published_12.generation(), RuntimeGeneration::new(12));
    pub_12_done_tx
        .send(())
        .map_err(|_| "failed to signal writer 11")?;

    let writer_11_outcome = writer_11_done_rx.recv_timeout(BOUNDED_WAIT)??;
    t11.join().map_err(|_| "writer 11 thread panicked")?;

    assert_eq!(
        writer_11_outcome,
        Err(RuntimePublishError::GenerationNotNewer {
            active: RuntimeGeneration::new(12),
            candidate: RuntimeGeneration::new(11),
        })
    );
    assert_eq!(store.active_generation(), RuntimeGeneration::new(12));
    assert_eq!(assert_handle_self_consistent(&store.acquire())?, 12);

    Ok(())
}
