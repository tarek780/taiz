//! Comprehensive contract tests for `taiz-domain` (`domain-v1` and `error-model-v1`).

use std::cmp::Ordering;
use std::error::Error;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use taiz_domain::{
    Backend, BackendId, DnsName, DomainError, DomainErrorCode, DomainSnapshot, EndpointErrorKind,
    Host, HostErrorKind, HttpMethod, IdentifierErrorKind, IdentifierKind, ListenerId, PathPrefix,
    Port, PortErrorKind, Route, RouteErrorKind, RouteId, RuntimeGeneration, Scheme,
    UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};

#[test]
fn identifiers_validate_and_preserve_order_and_case() -> Result<(), Box<dyn Error>> {
    let r1 = RouteId::new("route-1")?;
    let r1_dup = RouteId::from_str("route-1")?;
    let r_upper = RouteId::new("Route-1")?;
    let g1 = UpstreamGroupId::new("group_a.v1")?;
    let b1 = BackendId::new("backend-01")?;
    let l1 = ListenerId::new("listener-http")?;

    assert_eq!(r1, r1_dup);
    assert_ne!(r1, r_upper);
    assert!(r_upper < r1);
    assert_eq!(r1.as_str(), "route-1");
    assert_eq!(g1.as_str(), "group_a.v1");
    assert_eq!(b1.as_str(), "backend-01");
    assert_eq!(l1.as_str(), "listener-http");

    let empty_err = RouteId::new("").err();
    assert!(matches!(
        empty_err,
        Some(DomainError::InvalidIdentifier {
            kind: IdentifierKind::Route,
            reason: IdentifierErrorKind::Empty,
        })
    ));

    let too_long = "a".repeat(129);
    assert!(matches!(
        UpstreamGroupId::new(too_long),
        Err(DomainError::InvalidIdentifier {
            kind: IdentifierKind::UpstreamGroup,
            reason: IdentifierErrorKind::TooLong,
        })
    ));

    assert!(matches!(
        BackendId::new("-bad"),
        Err(DomainError::InvalidIdentifier {
            kind: IdentifierKind::Backend,
            reason: IdentifierErrorKind::InvalidStartCharacter,
        })
    ));

    assert!(matches!(
        ListenerId::new("bad/id"),
        Err(DomainError::InvalidIdentifier {
            kind: IdentifierKind::Listener,
            reason: IdentifierErrorKind::InvalidCharacter,
        })
    ));

    assert!(matches!(
        RouteId::new("bad..id"),
        Err(DomainError::InvalidIdentifier {
            kind: IdentifierKind::Route,
            reason: IdentifierErrorKind::ConsecutiveDots,
        })
    ));

    Ok(())
}

#[test]
fn runtime_generation_is_immutable_comparable_and_checked() {
    let g0 = RuntimeGeneration::INITIAL;
    let g1 = RuntimeGeneration::new(1);
    let g_max = RuntimeGeneration::new(u64::MAX);

    assert_eq!(g0.value(), 0);
    assert!(g0 < g1);
    assert_eq!(g0.next(), Some(g1));
    assert_eq!(g_max.next(), None);
    assert_eq!(g1.to_string(), "1");
}

#[test]
fn hosts_support_ipv4_ipv6_and_normalized_dns_without_lookup() -> Result<(), Box<dyn Error>> {
    let v4 = Host::parse("127.0.0.1")?;
    assert_eq!(v4, Host::Ipv4(Ipv4Addr::LOCALHOST));

    let v6 = Host::parse("2001:DB8::1")?;
    assert_eq!(v6, Host::Ipv6("2001:db8::1".parse::<Ipv6Addr>()?));

    // Unresolvable TLD `.invalid` succeeds because constructors never resolve DNS.
    let dns_upper_dot = Host::parse("API.Service.Internal.INVALID.")?;
    let dns_lower = Host::parse("api.service.internal.invalid")?;
    assert_eq!(dns_upper_dot, dns_lower);
    assert_eq!(dns_lower.to_string(), "api.service.internal.invalid");

    let single_label = Host::parse("localhost")?;
    assert_eq!(single_label.to_string(), "localhost");

    // Malformed / rejected hosts
    assert!(matches!(
        Host::parse(""),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::Empty
        })
    ));
    assert!(matches!(
        Host::parse("."),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::Empty
        })
    ));
    assert!(matches!(
        Host::parse(".example.com"),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidDots
        })
    ));
    assert!(matches!(
        Host::parse("a..b.com"),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidDots
        })
    ));
    assert!(matches!(
        Host::parse("example.com.."),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidDots
        })
    ));
    assert!(matches!(
        Host::parse("-bad.example.com"),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidLabelCharacter
        })
    ));
    assert!(matches!(
        Host::parse("bad-.example.com"),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidLabelCharacter
        })
    ));
    assert!(matches!(
        Host::parse("bad_host.example.com"),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidLabelCharacter
        })
    ));
    assert!(matches!(
        Host::parse("999.0.0.1"),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::NumericTopLevelLabel
        })
    ));
    assert!(matches!(
        Host::parse("127.0.0.1."),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::NumericTopLevelLabel
        })
    ));

    let long_label = "a".repeat(64);
    assert!(matches!(
        DnsName::parse(&long_label),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::InvalidLabelLength
        })
    ));

    let max_dns = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(max_dns.len(), 253);
    assert!(DnsName::parse(&max_dns).is_ok());

    let over_max_dns = format!("{max_dns}x");
    assert!(matches!(
        DnsName::parse(&over_max_dns),
        Err(DomainError::InvalidHost {
            reason: HostErrorKind::TooLong
        })
    ));

    Ok(())
}

#[test]
fn ports_and_endpoints_enforce_bounds_and_syntax() -> Result<(), Box<dyn Error>> {
    assert_eq!(Port::new(1)?.get(), 1);
    assert_eq!(Port::new(65535)?.get(), 65535);
    assert!(matches!(
        Port::new(0),
        Err(DomainError::InvalidPort {
            port: Some(0),
            reason: PortErrorKind::Zero
        })
    ));
    assert!(matches!(
        Port::from_str("0"),
        Err(DomainError::InvalidPort {
            port: Some(0),
            reason: PortErrorKind::Zero
        })
    ));
    assert!(matches!(
        Port::from_str("65536"),
        Err(DomainError::InvalidPort {
            port: None,
            reason: PortErrorKind::InvalidSyntaxOrRange
        })
    ));

    let ep_http = UpstreamEndpoint::parse("HTTP://Backend.Example.COM.:8080")?;
    assert_eq!(ep_http.scheme(), Scheme::Http);
    assert_eq!(ep_http.port().get(), 8080);
    assert_eq!(ep_http.to_string(), "http://backend.example.com:8080");

    let ep_v6 = UpstreamEndpoint::parse("https://[::1]:8443")?;
    assert_eq!(ep_v6.scheme(), Scheme::Https);
    assert_eq!(ep_v6.to_string(), "https://[::1]:8443");

    assert!(matches!(
        UpstreamEndpoint::parse("example.com:80"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::MissingScheme
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("ftp://example.com:21"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::UnsupportedScheme
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("http://user@example.com:80"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::UnexpectedUserInfo
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("http://example.com:80/api"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::UnexpectedPathOrQuery
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("http://example.com:80?x=1"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::UnexpectedPathOrQuery
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("http://example.com:80#frag"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::UnexpectedPathOrQuery
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("http://example.com"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::MissingPort
        })
    ));
    assert!(matches!(
        UpstreamEndpoint::parse("http://::1:8080"),
        Err(DomainError::InvalidEndpoint {
            reason: EndpointErrorKind::MalformedIpv6Brackets
        })
    ));

    Ok(())
}

#[test]
fn routes_validate_prefixes_methods_and_precedence() -> Result<(), Box<dyn Error>> {
    let root = PathPrefix::root();
    let api = PathPrefix::new("/api")?;
    let api_slash = PathPrefix::new("/api/")?;
    let api_upper = PathPrefix::new("/API")?;
    let nested = PathPrefix::new("/api/v1/items")?;
    let pct = PathPrefix::new("/api%2Fv1")?;

    assert_eq!(root.as_str(), "/");
    assert_ne!(api, api_slash);
    assert_ne!(api, api_upper);
    assert_eq!(pct.as_str(), "/api%2Fv1");

    assert!(matches!(
        PathPrefix::new(""),
        Err(DomainError::InvalidRoute {
            reason: RouteErrorKind::EmptyPathPrefix,
            ..
        })
    ));
    assert!(matches!(
        PathPrefix::new("api"),
        Err(DomainError::InvalidRoute {
            reason: RouteErrorKind::MissingLeadingSlash,
            ..
        })
    ));
    assert!(matches!(
        PathPrefix::new("/api//v1"),
        Err(DomainError::InvalidRoute {
            reason: RouteErrorKind::EmptyPathSegment,
            ..
        })
    ));
    assert!(matches!(
        PathPrefix::new("/api?foo=bar"),
        Err(DomainError::InvalidRoute {
            reason: RouteErrorKind::InvalidPathPrefixCharacter,
            ..
        })
    ));

    let get = HttpMethod::new("GET")?;
    let lower_get = HttpMethod::new("get")?;
    assert_eq!(get, HttpMethod::GET);
    assert_ne!(get, lower_get);
    assert!(matches!(
        HttpMethod::new(""),
        Err(DomainError::InvalidRoute {
            reason: RouteErrorKind::EmptyMethod,
            ..
        })
    ));
    assert!(matches!(
        HttpMethod::new("BAD METHOD"),
        Err(DomainError::InvalidRoute {
            reason: RouteErrorKind::InvalidMethodCharacter,
            ..
        })
    ));

    let group_id = UpstreamGroupId::new("g1")?;
    let specific_short = Route::new(
        RouteId::new("specific-short")?,
        Some(Host::parse("api.example.com")?),
        root,
        [],
        group_id.clone(),
    );
    let any_host_long = Route::new(
        RouteId::new("any-host-long")?,
        None,
        nested,
        [HttpMethod::GET],
        group_id.clone(),
    );
    let any_host_api_explicit = Route::new(
        RouteId::new("any-host-api-get")?,
        None,
        api.clone(),
        [HttpMethod::GET],
        group_id.clone(),
    );
    let any_host_api_any_method =
        Route::new(RouteId::new("any-host-api-any")?, None, api, [], group_id);

    assert_eq!(
        specific_short.compare_precedence(&any_host_long),
        Ordering::Less
    );
    assert_eq!(
        any_host_long.compare_precedence(&any_host_api_explicit),
        Ordering::Less
    );
    assert_eq!(
        any_host_api_explicit.compare_precedence(&any_host_api_any_method),
        Ordering::Less
    );
    assert!(any_host_api_explicit.conflicts_with(&any_host_api_explicit));
    assert!(!any_host_api_explicit.conflicts_with(&any_host_api_any_method));
    assert!(!specific_short.conflicts_with(&any_host_long));

    // PathPrefix::matches_path semantics (`domain-v1` / `ADR-006`):
    let root_p = PathPrefix::root();
    let api_p = PathPrefix::new("/api")?;
    let api_slash_p = PathPrefix::new("/api/")?;
    let pct_p = PathPrefix::new("/api%2Fv1")?;

    assert!(root_p.matches_path("/"));
    assert!(root_p.matches_path("/anything"));
    assert!(!root_p.matches_path(""));
    assert!(!root_p.matches_path("no-leading-slash"));

    assert!(api_p.matches_path("/api"));
    assert!(api_p.matches_path("/api/"));
    assert!(api_p.matches_path("/api/v1"));
    assert!(api_p.matches_path("/api//v1"));
    assert!(!api_p.matches_path("/apix"));
    assert!(!api_p.matches_path("//api"));
    assert!(!api_p.matches_path("/API"));

    assert!(api_slash_p.matches_path("/api/"));
    assert!(api_slash_p.matches_path("/api/v1"));
    assert!(!api_slash_p.matches_path("/api"));
    assert!(!api_slash_p.matches_path("/apix/"));

    assert!(pct_p.matches_path("/api%2Fv1"));
    assert!(pct_p.matches_path("/api%2Fv1/items"));
    assert!(!pct_p.matches_path("/api/v1"));
    assert!(!pct_p.matches_path("/api%2fv1"));

    Ok(())
}

#[test]
fn upstream_groups_and_snapshot_aggregate_validation() -> Result<(), Box<dyn Error>> {
    let ep = UpstreamEndpoint::parse("http://127.0.0.1:8080")?;
    let g_id = UpstreamGroupId::new("primary")?;

    // Empty group rejected.
    assert!(matches!(
        UpstreamGroup::new(g_id.clone(), []),
        Err(DomainError::EmptyUpstreamGroup { .. })
    ));

    // Duplicate backend ID rejected.
    let dup_b = Backend::new(BackendId::new("b1")?, ep.clone());
    assert!(matches!(
        UpstreamGroup::new(g_id.clone(), [dup_b.clone(), dup_b]),
        Err(DomainError::DuplicateBackendId { .. })
    ));

    // Distinct backend IDs sharing the same endpoint address are allowed per policy.
    let group = UpstreamGroup::new(
        g_id.clone(),
        [
            Backend::new(BackendId::new("b1")?, ep.clone()),
            Backend::new(BackendId::new("b2")?, ep),
        ],
    )?;
    assert_eq!(group.backends().len(), 2);

    let r_get = Route::new(
        RouteId::new("r-get")?,
        Some(Host::parse("example.com")?),
        PathPrefix::new("/api")?,
        [HttpMethod::GET],
        g_id.clone(),
    );
    let r_post = Route::new(
        RouteId::new("r-post")?,
        Some(Host::parse("example.com")?),
        PathPrefix::new("/api")?,
        [HttpMethod::POST],
        g_id.clone(),
    );
    let r_any_method = Route::new(
        RouteId::new("r-any")?,
        Some(Host::parse("example.com")?),
        PathPrefix::new("/api")?,
        [],
        g_id.clone(),
    );

    // Deterministic ordering independent of input order.
    let snap_a = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [r_any_method.clone(), r_post.clone(), r_get.clone()],
        [group.clone()],
    )?;
    let snap_b = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [r_get.clone(), r_any_method.clone(), r_post.clone()],
        [group.clone()],
    )?;
    assert_eq!(snap_a.routes(), snap_b.routes());
    assert_eq!(snap_a.routes()[0].id(), r_get.id());
    assert_eq!(snap_a.routes()[1].id(), r_post.id());
    assert_eq!(snap_a.routes()[2].id(), r_any_method.id());
    assert_eq!(snap_a.generation(), RuntimeGeneration::new(1));
    assert_eq!(snap_a.route(r_get.id()), Some(&r_get));
    assert_eq!(snap_a.upstream_group(&g_id), Some(&group));
    assert_eq!(snap_a.upstream_groups().count(), 1);
    assert!(group.backend(&BackendId::new("b1")?).is_some());
    assert!(group.backend(&BackendId::new("missing")?).is_none());

    // Backend ID uniqueness is scoped per UpstreamGroup, so another group may reuse "b1".
    let second_group = UpstreamGroup::new(
        UpstreamGroupId::new("secondary")?,
        [Backend::new(
            BackendId::new("b1")?,
            UpstreamEndpoint::parse("https://127.0.0.2:8443")?,
        )],
    )?;
    let snap_multi_group = DomainSnapshot::new(
        RuntimeGeneration::new(1),
        [r_get.clone()],
        [group.clone(), second_group],
    )?;
    assert_eq!(snap_multi_group.upstream_groups().count(), 2);

    // Duplicate upstream group ID rejected.
    assert!(matches!(
        DomainSnapshot::new(
            RuntimeGeneration::new(2),
            [],
            [group.clone(), group.clone()]
        ),
        Err(DomainError::DuplicateUpstreamGroupId { .. })
    ));

    // Duplicate route ID rejected.
    assert!(matches!(
        DomainSnapshot::new(
            RuntimeGeneration::new(2),
            [r_get.clone(), r_get.clone()],
            [group.clone()],
        ),
        Err(DomainError::DuplicateRouteId { .. })
    ));

    // Missing upstream group target rejected.
    let r_missing = Route::new(
        RouteId::new("r-missing")?,
        None,
        PathPrefix::root(),
        [],
        UpstreamGroupId::new("missing-group")?,
    );
    assert!(matches!(
        DomainSnapshot::new(RuntimeGeneration::new(2), [r_missing], [group.clone()]),
        Err(DomainError::MissingUpstreamGroup { .. })
    ));

    // Ambiguous any-method routes at same (host, path_prefix) rejected.
    let r_any_2 = Route::new(
        RouteId::new("r-any-2")?,
        Some(Host::parse("EXAMPLE.COM.")?),
        PathPrefix::new("/api")?,
        [],
        g_id.clone(),
    );
    assert!(matches!(
        DomainSnapshot::new(
            RuntimeGeneration::new(2),
            [r_any_method, r_any_2],
            [group.clone()],
        ),
        Err(DomainError::AmbiguousRoute { .. })
    ));

    // Ambiguous overlapping explicit method sets even with a disjoint set sorting between them.
    let r_get_zzz = Route::new(
        RouteId::new("r-gz")?,
        None,
        PathPrefix::new("/v1")?,
        [HttpMethod::GET, HttpMethod::new("ZZZ")?],
        g_id.clone(),
    );
    let r_put = Route::new(
        RouteId::new("r-put")?,
        None,
        PathPrefix::new("/v1")?,
        [HttpMethod::PUT],
        g_id.clone(),
    );
    let r_zzz = Route::new(
        RouteId::new("r-z")?,
        None,
        PathPrefix::new("/v1")?,
        [HttpMethod::new("ZZZ")?],
        g_id,
    );
    assert!(matches!(
        DomainSnapshot::new(
            RuntimeGeneration::new(2),
            [r_get_zzz, r_put, r_zzz],
            [group],
        ),
        Err(DomainError::AmbiguousRoute { .. })
    ));

    Ok(())
}

#[test]
fn errors_expose_stable_codes_and_readable_display() -> Result<(), Box<dyn Error>> {
    let cases = [
        (RouteId::new("").err(), DomainErrorCode::InvalidIdentifier),
        (Host::parse("").err(), DomainErrorCode::InvalidHost),
        (Port::new(0).err(), DomainErrorCode::InvalidPort),
        (
            UpstreamEndpoint::parse("bad").err(),
            DomainErrorCode::InvalidEndpoint,
        ),
        (PathPrefix::new("").err(), DomainErrorCode::InvalidRoute),
    ];

    for (maybe_err, expected_code) in cases {
        let Some(err) = maybe_err else {
            return Err("expected validation error".into());
        };
        assert_eq!(err.code(), expected_code);
        assert!(!err.code().as_str().is_empty());
        assert!(!err.to_string().is_empty());
    }

    let all_codes = [
        DomainErrorCode::InvalidIdentifier,
        DomainErrorCode::InvalidHost,
        DomainErrorCode::InvalidPort,
        DomainErrorCode::InvalidEndpoint,
        DomainErrorCode::InvalidRoute,
        DomainErrorCode::DuplicateRouteId,
        DomainErrorCode::AmbiguousRoute,
        DomainErrorCode::DuplicateUpstreamGroupId,
        DomainErrorCode::EmptyUpstreamGroup,
        DomainErrorCode::DuplicateBackendId,
        DomainErrorCode::MissingUpstreamGroup,
    ];
    let unique_strs: std::collections::BTreeSet<&str> =
        all_codes.iter().map(|c| c.as_str()).collect();
    assert_eq!(unique_strs.len(), all_codes.len());

    Ok(())
}
