//! Aggregate validation and immutable domain configuration snapshot.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::DomainError;
use crate::generation::RuntimeGeneration;
use crate::id::{RouteId, UpstreamGroupId};
use crate::network::Host;
use crate::route::{HttpMethod, PathPrefix, Route};
use crate::upstream::UpstreamGroup;

/// Complete, validated, immutable domain snapshot tied to a [`RuntimeGeneration`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainSnapshot {
    generation: RuntimeGeneration,
    routes: Box<[Route]>,
    upstream_groups: BTreeMap<UpstreamGroupId, UpstreamGroup>,
}

impl DomainSnapshot {
    /// Validates and constructs an immutable domain snapshot.
    ///
    /// Aggregate invariants enforced:
    /// - Upstream group IDs are unique.
    /// - Route IDs are unique.
    /// - Every route's `target_group` exists in `upstream_groups`.
    /// - No two routes have equal precedence with overlapping `(host, path_prefix, method)` match space.
    /// - Routes are stored in deterministic precedence order, independent of input order.
    pub fn new(
        generation: RuntimeGeneration,
        routes: impl IntoIterator<Item = Route>,
        upstream_groups: impl IntoIterator<Item = UpstreamGroup>,
    ) -> Result<Self, DomainError> {
        let mut group_map = BTreeMap::new();
        for group in upstream_groups {
            let id = group.id().clone();
            if group_map.insert(id.clone(), group).is_some() {
                return Err(DomainError::DuplicateUpstreamGroupId { id });
            }
        }

        let mut seen_route_ids = BTreeSet::new();
        let mut route_list: Vec<Route> = Vec::new();
        for route in routes {
            if !seen_route_ids.insert(route.id().clone()) {
                return Err(DomainError::DuplicateRouteId {
                    id: route.id().clone(),
                });
            }
            if !group_map.contains_key(route.target_group()) {
                return Err(DomainError::MissingUpstreamGroup {
                    route_id: route.id().clone(),
                    group_id: route.target_group().clone(),
                });
            }
            route_list.push(route);
        }

        route_list.sort_by(Route::compare_precedence);
        validate_route_ambiguity(&route_list)?;

        Ok(Self {
            generation,
            routes: route_list.into_boxed_slice(),
            upstream_groups: group_map,
        })
    }

    /// Returns the runtime generation of this snapshot.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }

    /// Returns the routes ordered deterministically by precedence.
    #[must_use]
    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// Looks up a route by its identifier.
    #[must_use]
    pub fn route(&self, id: &RouteId) -> Option<&Route> {
        self.routes.iter().find(|route| route.id() == id)
    }

    /// Looks up an upstream group by its identifier.
    #[must_use]
    pub fn upstream_group(&self, id: &UpstreamGroupId) -> Option<&UpstreamGroup> {
        self.upstream_groups.get(id)
    }

    /// Iterates over all upstream groups in deterministic identifier order.
    pub fn upstream_groups(&self) -> impl Iterator<Item = &UpstreamGroup> {
        self.upstream_groups.values()
    }
}

fn validate_route_ambiguity(sorted_routes: &[Route]) -> Result<(), DomainError> {
    let mut current_bucket: Option<(Option<&Host>, &PathPrefix)> = None;
    let mut any_method_owner: Option<&RouteId> = None;
    let mut method_owners: BTreeMap<&HttpMethod, &RouteId> = BTreeMap::new();

    for route in sorted_routes {
        let bucket = (route.host(), route.path_prefix());
        if current_bucket != Some(bucket) {
            current_bucket = Some(bucket);
            any_method_owner = None;
            method_owners.clear();
        }

        if route.accepts_any_method() {
            if let Some(existing_id) = any_method_owner {
                return Err(DomainError::AmbiguousRoute {
                    first_route_id: (*existing_id).clone(),
                    second_route_id: route.id().clone(),
                });
            }
            any_method_owner = Some(route.id());
        } else {
            for method in route.methods() {
                if let Some(existing_id) = method_owners.insert(method, route.id()) {
                    return Err(DomainError::AmbiguousRoute {
                        first_route_id: (*existing_id).clone(),
                        second_route_id: route.id().clone(),
                    });
                }
            }
        }
    }

    Ok(())
}
