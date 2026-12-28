//! Atomic generation publication, hot reload, Last Known Good preservation, rollback,
//! and bounded configuration metrics (`WP-011` §8–§10, §15).

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use arc_swap::ArcSwap;
use taiz_domain::RuntimeGeneration;

use crate::diagnostics::{ConfigDiagnostic, ValidationReport};
use crate::diff::{ConfigDiff, ReloadClass, diff_configs};
use crate::errors::ConfigError;
use crate::generation::{ConfigGeneration, build_domain_snapshot};
use crate::migration::check_and_migrate;
use crate::normalizer::normalize_and_resolve_inheritance;
use crate::parser::parse_toml_config;
use crate::source::ConfigSource;
use crate::validation::validate_config;

/// Bounded metrics snapshot for configuration reload & rollback operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConfigMetricsSnapshot {
    /// Total reload attempts.
    pub reload_attempts: u64,
    /// Total successful publications (including rollbacks).
    pub reload_successes: u64,
    /// Total failed reload attempts preserving LKG.
    pub reload_failures: u64,
    /// Total validation failures.
    pub validation_failures: u64,
    /// Accumulated publication latency in nanoseconds.
    pub publish_latency_sum_ns: u64,
    /// Currently active generation value.
    pub active_generation: u64,
    /// Total rollback attempts.
    pub rollback_attempts: u64,
    /// Total rollback successes.
    pub rollback_successes: u64,
    /// Total retained known-good history entries.
    pub retained_generations: u64,
}

/// Lock-free bounded metrics recorder for `taiz-config`.
#[derive(Debug, Default)]
pub struct ConfigMetrics {
    reload_attempts: AtomicU64,
    reload_successes: AtomicU64,
    reload_failures: AtomicU64,
    validation_failures: AtomicU64,
    publish_latency_sum_ns: AtomicU64,
    active_generation: AtomicU64,
    rollback_attempts: AtomicU64,
    rollback_successes: AtomicU64,
    retained_generations: AtomicU64,
}

impl ConfigMetrics {
    /// Creates a zero-initialized [`ConfigMetrics`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures a point-in-time snapshot of all counters.
    #[must_use]
    pub fn snapshot(&self) -> ConfigMetricsSnapshot {
        ConfigMetricsSnapshot {
            reload_attempts: self.reload_attempts.load(Ordering::Acquire),
            reload_successes: self.reload_successes.load(Ordering::Acquire),
            reload_failures: self.reload_failures.load(Ordering::Acquire),
            validation_failures: self.validation_failures.load(Ordering::Acquire),
            publish_latency_sum_ns: self.publish_latency_sum_ns.load(Ordering::Acquire),
            active_generation: self.active_generation.load(Ordering::Acquire),
            rollback_attempts: self.rollback_attempts.load(Ordering::Acquire),
            rollback_successes: self.rollback_successes.load(Ordering::Acquire),
            retained_generations: self.retained_generations.load(Ordering::Acquire),
        }
    }
}

/// Outcome status of a reload/apply attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadStatus {
    /// Candidate validated, built, and published atomically.
    Published,
    /// Candidate matched active normalized config; no new generation needed.
    Unchanged,
    /// Candidate contained restart-required changes; active generation preserved.
    RestartRequired,
}

/// Structured result describing exactly what changed, what was applied, and warnings.
#[derive(Debug, Clone)]
pub struct ReloadResult {
    /// Previous active generation.
    pub previous_generation: RuntimeGeneration,
    /// Resulting active generation (`> previous_generation` when `Published`).
    pub active_generation: RuntimeGeneration,
    /// Publication outcome status.
    pub status: ReloadStatus,
    /// Semantic diff between previous and candidate config.
    pub diff: ConfigDiff,
    /// Non-fatal warnings collected during migration/validation.
    pub warnings: Vec<ConfigDiagnostic>,
}

/// Transactional configuration lifecycle manager with atomic `ArcSwap` publication,
/// optimistic concurrency, Last Known Good preservation, and bounded rollback history.
pub struct ConfigManager {
    active: ArcSwap<ConfigGeneration>,
    writer_lock: Mutex<VecDeque<Arc<ConfigGeneration>>>,
    max_history: usize,
    metrics: Arc<ConfigMetrics>,
}

impl std::fmt::Debug for ConfigManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigManager")
            .field("active_generation", &self.active_generation())
            .field("max_history", &self.max_history)
            .finish_non_exhaustive()
    }
}

impl ConfigManager {
    /// Loads, parses, migrates, normalizes, validates, and publishes the initial generation
    /// from `source`.
    pub fn bootstrap(
        source: &dyn ConfigSource,
        max_history: NonZeroUsize,
        metrics: Arc<ConfigMetrics>,
    ) -> Result<Arc<Self>, ConfigError> {
        let initial_gen = RuntimeGeneration::new(1);
        let (cfg_gen, _warnings) = Self::compile_from_source(source, initial_gen)?;
        let arc_gen = Arc::new(cfg_gen);
        let mut history = VecDeque::with_capacity(max_history.get().min(16));
        history.push_back(Arc::clone(&arc_gen));
        metrics
            .active_generation
            .store(initial_gen.value(), Ordering::Release);
        metrics
            .retained_generations
            .store(history.len() as u64, Ordering::Release);
        Ok(Arc::new(Self {
            active: ArcSwap::from(arc_gen),
            writer_lock: Mutex::new(history),
            max_history: max_history.get(),
            metrics,
        }))
    }

    /// Lock-free read of the currently active immutable [`ConfigGeneration`].
    #[must_use]
    pub fn active(&self) -> Arc<ConfigGeneration> {
        self.active.load_full()
    }

    /// Returns the currently active [`RuntimeGeneration`].
    #[must_use]
    pub fn active_generation(&self) -> RuntimeGeneration {
        self.active.load().generation
    }

    /// Returns the bounded configuration metrics instance.
    #[must_use]
    pub const fn metrics(&self) -> &Arc<ConfigMetrics> {
        &self.metrics
    }

    /// Executes the full transactional reload pipeline from `source`.
    ///
    /// On ANY error (load, parse, migrate, validation, conflict, restart-required),
    /// the active Last Known Good generation remains untouched.
    pub fn reload_from_source(
        &self,
        source: &dyn ConfigSource,
        expected_generation: Option<RuntimeGeneration>,
        allow_restart_required: bool,
    ) -> Result<ReloadResult, ConfigError> {
        let started = Instant::now();
        self.metrics.reload_attempts.fetch_add(1, Ordering::AcqRel);

        let mut history = self
            .writer_lock
            .lock()
            .map_err(|_| ConfigError::InternalFailure {
                reason: Arc::from("config writer lock poisoned"),
            })?;
        let current = self.active.load_full();

        if let Some(expected) = expected_generation
            && current.generation != expected
        {
            self.metrics.reload_failures.fetch_add(1, Ordering::AcqRel);
            return Err(ConfigError::GenerationConflict {
                expected,
                actual: current.generation,
            });
        }

        let next_gen = current.generation.next().ok_or_else(|| {
            self.metrics.reload_failures.fetch_add(1, Ordering::AcqRel);
            ConfigError::InternalFailure {
                reason: Arc::from("runtime generation counter exhausted"),
            }
        })?;

        let (candidate, warnings) = match Self::compile_from_source(source, next_gen) {
            Ok(pair) => pair,
            Err(err) => {
                self.metrics.reload_failures.fetch_add(1, Ordering::AcqRel);
                if matches!(err, ConfigError::ValidationFailed { .. }) {
                    self.metrics
                        .validation_failures
                        .fetch_add(1, Ordering::AcqRel);
                }
                tracing::warn!(
                    subsystem = "config",
                    operation = "reload",
                    error_code = %err.code(),
                    preserved_generation = current.generation.value(),
                    "configuration reload rejected; preserving last known good generation"
                );
                return Err(err);
            }
        };

        let diff = diff_configs(&current.config, &candidate.config);
        if diff.is_empty() {
            return Ok(ReloadResult {
                previous_generation: current.generation,
                active_generation: current.generation,
                status: ReloadStatus::Unchanged,
                diff,
                warnings,
            });
        }

        if diff.required_reload_class() == ReloadClass::RestartRequired && !allow_restart_required {
            tracing::warn!(
                subsystem = "config",
                operation = "reload",
                preserved_generation = current.generation.value(),
                change_count = diff.changes.len(),
                "configuration contains restart-required changes; active generation preserved"
            );
            return Ok(ReloadResult {
                previous_generation: current.generation,
                active_generation: current.generation,
                status: ReloadStatus::RestartRequired,
                diff,
                warnings,
            });
        }

        let next_arc = Arc::new(candidate);
        self.active.store(Arc::clone(&next_arc));
        history.push_back(next_arc);
        while history.len() > self.max_history {
            let _ = history.pop_front();
        }

        let elapsed_ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.metrics.reload_successes.fetch_add(1, Ordering::AcqRel);
        self.metrics
            .publish_latency_sum_ns
            .fetch_add(elapsed_ns, Ordering::AcqRel);
        self.metrics
            .active_generation
            .store(next_gen.value(), Ordering::Release);
        self.metrics
            .retained_generations
            .store(history.len() as u64, Ordering::Release);

        tracing::info!(
            subsystem = "config",
            operation = "publish_generation",
            previous_generation = current.generation.value(),
            active_generation = next_gen.value(),
            change_count = diff.changes.len(),
            "published new immutable configuration generation"
        );

        Ok(ReloadResult {
            previous_generation: current.generation,
            active_generation: next_gen,
            status: ReloadStatus::Published,
            diff,
            warnings,
        })
    }

    /// Rolls back to a retained known-good generation by publishing its immutable config
    /// under a **new monotonic generation ID** (`WP-011` §10).
    pub fn rollback_to(
        &self,
        target: RuntimeGeneration,
        expected_generation: Option<RuntimeGeneration>,
    ) -> Result<ReloadResult, ConfigError> {
        self.metrics
            .rollback_attempts
            .fetch_add(1, Ordering::AcqRel);
        let mut history = self
            .writer_lock
            .lock()
            .map_err(|_| ConfigError::InternalFailure {
                reason: Arc::from("config writer lock poisoned"),
            })?;
        let current = self.active.load_full();

        if let Some(expected) = expected_generation
            && current.generation != expected
        {
            return Err(ConfigError::GenerationConflict {
                expected,
                actual: current.generation,
            });
        }

        let found = history
            .iter()
            .find(|g| g.generation == target)
            .cloned()
            .ok_or_else(|| ConfigError::RollbackUnavailable {
                target,
                reason: Arc::from("target generation is no longer retained in history"),
            })?;

        let next_gen = current
            .generation
            .next()
            .ok_or_else(|| ConfigError::InternalFailure {
                reason: Arc::from("runtime generation counter exhausted"),
            })?;
        let domain_snapshot = Arc::new(build_domain_snapshot(next_gen, &found.config)?);
        let diff = diff_configs(&current.config, &found.config);
        let rollback_gen = Arc::new(ConfigGeneration {
            generation: next_gen,
            schema_version: found.schema_version,
            source_name: Arc::from(format!("rollback:gen-{}", target.value())),
            created_at: SystemTime::now(),
            config: Arc::clone(&found.config),
            domain_snapshot,
        });

        self.active.store(Arc::clone(&rollback_gen));
        history.push_back(rollback_gen);
        while history.len() > self.max_history {
            let _ = history.pop_front();
        }

        self.metrics
            .rollback_successes
            .fetch_add(1, Ordering::AcqRel);
        self.metrics
            .active_generation
            .store(next_gen.value(), Ordering::Release);
        self.metrics
            .retained_generations
            .store(history.len() as u64, Ordering::Release);

        tracing::info!(
            subsystem = "config",
            operation = "rollback",
            target_generation = target.value(),
            previous_generation = current.generation.value(),
            active_generation = next_gen.value(),
            "rolled back configuration by publishing new generation"
        );

        Ok(ReloadResult {
            previous_generation: current.generation,
            active_generation: next_gen,
            status: ReloadStatus::Published,
            diff,
            warnings: Vec::new(),
        })
    }

    /// Returns currently retained history generation IDs (oldest first).
    pub fn retained_generations(&self) -> Result<Vec<RuntimeGeneration>, ConfigError> {
        let history = self
            .writer_lock
            .lock()
            .map_err(|_| ConfigError::InternalFailure {
                reason: Arc::from("config writer lock poisoned"),
            })?;
        Ok(history.iter().map(|g| g.generation).collect())
    }

    fn compile_from_source(
        source: &dyn ConfigSource,
        generation: RuntimeGeneration,
    ) -> Result<(ConfigGeneration, Vec<ConfigDiagnostic>), ConfigError> {
        let payload = source.load()?;
        let parsed = parse_toml_config(&payload.source_name, &payload.raw_toml)?;
        let mut report = ValidationReport::new();
        let migrated = check_and_migrate(parsed, &mut report)?;
        let normalized = normalize_and_resolve_inheritance(migrated);
        validate_config(&normalized, &mut report);
        if !report.is_valid() {
            return Err(ConfigError::ValidationFailed { report });
        }
        let domain_snapshot = Arc::new(build_domain_snapshot(generation, &normalized)?);
        let warnings = report.warnings();
        Ok((
            ConfigGeneration {
                generation,
                schema_version: normalized.schema_version,
                source_name: payload.source_name,
                created_at: SystemTime::now(),
                config: Arc::new(normalized),
                domain_snapshot,
            },
            warnings,
        ))
    }
}
