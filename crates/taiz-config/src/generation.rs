//! Immutable configuration generation construction & `DomainSnapshot` compilation (`WP-011` §7).

use std::sync::Arc;
use std::time::SystemTime;

use taiz_domain::{
    Backend, BackendId, DomainSnapshot, Host, HttpMethod, PathPrefix, Port, Route, RouteId,
    RuntimeGeneration, Scheme, UpstreamEndpoint, UpstreamGroup, UpstreamGroupId,
};

use crate::errors::ConfigError;
use crate::schema::TaizConfig;

/// Immutable, validated runtime configuration generation.
#[derive(Debug, Clone)]
pub struct ConfigGeneration {
    /// Unique monotonic generation identity.
    pub generation: RuntimeGeneration,
    /// Schema version of the source document.
    pub schema_version: u32,
    /// Logical source identifier (file path / provider / rollback tag).
    pub source_name: Arc<str>,
    /// Creation timestamp.
    pub created_at: SystemTime,
    /// Validated, normalized configuration snapshot.
    pub config: Arc<TaizConfig>,
    /// Compiled `taiz-domain` snapshot ready for `RuntimeStore::publish`.
    pub domain_snapshot: Arc<DomainSnapshot>,
}

/// Compiles a validated, normalized [`TaizConfig`] into an immutable `taiz_domain::DomainSnapshot`.
pub fn build_domain_snapshot(
    generation: RuntimeGeneration,
    cfg: &TaizConfig,
) -> Result<DomainSnapshot, ConfigError> {
    let mut groups = Vec::with_capacity(cfg.upstreams.len());
    for g in &cfg.upstreams {
        let gid =
            UpstreamGroupId::new(g.id.clone()).map_err(|err| ConfigError::PreparationFailed {
                reason: Arc::from(err.to_string()),
            })?;
        let mut backends = Vec::with_capacity(g.backends.len());
        for b in &g.backends {
            let bid =
                BackendId::new(b.id.clone()).map_err(|err| ConfigError::PreparationFailed {
                    reason: Arc::from(err.to_string()),
                })?;
            let scheme = if b.scheme == "https" {
                Scheme::Https
            } else {
                Scheme::Http
            };
            let host = Host::parse(&b.host).map_err(|err| ConfigError::PreparationFailed {
                reason: Arc::from(err.to_string()),
            })?;
            let port = Port::new(b.port).map_err(|err| ConfigError::PreparationFailed {
                reason: Arc::from(err.to_string()),
            })?;
            backends.push(Backend::new(bid, UpstreamEndpoint::new(scheme, host, port)));
        }
        groups.push(UpstreamGroup::new(gid, backends).map_err(|err| {
            ConfigError::PreparationFailed {
                reason: Arc::from(err.to_string()),
            }
        })?);
    }

    let mut routes = Vec::with_capacity(cfg.routes.len());
    for r in &cfg.routes {
        let rid = RouteId::new(r.id.clone()).map_err(|err| ConfigError::PreparationFailed {
            reason: Arc::from(err.to_string()),
        })?;
        let host = match &r.host {
            Some(h) => Some(
                Host::parse(h).map_err(|err| ConfigError::PreparationFailed {
                    reason: Arc::from(err.to_string()),
                })?,
            ),
            None => None,
        };
        let prefix =
            PathPrefix::new(&r.path_prefix).map_err(|err| ConfigError::PreparationFailed {
                reason: Arc::from(err.to_string()),
            })?;
        let mut methods = Vec::with_capacity(r.methods.len());
        for m in &r.methods {
            methods.push(
                HttpMethod::new(m).map_err(|err| ConfigError::PreparationFailed {
                    reason: Arc::from(err.to_string()),
                })?,
            );
        }
        let target = UpstreamGroupId::new(r.upstream_group.clone()).map_err(|err| {
            ConfigError::PreparationFailed {
                reason: Arc::from(err.to_string()),
            }
        })?;
        routes.push(Route::new(rid, host, prefix, methods, target));
    }

    DomainSnapshot::new(generation, routes, groups).map_err(|err| ConfigError::PreparationFailed {
        reason: Arc::from(err.to_string()),
    })
}
