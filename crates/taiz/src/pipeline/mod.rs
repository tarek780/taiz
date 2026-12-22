//! Engine-neutral HTTP proxy pipeline contracts (`http-pipeline-v1`, `ADR-005`).
//!
//! Defines the per-request context (`RequestContext`), bounded request metadata
//! (`RequestDescription`, `HeaderMetadata`, `BodyStreamState`), upstream dispatch seam
//! (`RequestDispatcher`, `DispatchPlan`), bounded outcomes (`RequestOutcome`,
//! `PipelineObserver`), and typed errors (`PipelineError`, `PipelineErrorCode`).
//!
//! No Pingora, Tokio, or Hyper types appear in this module.

pub mod context;
pub mod dispatch;
pub mod error;
pub mod request;

pub use context::{PipelineObserver, RequestContext, RequestOutcome};
pub use dispatch::{
    DispatchPlan, RequestDispatcher, UpstreamAttemptFailure, UpstreamAttemptOutcome,
};
pub use error::{PipelineError, PipelineErrorCode};
pub use request::{BodyStreamState, HeaderMetadata, RequestDescription};
