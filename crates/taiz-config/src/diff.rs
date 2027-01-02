//! Semantic configuration diff & hot-reload compatibility classification (`WP-011` §9.1, §14).
//!
//! Compares normalized [`TaizConfig`] values (never raw TOML text) and never embeds
//! secret bytes in diff entries.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::schema::TaizConfig;

/// Reload compatibility classification for a detected configuration change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReloadClass {
    /// Can be swapped atomically without replacing incompatible sockets or topology.
    HotReload,
    /// Requires preparing replacement resources before switching traffic.
    StagedReconfiguration,
    /// Cannot safely be applied in-process; requires listener rebind or process restart.
    RestartRequired,
}

/// Kind of semantic mutation detected on a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// Newly added resource.
    Added,
    /// Removed resource.
    Removed,
    /// Modified existing resource.
    Modified,
}

/// Single semantic change entry (never contains secrets or private key bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigChange {
    /// Resource path (e.g. `"routes.r-api"`, `"runtime.worker_threads"`).
    pub path: Arc<str>,
    /// Mutation kind.
    pub kind: ChangeKind,
    /// Required reload compatibility tier.
    pub reload_class: ReloadClass,
    /// Safe summary description.
    pub summary: Arc<str>,
}

/// Complete semantic diff between two normalized [`TaizConfig`] snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigDiff {
    /// Ordered list of semantic changes.
    pub changes: Vec<ConfigChange>,
}

impl ConfigDiff {
    /// Returns `true` when zero semantic changes were detected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Returns the strictest reload class required across all changes.
    #[must_use]
    pub fn required_reload_class(&self) -> ReloadClass {
        self.changes
            .iter()
            .map(|c| c.reload_class)
            .max()
            .unwrap_or(ReloadClass::HotReload)
    }

    /// Filters changes by reload class.
    #[must_use]
    pub fn by_class(&self, class: ReloadClass) -> Vec<ConfigChange> {
        self.changes
            .iter()
            .filter(|c| c.reload_class == class)
            .cloned()
            .collect()
    }
}

/// Computes a deterministic semantic diff between two normalized [`TaizConfig`] documents.
#[must_use]
pub fn diff_configs(old: &TaizConfig, new: &TaizConfig) -> ConfigDiff {
    let mut changes = Vec::new();

    if old.runtime.worker_threads != new.runtime.worker_threads {
        changes.push(ConfigChange {
            path: Arc::from("runtime.worker_threads"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::RestartRequired,
            summary: Arc::from(format!(
                "{} -> {}",
                old.runtime.worker_threads, new.runtime.worker_threads
            )),
        });
    }
    if old.runtime.shutdown_timeout_ms != new.runtime.shutdown_timeout_ms {
        changes.push(ConfigChange {
            path: Arc::from("runtime.shutdown_timeout_ms"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::HotReload,
            summary: Arc::from("shutdown timeout updated"),
        });
    }
    if old.runtime.service_name != new.runtime.service_name {
        changes.push(ConfigChange {
            path: Arc::from("runtime.service_name"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::StagedReconfiguration,
            summary: Arc::from("service name updated"),
        });
    }

    // Listeners (address/protocol changes require restart/rebind; TLS refs may hot reload).
    let old_l: BTreeMap<&str, _> = old.listeners.iter().map(|l| (l.id.as_str(), l)).collect();
    let new_l: BTreeMap<&str, _> = new.listeners.iter().map(|l| (l.id.as_str(), l)).collect();
    for id in old_l.keys() {
        if !new_l.contains_key(id) {
            changes.push(ConfigChange {
                path: Arc::from(format!("listeners.{id}")),
                kind: ChangeKind::Removed,
                reload_class: ReloadClass::RestartRequired,
                summary: Arc::from("listener removed"),
            });
        }
    }
    for (id, nl) in &new_l {
        match old_l.get(id) {
            None => changes.push(ConfigChange {
                path: Arc::from(format!("listeners.{id}")),
                kind: ChangeKind::Added,
                reload_class: ReloadClass::RestartRequired,
                summary: Arc::from("listener added"),
            }),
            Some(ol) if ol != nl => {
                let class = if ol.bind_addr != nl.bind_addr || ol.protocol != nl.protocol {
                    ReloadClass::RestartRequired
                } else {
                    ReloadClass::StagedReconfiguration
                };
                changes.push(ConfigChange {
                    path: Arc::from(format!("listeners.{id}")),
                    kind: ChangeKind::Modified,
                    reload_class: class,
                    summary: Arc::from("listener configuration modified"),
                });
            }
            Some(_) => {}
        }
    }

    // Upstreams & routes are hot-reloadable.
    let old_u: BTreeMap<&str, _> = old.upstreams.iter().map(|u| (u.id.as_str(), u)).collect();
    let new_u: BTreeMap<&str, _> = new.upstreams.iter().map(|u| (u.id.as_str(), u)).collect();
    for id in old_u.keys() {
        if !new_u.contains_key(id) {
            changes.push(ConfigChange {
                path: Arc::from(format!("upstreams.{id}")),
                kind: ChangeKind::Removed,
                reload_class: ReloadClass::HotReload,
                summary: Arc::from("upstream group removed"),
            });
        }
    }
    for (id, nu) in &new_u {
        match old_u.get(id) {
            None => changes.push(ConfigChange {
                path: Arc::from(format!("upstreams.{id}")),
                kind: ChangeKind::Added,
                reload_class: ReloadClass::HotReload,
                summary: Arc::from("upstream group added"),
            }),
            Some(ou) if ou != nu => {
                let class = if ou.tls != nu.tls {
                    ReloadClass::StagedReconfiguration
                } else {
                    ReloadClass::HotReload
                };
                changes.push(ConfigChange {
                    path: Arc::from(format!("upstreams.{id}")),
                    kind: ChangeKind::Modified,
                    reload_class: class,
                    summary: Arc::from("upstream group modified"),
                });
            }
            Some(_) => {}
        }
    }

    let old_r: BTreeMap<&str, _> = old.routes.iter().map(|r| (r.id.as_str(), r)).collect();
    let new_r: BTreeMap<&str, _> = new.routes.iter().map(|r| (r.id.as_str(), r)).collect();
    for id in old_r.keys() {
        if !new_r.contains_key(id) {
            changes.push(ConfigChange {
                path: Arc::from(format!("routes.{id}")),
                kind: ChangeKind::Removed,
                reload_class: ReloadClass::HotReload,
                summary: Arc::from("route removed"),
            });
        }
    }
    for (id, nr) in &new_r {
        match old_r.get(id) {
            None => changes.push(ConfigChange {
                path: Arc::from(format!("routes.{id}")),
                kind: ChangeKind::Added,
                reload_class: ReloadClass::HotReload,
                summary: Arc::from("route added"),
            }),
            Some(or) if or != nr => changes.push(ConfigChange {
                path: Arc::from(format!("routes.{id}")),
                kind: ChangeKind::Modified,
                reload_class: ReloadClass::HotReload,
                summary: Arc::from("route modified"),
            }),
            Some(_) => {}
        }
    }

    if old.dns != new.dns {
        changes.push(ConfigChange {
            path: Arc::from("dns"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::HotReload,
            summary: Arc::from("DNS policy updated"),
        });
    }
    if old.pool != new.pool {
        changes.push(ConfigChange {
            path: Arc::from("pool"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::StagedReconfiguration,
            summary: Arc::from("connection pool policy updated"),
        });
    }
    if old.resilience != new.resilience {
        changes.push(ConfigChange {
            path: Arc::from("resilience"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::HotReload,
            summary: Arc::from("resilience policy updated"),
        });
    }
    if old.observability != new.observability {
        changes.push(ConfigChange {
            path: Arc::from("observability"),
            kind: ChangeKind::Modified,
            reload_class: ReloadClass::HotReload,
            summary: Arc::from("observability settings updated"),
        });
    }
    if old.cache != new.cache {
        let class = if old.cache.provider != new.cache.provider
            || old.cache.l3_disk_path != new.cache.l3_disk_path
            || old.cache.eviction_policy != new.cache.eviction_policy
        {
            ReloadClass::StagedReconfiguration
        } else {
            ReloadClass::HotReload
        };
        changes.push(ConfigChange {
            path: Arc::from("cache"),
            kind: ChangeKind::Modified,
            reload_class: class,
            summary: Arc::from("cache configuration updated"),
        });
    }

    ConfigDiff { changes }
}
