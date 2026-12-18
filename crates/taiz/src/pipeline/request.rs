//! Engine-neutral request description and bounded header metadata.

use std::sync::Arc;

use taiz_domain::{HttpMethod, RuntimeGeneration};

use crate::pipeline::error::PipelineError;

/// Maximum length retained for diagnostic `authority` or `path_and_query` strings in [`RequestDescription`].
const MAX_AUTHORITY_BYTES: usize = 255;

/// Stream framing state inferred from request headers without buffering body bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BodyStreamState {
    /// Request has no body (no `Content-Length` > 0 and no `Transfer-Encoding: chunked`).
    Empty,
    /// Request declares an explicit `Content-Length` in bytes.
    FixedLength(u64),
    /// Request uses chunked transfer encoding.
    Chunked,
}

/// Bounded summary of request header properties required for dispatch and diagnostics.
///
/// Never stores raw header values, cookies, authorization tokens, or credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeaderMetadata {
    /// Total number of headers observed on admission.
    pub header_count: usize,
    /// Whether a `Host` header (or URI authority) was present.
    pub has_host: bool,
    /// Parsed `Content-Length`, if present and valid.
    pub content_length: Option<u64>,
    /// Whether `Transfer-Encoding` indicates chunked framing.
    pub is_chunked: bool,
    /// Whether `Expect: 100-continue` was requested.
    pub expect_continue: bool,
    /// Whether an `Authorization` or `Proxy-Authorization` header was present (value never stored).
    pub has_authorization: bool,
    /// Whether a `Cookie` header was present (value never stored).
    pub has_cookie: bool,
}

/// Engine-neutral description of an incoming HTTP/1.1 request at admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestDescription {
    method: HttpMethod,
    authority: Option<Arc<str>>,
    path_and_query: Arc<str>,
    header_metadata: HeaderMetadata,
    body_state: BodyStreamState,
    generation: RuntimeGeneration,
}

impl RequestDescription {
    /// Constructs a validated, engine-neutral request description bound to `generation`.
    pub fn new(
        method: HttpMethod,
        authority: Option<&str>,
        path_and_query: impl AsRef<str>,
        header_metadata: HeaderMetadata,
        body_state: BodyStreamState,
        generation: RuntimeGeneration,
    ) -> Result<Self, PipelineError> {
        let target = path_and_query.as_ref();
        if target.is_empty() {
            return Err(PipelineError::MalformedRequest {
                reason: Arc::from("request target must not be empty"),
            });
        }

        let normalized_authority = match authority {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.len() > MAX_AUTHORITY_BYTES {
                    return Err(PipelineError::MalformedRequest {
                        reason: Arc::from("request authority exceeds 255 bytes"),
                    });
                } else if trimmed.contains('@') {
                    return Err(PipelineError::MalformedRequest {
                        reason: Arc::from("request authority must not contain userinfo"),
                    });
                } else {
                    Some(Arc::from(trimmed))
                }
            }
            None => None,
        };

        Ok(Self {
            method,
            authority: normalized_authority,
            path_and_query: Arc::from(target),
            header_metadata,
            body_state,
            generation,
        })
    }

    /// Returns the validated HTTP method.
    #[must_use]
    pub const fn method(&self) -> &HttpMethod {
        &self.method
    }

    /// Returns the request authority / `Host`, if present.
    #[must_use]
    pub fn authority(&self) -> Option<&str> {
        self.authority.as_deref()
    }

    /// Returns the raw request path and optional query string verbatim.
    #[must_use]
    pub fn path_and_query(&self) -> &str {
        &self.path_and_query
    }

    /// Returns the path portion of [`Self::path_and_query`] before any `'?'`.
    #[must_use]
    pub fn path(&self) -> &str {
        match self.path_and_query.split_once('?') {
            Some((path, _)) => path,
            None => &self.path_and_query,
        }
    }

    /// Returns the query string portion after `'?'`, if present.
    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.path_and_query.split_once('?').map(|(_, query)| query)
    }

    /// Returns bounded header metadata (without raw header values or secrets).
    #[must_use]
    pub const fn header_metadata(&self) -> HeaderMetadata {
        self.header_metadata
    }

    /// Returns the inferred request body stream framing state.
    #[must_use]
    pub const fn body_state(&self) -> BodyStreamState {
        self.body_state
    }

    /// Returns the immutable runtime generation captured for this request.
    #[must_use]
    pub const fn generation(&self) -> RuntimeGeneration {
        self.generation
    }
}
