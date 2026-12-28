//! Configurable head-based trace sampling (`WP-012` §5.4).
//!
//! Never retains unbounded traces inside the Data Plane. Tail-based sampling belongs
//! in an external OpenTelemetry Collector pipeline.

/// Trace sampling decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplingDecision {
    /// Record and export this trace/span.
    RecordAndSample,
    /// Drop this trace/span to bound telemetry overhead.
    Drop,
}

/// Reloadable head-based sampling policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplerPolicy {
    /// Sample every trace (development / low-volume debugging).
    AlwaysOn,
    /// Drop all traces.
    AlwaysOff,
    /// Deterministic probability ratio in permille (`0..=1000`, e.g. `100` = 10%).
    ProbabilityPermille(u16),
    /// Respect parent `sampled` flag when present; otherwise apply fallback permille ratio.
    ParentBased {
        /// Fallback sampling ratio in permille (`0..=1000`) for root traces.
        root_permille: u16,
    },
}

impl Default for SamplerPolicy {
    fn default() -> Self {
        Self::ParentBased { root_permille: 100 }
    }
}

impl SamplerPolicy {
    /// Evaluates whether a trace should be sampled given its trace ID hash seed and
    /// optional parent `sampled` flag.
    #[must_use]
    pub fn should_sample(self, trace_hash: u64, parent_sampled: Option<bool>) -> SamplingDecision {
        match self {
            Self::AlwaysOn => SamplingDecision::RecordAndSample,
            Self::AlwaysOff => SamplingDecision::Drop,
            Self::ProbabilityPermille(ratio) => sample_permille(trace_hash, ratio),
            Self::ParentBased { root_permille } => match parent_sampled {
                Some(true) => SamplingDecision::RecordAndSample,
                Some(false) => SamplingDecision::Drop,
                None => sample_permille(trace_hash, root_permille),
            },
        }
    }
}

fn sample_permille(trace_hash: u64, ratio: u16) -> SamplingDecision {
    let clamped = ratio.min(1000);
    if clamped == 0 {
        return SamplingDecision::Drop;
    }
    if clamped == 1000 {
        return SamplingDecision::RecordAndSample;
    }
    let bucket = (trace_hash % 1000) as u16;
    if bucket < clamped {
        SamplingDecision::RecordAndSample
    } else {
        SamplingDecision::Drop
    }
}
