//! Fail-loud error type for the CDLOD terrain runtime. Kept as a dedicated
//! subsystem error (not a variant of the workspace `EngineError`, which is a frozen
//! <500-line legacy file per the #1466/#800 ratchet) so terrain diagnostics stay
//! modular. Every error names the offending field and how to fix it -- no silent
//! clamping, no fallbacks (doctrine #800).

use thiserror::Error;

/// Structured CDLOD terrain error.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TerrainError {
    /// A configuration / input field was out of contract.
    #[error("CDLOD terrain field '{field}' is invalid: {reason}")]
    InvalidConfig {
        /// The offending field name.
        field: String,
        /// What was wrong and how to fix it.
        reason: String,
    },

    /// A source-of-truth readback did not equal the expected value.
    #[error("CDLOD terrain readback mismatch for '{field}': expected {expected}, actual {actual}")]
    ReadbackMismatch {
        /// The field whose readback disagreed.
        field: String,
        /// Expected value.
        expected: String,
        /// Actual value read back.
        actual: String,
    },
}

impl TerrainError {
    /// Convenience constructor for an invalid-config error.
    pub fn invalid(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::InvalidConfig {
            field: field.into(),
            reason: reason.into(),
        }
    }

    /// Stable diagnostic code (parallels [`crate::diagnostics_codes`]).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. } => "LITD-TERRAIN-CDLOD-INVALID-CONFIG",
            Self::ReadbackMismatch { .. } => "LITD-TERRAIN-CDLOD-READBACK-MISMATCH",
        }
    }
}
