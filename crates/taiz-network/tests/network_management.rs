//! Comprehensive tests for `taiz-network` (`WP-010`).

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use taiz_domain::{
    BackendId, DnsName, Host, Port, RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroupId,
};
use taiz_network::{
    CachingDnsResolver, CertificateMetadata, ConnectionAdmissionState, ConnectionPoolPolicy,
    ConnectionTracker, DeferredQuinnH3Adapter, DnsCancelToken, DnsErrorKind, DnsRecord,
    DnsResolver, DnsResolverConfig, HealthProbeRequestConfig, Http3Config, Http3Provider,
    IpFamilyPreference, NetworkError, NetworkErrorCode, NetworkMetrics, NetworkProbeTransport,
    PolicyTlsValidator, PoolIdentityKey, RedactedPrivateKey, SelectedHttp3Provider, SocketAddress,
    SocketBufferConfig, StaticDnsResolver, TcpKeepaliveConfig, TcpListenerConfig,
    TcpUpstreamConfig, TlsMaterial, TlsPolicy, TlsProvider, TlsVersion, TransportProtocol,
    UdpSocketConfig,
};
use taiz_resilience::{ProbeOutcome, ProbeTarget, ProbeTransport};

struct CountingDnsResolver {
    hits: AtomicUsize,
    delay: Duration,
    result: Result<Vec<IpAddr>, DnsErrorKind>,
}

impl DnsResolver for CountingDnsResolver {
    fn resolve(
        &self,
        name: &DnsName,
        _timeout: Duration,
        _cancel: &DnsCancelToken,
    ) -> Result<DnsRecord, NetworkError> {
        self.hits.fetch_add(1, Ordering::AcqRel);
        if !self.delay.is_zero() {
            thread::sleep(self.delay);
        }
        match &self.result {
            Ok(addrs) => Ok(DnsRecord {
                name: name.clone(),
                addresses: Arc::from(addrs.clone().into_boxed_slice()),
                ttl: Duration::from_secs(60),
            }),
            Err(kind) => Err(NetworkError::DnsResolutionFailed {
                kind: *kind,
                reason: Arc::from(kind.as_str()),
            }),
        }
    }
}

#[test]
fn dns_cache_ttl_negative_cache_ip_family_and_single_flight()
-> Result<(), Box<dyn std::error::Error>> {
    let metrics = Arc::new(NetworkMetrics::new());
    let upstream = Arc::new(CountingDnsResolver {
        hits: AtomicUsize::new(0),
        delay: Duration::from_millis(40),
        result: Ok(vec![
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ]),
    });
    let resolver = Arc::new(CachingDnsResolver::try_new(
        DnsResolverConfig {
            lookup_timeout: Duration::from_secs(2),
            min_positive_ttl: Duration::from_secs(1),
            max_positive_ttl: Duration::from_secs(60),
            negative_ttl: Duration::from_secs(1),
            max_cache_entries: NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN),
            ip_family: IpFamilyPreference::Ipv4Only,
        },
        upstream.clone(),
        metrics.clone(),
    )?);

    let name = DnsName::parse("api.taiz.local")?;
    let mut handles = Vec::new();
    for _ in 0..6 {
        let r = Arc::clone(&resolver);
        let n = name.clone();
        handles.push(thread::spawn(move || {
            r.resolve_with_cancel(&n, &DnsCancelToken::new())
        }));
    }
    for h in handles {
        let rec = h.join().expect("thread joined")?;
        assert_eq!(rec.addresses.as_ref(), &[IpAddr::V4(Ipv4Addr::LOCALHOST)]);
    }
    // Single-flight ensures only 1 upstream lookup happened for 6 concurrent callers!
    assert_eq!(upstream.hits.load(Ordering::Acquire), 1);
    assert!(metrics.snapshot().dns_coalesced_lookups >= 1);

    // Subsequent call hits positive cache.
    let _ = resolver.resolve_with_cancel(&name, &DnsCancelToken::new())?;
    assert_eq!(upstream.hits.load(Ordering::Acquire), 1);
    assert_eq!(metrics.snapshot().dns_cache_hits, 1);

    // Cancelled lookup fails immediately without hitting upstream.
    let cancel = DnsCancelToken::new();
    cancel.cancel();
    let err = resolver
        .resolve_with_cancel(&DnsName::parse("cancel.taiz.local")?, &cancel)
        .unwrap_err();
    assert_eq!(err.code(), NetworkErrorCode::DnsResolutionFailed);

    // Negative caching stores NotFound and avoids repeated lookups.
    let static_upstream = Arc::new(StaticDnsResolver::new());
    static_upstream.insert_error(DnsName::parse("missing.local")?, DnsErrorKind::NotFound);
    let neg_metrics = Arc::new(NetworkMetrics::new());
    let neg_resolver = CachingDnsResolver::try_new(
        DnsResolverConfig::default(),
        static_upstream,
        neg_metrics.clone(),
    )?;
    let _ =
        neg_resolver.resolve_with_cancel(&DnsName::parse("missing.local")?, &DnsCancelToken::new());
    let _ =
        neg_resolver.resolve_with_cancel(&DnsName::parse("missing.local")?, &DnsCancelToken::new());
    assert_eq!(neg_metrics.snapshot().dns_negative_cache_hits, 1);
    Ok(())
}

#[test]
fn pool_identity_prevents_cross_backend_tls_and_generation_reuse()
-> Result<(), Box<dyn std::error::Error>> {
    let ep = UpstreamEndpoint::new(Scheme::Https, Host::parse("127.0.0.1")?, Port::new(8443)?);
    let base = PoolIdentityKey {
        backend_id: BackendId::new("b-1")?,
        endpoint: ep.clone(),
        protocol: TransportProtocol::Http2,
        tls_context_fingerprint: Some(Arc::from("sha256:aaa")),
        generation: RuntimeGeneration::new(1),
    };
    base.ensure_compatible(&base, false)?;

    let mut diff_backend = base.clone();
    diff_backend.backend_id = BackendId::new("b-2")?;
    assert_eq!(
        base.ensure_compatible(&diff_backend, true)
            .unwrap_err()
            .code(),
        NetworkErrorCode::PoolIncompatible
    );

    let mut diff_tls = base.clone();
    diff_tls.tls_context_fingerprint = Some(Arc::from("sha256:bbb"));
    assert_eq!(
        base.ensure_compatible(&diff_tls, true).unwrap_err().code(),
        NetworkErrorCode::PoolIncompatible
    );

    let mut diff_gen = base.clone();
    diff_gen.generation = RuntimeGeneration::new(2);
    assert_eq!(
        base.ensure_compatible(&diff_gen, false).unwrap_err().code(),
        NetworkErrorCode::PoolIncompatible
    );
    assert!(base.ensure_compatible(&diff_gen, true).is_ok());

    ConnectionPoolPolicy::default().validate()?;
    Ok(())
}

#[test]
fn tls_policy_redacts_keys_checks_expiry_and_enforces_mtls_ca()
-> Result<(), Box<dyn std::error::Error>> {
    let validator = PolicyTlsValidator::new();
    let default_policy = TlsPolicy::default();
    assert!(default_policy.verify_cert);
    assert!(default_policy.verify_hostname);
    default_policy.validate()?;

    let key = RedactedPrivateKey::try_new(b"SUPER-SECRET-KEY-BYTES".as_slice())?;
    let debug_str = format!("{key:?}");
    assert!(!debug_str.contains("SUPER-SECRET-KEY-BYTES"));
    assert!(debug_str.contains("redacted"));

    let valid_mat = TlsMaterial {
        cert_chain_pem: Arc::from(b"---CERT---".as_slice()),
        private_key: key.clone(),
        custom_ca_pem: None,
        metadata: CertificateMetadata {
            fingerprint: Arc::from("sha256:valid"),
            dns_names: vec![Arc::from("example.test")],
            expires_at: SystemTime::now() + Duration::from_secs(3600),
        },
    };
    let mat_debug = format!("{valid_mat:?}");
    assert!(!mat_debug.contains("SUPER-SECRET-KEY-BYTES"));

    // mTLS requires custom CA bundle.
    let mtls_policy = TlsPolicy {
        require_client_cert: true,
        ..TlsPolicy::default()
    };
    assert_eq!(
        validator
            .validate_policy(&mtls_policy, Some(&valid_mat))
            .unwrap_err()
            .code(),
        NetworkErrorCode::InvalidConfiguration
    );

    // Rotation succeeds for valid cert and refuses expired cert.
    validator.rotate_material(valid_mat)?;
    assert_eq!(
        validator.active_fingerprint().as_deref(),
        Some("sha256:valid")
    );

    let expired_mat = TlsMaterial {
        cert_chain_pem: Arc::from(b"---CERT---".as_slice()),
        private_key: key,
        custom_ca_pem: None,
        metadata: CertificateMetadata {
            fingerprint: Arc::from("sha256:expired"),
            dns_names: vec![],
            expires_at: SystemTime::UNIX_EPOCH,
        },
    };
    assert_eq!(
        validator.rotate_material(expired_mat).unwrap_err().code(),
        NetworkErrorCode::TlsFailed
    );
    Ok(())
}

#[test]
fn http3_config_enforces_tls13_alpn_and_zero_rtt_disabled_default()
-> Result<(), Box<dyn std::error::Error>> {
    let addr = "127.0.0.1:443".parse()?;
    let cfg = Http3Config::inbound_default(addr);
    assert!(!cfg.enable_0rtt);
    assert!(!cfg.enable_outbound);
    cfg.validate()?;

    let mut bad_tls = cfg.clone();
    bad_tls.tls.min_version = TlsVersion::Tls12;
    assert_eq!(
        bad_tls.validate().unwrap_err().code(),
        NetworkErrorCode::InvalidConfiguration
    );

    let mut bad_alpn = cfg.clone();
    bad_alpn.tls.alpn_protocols = vec![Arc::from("h2")];
    assert_eq!(
        bad_alpn.validate().unwrap_err().code(),
        NetworkErrorCode::InvalidConfiguration
    );

    let adapter = DeferredQuinnH3Adapter::new();
    assert_eq!(adapter.provider_kind(), SelectedHttp3Provider::QuinnH3);
    assert!(!adapter.capabilities().inbound_supported);
    assert!(!adapter.capabilities().outbound_supported);
    assert_eq!(
        adapter.prepare_inbound(&cfg).unwrap_err().code(),
        NetworkErrorCode::UnsupportedCapability
    );
    assert!(adapter.shutdown(Duration::from_millis(50))?);

    UdpSocketConfig {
        bind_addr: addr,
        buffers: SocketBufferConfig::default(),
        limits: cfg.udp_limits,
    }
    .validate()?;
    Ok(())
}

#[test]
fn network_probe_transport_executes_real_tcp_and_http_probes()
-> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let server = thread::spawn(move || {
        for status_line in ["HTTP/1.1 200 OK", "HTTP/1.1 503 Service Unavailable"] {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0_u8; 256];
                let _ = stream.read(&mut req_buf);
                let body =
                    format!("{status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(body.as_bytes());
            }
        }
    });

    let metrics = Arc::new(NetworkMetrics::new());
    let dns = Arc::new(StaticDnsResolver::new());
    let transport = NetworkProbeTransport::new(dns, HealthProbeRequestConfig::default(), metrics);
    let target = ProbeTarget {
        group_id: UpstreamGroupId::new("api")?,
        backend_id: BackendId::new("b-1")?,
        endpoint: UpstreamEndpoint::new(Scheme::Http, Host::parse("127.0.0.1")?, Port::new(port)?),
        timeout: Duration::from_secs(2),
        generation: RuntimeGeneration::new(1),
    };

    assert_eq!(transport.probe(&target), ProbeOutcome::Success);
    assert_eq!(transport.probe(&target), ProbeOutcome::FailedStatus(503));
    server.join().expect("server joined");
    Ok(())
}

#[test]
fn connection_tracker_enforces_limits_and_graceful_drain() -> Result<(), Box<dyn std::error::Error>>
{
    let metrics = Arc::new(NetworkMetrics::new());
    let tracker = ConnectionTracker::new(
        NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN),
        metrics.clone(),
    );
    let gen1 = RuntimeGeneration::new(1);

    let g1 = tracker.try_admit(gen1)?;
    let g2 = tracker.try_admit(gen1)?;
    assert_eq!(tracker.active_connections(), 2);
    assert_eq!(
        tracker.try_admit(gen1).unwrap_err().code(),
        NetworkErrorCode::ResourceExhausted
    );

    let tracker_bg = tracker.clone();
    let drainer = thread::spawn(move || tracker_bg.drain(Duration::from_secs(1)));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(tracker.state(), ConnectionAdmissionState::Draining);
    assert_eq!(
        tracker
            .try_admit(RuntimeGeneration::new(2))
            .unwrap_err()
            .code(),
        NetworkErrorCode::Draining
    );
    drop(g1);
    drop(g2);
    assert!(drainer.join().expect("drainer joined")?);
    assert_eq!(tracker.state(), ConnectionAdmissionState::Closed);
    assert_eq!(metrics.snapshot().active_connections, 0);

    // Validate socket configs cleanly.
    TcpListenerConfig {
        bind_addr: SocketAddress::Inet("127.0.0.1:0".parse()?),
        backlog: NonZeroU32::new(128).unwrap_or(NonZeroU32::MIN),
        nodelay: true,
        keepalive: Some(TcpKeepaliveConfig::default()),
        buffers: SocketBufferConfig::default(),
    }
    .validate()?;
    TcpUpstreamConfig::default().validate()?;
    Ok(())
}
