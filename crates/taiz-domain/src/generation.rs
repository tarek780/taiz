//! Runtime configuration snapshot generation identity.

use std::fmt;

/// Immutable, comparable, non-negative generation number identifying a complete
/// runtime configuration snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct RuntimeGeneration(u64);

impl RuntimeGeneration {
    /// Initial generation (`0`).
    pub const INITIAL: Self = Self(0);

    /// Constructs a `RuntimeGeneration` from a non-negative integer.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the underlying generation counter.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }

    /// Returns the next generation, or `None` if `u64::MAX` would overflow.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

impl From<u64> for RuntimeGeneration {
    fn from(value: u64) -> Self {
        Self::new(value)
    }
}

impl From<RuntimeGeneration> for u64 {
    fn from(generation: RuntimeGeneration) -> Self {
        generation.0
    }
}

impl fmt::Display for RuntimeGeneration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
