//! Canonical normalization and inheritance resolution (`WP-011` §5).

use crate::schema::TaizConfig;

/// Normalizes identifiers/strings and resolves inherited defaults into per-group and
/// per-route fields so runtime snapshots and semantic diffs are deterministic.
#[must_use]
pub fn normalize_and_resolve_inheritance(mut cfg: TaizConfig) -> TaizConfig {
    cfg.runtime.service_name = cfg.runtime.service_name.trim().to_owned();
    cfg.defaults.lb_algorithm = cfg.defaults.lb_algorithm.trim().to_ascii_lowercase();
    cfg.observability.log_level = cfg.observability.log_level.trim().to_ascii_lowercase();

    for listener in &mut cfg.listeners {
        listener.id = listener.id.trim().to_owned();
        listener.bind_addr = listener.bind_addr.trim().to_owned();
        if let Some(tls) = &mut listener.tls {
            tls.min_version = tls.min_version.trim().to_ascii_lowercase();
        }
    }
    cfg.listeners.sort_by(|a, b| a.id.cmp(&b.id));

    for group in &mut cfg.upstreams {
        group.id = group.id.trim().to_owned();
        if group.lb_algorithm.is_none() {
            group.lb_algorithm = Some(cfg.defaults.lb_algorithm.clone());
        } else if let Some(algo) = &mut group.lb_algorithm {
            *algo = algo.trim().to_ascii_lowercase();
        }
        if group.connect_timeout_ms.is_none() {
            group.connect_timeout_ms = Some(cfg.defaults.connect_timeout_ms);
        }
        if let Some(tls) = &mut group.tls {
            tls.min_version = tls.min_version.trim().to_ascii_lowercase();
        }
        for backend in &mut group.backends {
            backend.id = backend.id.trim().to_owned();
            backend.scheme = backend.scheme.trim().to_ascii_lowercase();
            backend.host = backend.host.trim().to_ascii_lowercase();
        }
        group.backends.sort_by(|a, b| a.id.cmp(&b.id));
    }
    cfg.upstreams.sort_by(|a, b| a.id.cmp(&b.id));

    for route in &mut cfg.routes {
        route.id = route.id.trim().to_owned();
        if let Some(host) = &mut route.host {
            *host = host.trim().to_ascii_lowercase();
        }
        route.upstream_group = route.upstream_group.trim().to_owned();
        for method in &mut route.methods {
            *method = method.trim().to_ascii_uppercase();
        }
        route.methods.sort();
        route.methods.dedup();
        if route.per_try_timeout_ms.is_none() {
            route.per_try_timeout_ms = Some(cfg.defaults.per_try_timeout_ms);
        }
        if route.overall_deadline_ms.is_none() {
            route.overall_deadline_ms = Some(cfg.defaults.overall_deadline_ms);
        }
    }
    cfg.routes.sort_by(|a, b| a.id.cmp(&b.id));

    cfg
}
