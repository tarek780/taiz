//! Structured multi-error validation diagnostics (`WP-011` §6.4).

use std::sync::Arc;

/// Severity of a configuration diagnostic entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticSeverity {
    /// Non-fatal deprecation or advisory warning.
    Warning,
    /// Blocking error preventing publication.
    Error,
}

/// Single structured diagnostic pinpointing field path, code, source, and related fields.
///
/// Never stores secret values, private keys, or raw credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDiagnostic {
    /// Dotted field path (e.g. `"routes[0].upstream_group"`).
    pub field_path: Arc<str>,
    /// Stable machine-readable diagnostic code (e.g. `"CONFIG_MISSING_UPSTREAM_REF"`).
    pub code: &'static str,
    /// Human-readable actionable message.
    pub message: Arc<str>,
    /// Severity level.
    pub severity: DiagnosticSeverity,
    /// Optional originating configuration source name.
    pub source_name: Option<Arc<str>>,
    /// Related field paths for cross-component validation failures.
    pub related_fields: Vec<Arc<str>>,
}

impl ConfigDiagnostic {
    /// Constructs a blocking error diagnostic.
    #[must_use]
    pub fn error(
        field_path: impl Into<Arc<str>>,
        code: &'static str,
        message: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            field_path: field_path.into(),
            code,
            message: message.into(),
            severity: DiagnosticSeverity::Error,
            source_name: None,
            related_fields: Vec::new(),
        }
    }

    /// Constructs a non-fatal warning diagnostic.
    #[must_use]
    pub fn warning(
        field_path: impl Into<Arc<str>>,
        code: &'static str,
        message: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            field_path: field_path.into(),
            code,
            message: message.into(),
            severity: DiagnosticSeverity::Warning,
            source_name: None,
            related_fields: Vec::new(),
        }
    }

    /// Attaches related field references (used for cross-component constraints).
    #[must_use]
    pub fn with_related(mut self, related: impl Into<Arc<str>>) -> Self {
        self.related_fields.push(related.into());
        self
    }

    /// Attaches source identifier metadata.
    #[must_use]
    pub fn with_source(mut self, source: impl Into<Arc<str>>) -> Self {
        self.source_name = Some(source.into());
        self
    }
}

/// Aggregated validation report collecting independent errors and warnings in one pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationReport {
    diagnostics: Vec<ConfigDiagnostic>,
}

impl ValidationReport {
    /// Creates an empty report.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a diagnostic entry.
    pub fn push(&mut self, diagnostic: ConfigDiagnostic) {
        self.diagnostics.push(diagnostic);
    }

    /// Returns all collected diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> &[ConfigDiagnostic] {
        &self.diagnostics
    }

    /// Returns the number of blocking `Error` diagnostics.
    #[must_use]
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .count()
    }

    /// Returns `true` if zero blocking errors were recorded.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.error_count() == 0
    }

    /// Returns all warning diagnostics.
    #[must_use]
    pub fn warnings(&self) -> Vec<ConfigDiagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Warning)
            .cloned()
            .collect()
    }
}
