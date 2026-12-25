//! Product-owned, engine-neutral resilience engine (`WP-009` + `WP-009-O`).
//!
//! Keeps health checking (`health`), circuit breaking (`breaker`), statistical outlier
//! ejection (`outlier`), bulkhead & concurrency limiting (`bulkhead`), load shedding
//! (`load_shedding`), fallback contracts (`fallback`), rate-limit admission hooks
//! (`rate_limit`), hedged-request safety contracts (`hedge`), and retry/failover policies
//! (`retry`) strictly separated into focused modules with zero dependency on `taiz-lb`,
//! Pingora, Hyper, or Tokio.

pub mod breaker;
pub mod bulkhead;
pub mod clock;
pub mod engine;
pub mod error;
pub mod fallback;
pub mod health;
pub mod hedge;
pub mod load_shedding;
pub mod outlier;
pub mod rate_limit;
pub mod retry;

pub use breaker::{
    AdmissionLease, AdmissionPermit, CircuitBreakerConfig, CircuitBreakerRegistry,
    CircuitCancellationPolicy, CircuitState,
};
pub use bulkhead::{
    BulkheadConfig, BulkheadPermit, BulkheadRegistry, BulkheadScope, ConcurrencyLimitPolicy,
    StaticConcurrencyLimit,
};
pub use clock::{
    FixedPercentJitter, JitterSource, ManualClock, MonotonicClock, NoopTelemetrySink,
    ObservabilityTelemetryAdapter, ResilienceClock, ResilienceEvent, ResilienceTelemetrySink,
    TelemetryDeliveryError, ZeroJitter,
};
pub use engine::{ResiliencePolicyConfig, ResiliencePolicyEngine};
pub use error::{ResilienceError, ResilienceErrorCode};
pub use fallback::{
    FallbackPolicy, FallbackProvider, FallbackProviderKind, FallbackRequestContext,
    FallbackResponse, FallbackRouter, StaticFallbackProvider,
};
pub use health::{
    ActiveHealthConfig, ActiveProbeScheduler, GenerationStatePolicy, HealthRegistry, HealthStatus,
    InitialHealthPolicy, PassiveHealthConfig, PassiveOutcome, ProbeOutcome, ProbeTarget,
    ProbeToken, ProbeTransport,
};
pub use hedge::{
    HedgedExecutionPlan, HedgedRequestPolicy, HedgingSafetyInput, HedgingSafetyViolation,
    validate_hedging_preconditions,
};
pub use load_shedding::{
    LoadMetricsSnapshot, LoadShedDecision, LoadShedder, LoadSheddingConfig, RequestPriority,
};
pub use outlier::{OutlierDetectionConfig, OutlierDetector, OutlierObservation, OutlierStatus};
pub use rate_limit::{NoopRateLimitGate, RateLimitContext, RateLimitDecision, RateLimitGate};
pub use retry::{
    BodyReplayability, NoRetryReason, RetryBudget, RetryBudgetConfig, RetryBudgetScope,
    RetryDecision, RetryDecisionEngine, RetryEvaluationInput, RetryFailureKind, RetryPolicy,
    RetryRequestInfo, TimeoutPolicy,
};
